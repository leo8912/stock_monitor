from PyQt6.QtCore import QObject, pyqtSignal

from stock_monitor.core.config.container import container
from stock_monitor.core.config_center import config_center
from stock_monitor.core.data.stock_data_fetcher import StockDataFetcher
from stock_monitor.core.market.stock_manager import StockManager
from stock_monitor.core.workers import MarketStatsWorker, QuantWorker, RefreshWorker
from stock_monitor.data.stock.stock_db import StockDatabase
from stock_monitor.services.dark_trade.service import get_dark_trade_service
from stock_monitor.utils.config_helper import ConfigKeys
from stock_monitor.utils.logger import app_logger
from stock_monitor.utils.stock_utils import StockCodeProcessor


class MainWindowViewModel(QObject):
    """
    ViewModel for MainWindow
    Handles business logic and data state
    """

    # Signals
    stock_data_updated = pyqtSignal(list, bool)
    market_stats_updated = pyqtSignal(int, int, int, float)
    refresh_error_occurred = pyqtSignal()
    error_occurred = pyqtSignal(str)
    # 后台复盘报告生成完成（emit: report_type）
    daily_report_ready = pyqtSignal(str)

    def __init__(self) -> None:
        super().__init__()
        self._container = container
        self._stock_db = self._container.get(StockDatabase)
        self._stock_manager = self._container.get(StockManager)
        self._fetcher = self._container.get(StockDataFetcher)

        # Initialize Workers
        self._refresh_worker = RefreshWorker()
        self._market_stats_worker = MarketStatsWorker()

        wecom_webhook = config_center.wecom_webhook
        self._quant_worker = QuantWorker(self._fetcher, wecom_webhook)

        # 注册到容器中，方便 SettingsViewModel 获取
        self._container.register_singleton(QuantWorker, self._quant_worker)

        # Initialize Close Export Scheduler (lazy import to avoid PyInstaller issues)
        from stock_monitor.services.close_export_scheduler import (
            get_close_export_scheduler,
        )

        self._close_export_scheduler = get_close_export_scheduler()

        # Initialize Dark Trade Service and start it immediately
        self._dark_trade_service = get_dark_trade_service()
        if not self._dark_trade_service.isRunning():
            self._dark_trade_service.start_service()
            app_logger.info("[MainWindowViewModel] 暗盘资金服务已启动")

        # Connect Dark Trade cache_updated signal → re-inject data into UI
        self._dark_trade_service.cache_updated.connect(
            self._on_dark_trade_cache_updated
        )

        # Connect Worker Signals
        self._refresh_worker.data_updated.connect(self._on_data_updated)
        self._refresh_worker.refresh_error.connect(self.refresh_error_occurred.emit)
        # 封单骤减预警：采集线程 → 主线程弹窗
        self._refresh_worker.seal_alert_triggered.connect(self._on_seal_alerts)
        self._market_stats_worker.stats_updated.connect(self.market_stats_updated.emit)
        # 后台复盘报告完成 → 转发给 UI
        self._quant_worker.daily_report_ready.connect(self.daily_report_ready.emit)

        self._stocks = []
        self._latest_stock_data = []

    def _on_data_updated(self, stocks, all_failed) -> None:
        """Intercept local data updates to cache the latest data"""
        if not all_failed:
            # Inject dark trade data into stock rows
            self._inject_dark_trade_data(stocks)
            self._latest_stock_data = stocks
            # 发布数据刷新事件
            from stock_monitor.core.event_bus import Topics, event_bus

            event_bus.publish(
                Topics.DATA_REFRESHED,
                data={"count": len(stocks), "all_failed": all_failed},
                source="RefreshWorker",
            )
        self.stock_data_updated.emit(stocks, all_failed)

    def _on_seal_alerts(self, events) -> None:
        """主线程消费封单预警事件，逐个弹窗（避免多条合并丢信息）。"""
        try:
            from stock_monitor.services.notifier import NotifierService

            for event in events or []:
                NotifierService.show_seal_alert_popup(event)
        except Exception as e:
            app_logger.debug(f"处理封单预警弹窗异常: {e}")

    def _inject_dark_trade_data(self, stocks) -> None:
        """将暗盘资金数据注入到股票行数据中"""
        try:
            for stock in stocks:
                # 从暗盘服务获取该股票的净流入数据
                result = self._dark_trade_service.get_dark_flow(stock.code)
                if result is not None:
                    stock.dark_flow_wan, stock.dark_flow_consecutive_days = result
                    stock.dark_flow_valid = True
        except Exception as e:
            # 静默失败，不影响主数据显示
            app_logger.debug(f"注入暗盘数据失败: {e}")

    def _on_dark_trade_cache_updated(self, update_time: str) -> None:
        """暗盘缓存更新后，重新注入数据并刷新UI"""
        if self._latest_stock_data:
            self._inject_dark_trade_data(self._latest_stock_data)
            self.stock_data_updated.emit(self._latest_stock_data, False)
            app_logger.info(
                f"[MainWindowViewModel] 暗盘数据已注入UI，时间={update_time}"
            )

    def get_latest_stock_data(self) -> list:
        """Get the most recently fetched/cached stock data"""
        return self._latest_stock_data

    def set_latest_stock_data(self, data: list) -> None:
        """Manually set the latest stock data, e.g. from session cache"""
        self._latest_stock_data = data

    def get_quant_engine(self):
        """获取量化引擎实例"""
        return self._quant_worker.engine

    def close_database(self) -> None:
        """关闭数据库连接池"""
        try:
            self._stock_db.close()
            app_logger.info("数据库连接池已关闭")
        except Exception as e:
            app_logger.warning(f"关闭数据库连接池失败: {e}")

    def get_stock_count(self) -> int:
        """Get total number of stocks"""
        return self._stock_db.get_all_stocks_count()

    def is_database_empty(self) -> bool:
        """Check if database is empty"""
        return self._stock_db.get_all_stocks_count() == 0

    def load_user_stocks(self) -> list[str]:
        """Load user selected stocks"""
        try:
            stocks = config_center.get_list(ConfigKeys.USER_STOCKS, [])

            # Early return if empty
            if not stocks:
                app_logger.info("User stock list is empty")
                return []

            # Clean stored data
            processor = StockCodeProcessor()
            cleaned_stocks = []
            has_changes = False

            for stock in stocks:
                cleaned = processor.clean_code(stock)
                cleaned_stocks.append(cleaned)

                if cleaned != stock:
                    has_changes = True

            # Save cleaned data if changes detected
            if has_changes:
                app_logger.warning(
                    f"Dirty data detected in user stock list, auto-repaired: {stocks} -> {cleaned_stocks}"
                )
                config_center.set(
                    ConfigKeys.USER_STOCKS,
                    cleaned_stocks,
                    publish_event=False,
                )

            app_logger.info(f"Loaded user stock list: {cleaned_stocks}")
            return cleaned_stocks

        except Exception as e:
            app_logger.error(f"Failed to load user stock list: {e}")
            return []

    def get_stock_list_data(self, stock_codes: list[str]) -> list[tuple]:
        """Get formatted stock data for display"""
        return self._stock_manager.get_stock_list_data(stock_codes)

    def start_workers(self, user_stocks: list[str], refresh_interval: int) -> None:
        """Start background workers"""
        self._refresh_worker.start_refresh(user_stocks, refresh_interval)
        self._market_stats_worker.start_worker()

        # Start quant worker if enabled
        quant_enabled = config_center.get_bool(ConfigKeys.QUANT_ENABLED, False)
        webhook = config_center.get_str(ConfigKeys.WECOM_WEBHOOK, "")
        self._quant_worker.wecom_webhook = webhook
        self._quant_worker.set_symbols(user_stocks)

        if quant_enabled:
            self._quant_worker.start_worker()
        else:
            self._quant_worker.stop_worker()

        # Start close export scheduler if enabled
        auto_close_export = config_center.get_bool(ConfigKeys.AUTO_CLOSE_EXPORT, False)
        self._close_export_scheduler.set_enabled(auto_close_export)
        if not self._close_export_scheduler.isRunning():
            self._close_export_scheduler.start_scheduler()

    def request_immediate_refresh(self, user_stocks: list[str] = None) -> None:
        """
        请求立即刷新行情（异步）

        Args:
            user_stocks: 可选，更新要刷新的股票列表
        """
        if user_stocks is not None:
            self._refresh_worker.update_stocks(user_stocks)

        if not self._refresh_worker.isRunning():
            # 确保线程已启动
            user_stocks_val = user_stocks or config_center.get_list(
                ConfigKeys.USER_STOCKS, []
            )
            interval = config_center.get_int(ConfigKeys.REFRESH_INTERVAL, 5)
            self._refresh_worker.start_refresh(
                user_stocks_val,
                interval,
            )
        else:
            self._refresh_worker.trigger_now()

    def stop_workers(self) -> None:
        """Stop background workers"""
        if self._refresh_worker.isRunning():
            self._refresh_worker.stop_refresh()
        if self._market_stats_worker.isRunning():
            self._market_stats_worker.stop_worker()
        if self._quant_worker.isRunning():
            self._quant_worker.stop_worker()
        if self._close_export_scheduler.isRunning():
            self._close_export_scheduler.stop_scheduler()

    def update_workers_config(
        self, user_stocks: list[str] = None, refresh_interval: int = None
    ) -> None:
        """Update worker configuration on the fly"""
        if user_stocks is not None:
            self._refresh_worker.update_stocks(user_stocks)
            self._quant_worker.set_symbols(user_stocks)
        if refresh_interval is not None:
            self._refresh_worker.update_interval(refresh_interval)

        quant_enabled = config_center.get_bool(ConfigKeys.QUANT_ENABLED, False)
        webhook = config_center.get_str(ConfigKeys.WECOM_WEBHOOK, "")
        self._quant_worker.wecom_webhook = webhook

        if quant_enabled:
            if not self._quant_worker.isRunning():
                self._quant_worker.start_worker()
        else:
            if self._quant_worker.isRunning():
                self._quant_worker.stop_worker()

        # Update close export scheduler config
        auto_close_export = config_center.get_bool(ConfigKeys.AUTO_CLOSE_EXPORT, False)
        self._close_export_scheduler.set_enabled(auto_close_export)

    def load_session(self) -> dict:
        """Load session cache"""
        try:
            from stock_monitor.models.stock_data import StockRowData
            from stock_monitor.utils.session_cache import load_session_cache

            cache = load_session_cache()
            if cache and "stock_data" in cache:
                deserialized = []
                for item in cache["stock_data"]:
                    if isinstance(item, dict):
                        # Fix for compatibility when fields are missing
                        valid_keys = StockRowData.__dataclass_fields__.keys()
                        safe_item = {k: v for k, v in item.items() if k in valid_keys}
                        deserialized.append(StockRowData(**safe_item))
                    else:
                        deserialized.append(item)
                cache["stock_data"] = deserialized
            return cache or {}
        except Exception as e:
            app_logger.warning(f"Failed to load session cache: {e}")
            return {}

    def save_session(
        self, position: list[int], stock_data: list, *, force: bool = False
    ) -> None:
        """Save session cache

        Args:
            position: 窗口位置
            stock_data: 行情行数据
            force: True 时绕过节流立即落盘（关机/隐藏时使用）
        """
        try:
            import dataclasses

            from stock_monitor.utils.session_cache import save_session_cache

            serialized_stock_data = [
                dataclasses.asdict(item) if dataclasses.is_dataclass(item) else item
                for item in stock_data
            ]

            session_data = {
                "window_position": position,
                "stock_data": serialized_stock_data,
            }
            save_session_cache(session_data, force=force)
        except Exception as e:
            app_logger.warning(f"Failed to save session cache: {e}")

    def check_and_update_database(self) -> None:
        """检查并更新数据库（异步）"""
        try:
            import time

            from PyQt6.QtCore import QThreadPool

            from stock_monitor.data.market.db_updater import update_stock_database
            from stock_monitor.utils.worker import WorkerRunnable

            last_update = config_center.get("last_db_update", 0)
            current_time = time.time()

            should_update = False
            if current_time - last_update > 86400 or last_update == 0:
                should_update = True
            elif self.is_database_empty():
                app_logger.warning("检测到股票数据库为空，强制启动更新")
                should_update = True

            if should_update:
                worker = WorkerRunnable(update_stock_database)
                QThreadPool.globalInstance().start(worker)
                # 记录本次检查时间（无论更新成功与否，避免反复触发）
                config_center.set(
                    "last_db_update",
                    current_time,
                    publish_event=False,
                )
                app_logger.info("启动时数据库更新已启动")
        except Exception as e:
            app_logger.error(f"启动时数据库更新检查失败: {e}")

    def trigger_manual_report(self) -> None:
        """立即触发手动汇总复盘报告（在 QuantWorker 后台线程内执行，不阻塞 UI）"""
        # _quant_worker 在 __init__ 中必已创建，直接检查运行状态即可
        app_logger.info("触发手动复盘报告生成（后台异步）...")
        # 若后台线程未运行（如量化开关关闭），先启动以便异步消费请求
        if not self._quant_worker.isRunning():
            self._quant_worker.start_worker()
        self._quant_worker.run_report("manual")

    def trigger_manual_dark_trade_fetch(self) -> None:
        """手动触发暗盘数据抓取"""
        try:
            app_logger.info("[MainWindowViewModel] 手动触发暗盘数据抓取")
            self._dark_trade_service.trigger_manual_fetch()
        except Exception as e:
            app_logger.error(f"手动触发暗盘数据抓取失败: {e}")
