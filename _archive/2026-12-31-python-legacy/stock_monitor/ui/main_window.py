import os

from PyQt6 import QtCore, QtGui, QtWidgets
from PyQt6.QtCore import (
    pyqtSignal,
)

from stock_monitor.core.config.container import container
from stock_monitor.core.config_center import config_center
from stock_monitor.core.event_bus import Topics, event_bus
from stock_monitor.models.stock_data import StockRowData

# Workers are now managed by ViewModel
from stock_monitor.ui.components.stock_table import StockTable
from stock_monitor.ui.constants import COLORS
from stock_monitor.ui.dialogs.settings_dialog import NewSettingsDialog
from stock_monitor.ui.mixins.draggable_window import DraggableWindowMixin

# Removed obsolete styles import
from stock_monitor.ui.utils import (
    compute_background_alpha,
    sanitize_font_size,
    sort_stocks_by_user_order,
)
from stock_monitor.ui.view_models.main_window_view_model import MainWindowViewModel
from stock_monitor.ui.widgets.context_menu import AppContextMenu
from stock_monitor.ui.widgets.market_status import MarketStatusBar
from stock_monitor.utils.config_helper import ConfigKeys
from stock_monitor.utils.helpers import resource_path
from stock_monitor.utils.log_cleaner import schedule_log_cleanup
from stock_monitor.utils.logger import app_logger

# 定义常量
ICON_FILE = resource_path("icon.ico")


class MainWindow(QtWidgets.QWidget, DraggableWindowMixin):
    """
    主窗口类
    负责显示股票行情、处理用户交互和管理应用状态
    """

    update_table_signal = pyqtSignal(list)

    def __init__(self) -> None:
        """初始化主窗口：基类、ViewModel、界面组件与退出资源标志。"""
        QtWidgets.QWidget.__init__(self)
        DraggableWindowMixin.__init__(self)
        self._topmost_restore_pending = False
        # 退出资源释放标志（保证 _shutdown_resources 幂等）
        self._shutdown_done = False
        # 初始化依赖注入容器
        self._container = container
        # 初始化ViewModel
        self.viewModel = MainWindowViewModel()

        self.setup_ui()

        # 连接本地信号（必须在 _try_load_session_cache 之前，因为缓存加载会 emit）
        self.update_table_signal.connect(self.table.update_data)
        self.table.height_adjustment_requested.connect(self.adjust_window_height)

        # 尝试加载会话缓存
        if not self._try_load_session_cache():
            # 如果没有加载到缓存，确保窗口最终会显示
            pass

        # 连接 ViewModel 信号
        self.viewModel.market_stats_updated.connect(
            self.market_status_bar.update_status
        )
        self.viewModel.stock_data_updated.connect(self._handle_refresh_data)
        self.viewModel.refresh_error_occurred.connect(self._handle_refresh_error)
        self.viewModel.daily_report_ready.connect(self._handle_daily_report_ready)

        # 订阅配置变更事件，统一处理配置修改后的 UI 刷新（幂等）
        event_bus.subscribe(Topics.CONFIG_CHANGED, self._on_config_changed_event)

        # 初始化加载超时计时器 (10s 收敛)
        self._loading_timer = QtCore.QTimer(self)
        self._loading_timer.setSingleShot(True)
        self._loading_timer.timeout.connect(self._on_loading_timeout)

        # UI 更新节流计时器（合并连续的重绘请求）
        self._update_timer = QtCore.QTimer(self)
        self._update_timer.setSingleShot(True)
        self._update_timer.setInterval(50)  # 50ms 节流窗口
        self._update_timer.timeout.connect(self._do_update)
        self._pending_update = False

        # 启动 Workers (在 UI 设置完成后)
        # 这里的 start_workers 会在 setup_refresh_worker 中被调用，或者我们可以在这里调用
        # 但考虑到 setup_refresh_worker 可能会用到 config，我们稍后在 setup_refresh_worker 中统一启动

    def _show_main_window(self) -> None:
        """从任务栏行情条右键菜单显示主界面。"""
        self.show()
        self.load_position()
        self.raise_()
        self.activateWindow()
        if hasattr(self, "_ensure_topmost"):
            self._ensure_topmost()

    def quit_application(self) -> None:
        """退出应用程序（托盘菜单或快捷键触发）。

        只负责保存会话、隐藏窗口并请求 Qt 退出；真正的资源释放由
        ``QApplication.aboutToQuit`` 连接到 :meth:`_shutdown_resources` 统一完成。
        这里刻意 **不** 销毁托盘，避免进程悬停（僵尸进程）。
        """
        try:
            # 1. 保存会话缓存 (包含位置和数据)
            try:
                self.viewModel.save_session(
                    [self.x(), self.y()],
                    self.viewModel.get_latest_stock_data(),
                    force=True,
                )
            except Exception as e:
                app_logger.warning(f"保存会话缓存失败: {e}")
                # Fallback to simple position save if cache fails
                self.save_position()

            # 2. 隐藏界面（保留托盘，交由 aboutToQuit 统一清理）
            self.hide()

            # 3. 请求应用退出；aboutToQuit 会调用 _shutdown_resources()
            QtWidgets.QApplication.instance().quit()
        except Exception as e:
            app_logger.error(f"退出程序时出错: {e}")
            import sys

            sys.exit(1)

    def _safe_disconnect(self, signal, name: str) -> None:
        """安全断开信号，忽略未连接或对象已销毁的情况。"""
        try:
            signal.disconnect()
        except (TypeError, RuntimeError):
            # 信号本就未连接或底层对象已释放，属正常清理场景
            app_logger.debug(f"信号 {name} 断开失败或本就未连接", exc_info=True)

    def _shutdown_resources(self) -> None:
        """集中释放应用退出资源（幂等，可安全重复调用）。

        汇聚原 ``closeEvent`` 中的破坏性清理：停止计时器、断开 ViewModel 与自定义
        信号、停止任务栏行情条与工作线程、销毁系统托盘、关闭数据库连接池。
        由 ``QApplication.aboutToQuit`` 触发。
        """
        if getattr(self, "_shutdown_done", False):
            return
        self._shutdown_done = True

        app_logger.info("开始释放退出资源...")
        try:
            # 0. 冲刷会话缓存与配置（节流/防抖写入）
            try:
                from stock_monitor.utils.session_cache import flush_session_cache

                flush_session_cache()
            except Exception:
                app_logger.debug("冲刷会话缓存失败", exc_info=True)
            try:
                config_center.flush()
            except Exception:
                app_logger.debug("冲刷配置失败", exc_info=True)

            # 1. 停止加载超时计时器
            if getattr(self, "_loading_timer", None) is not None:
                self._loading_timer.stop()
                self._loading_timer.deleteLater()

            # 2. 断开 ViewModel 信号连接
            if hasattr(self, "viewModel"):
                self._safe_disconnect(
                    self.viewModel.market_stats_updated, "market_stats_updated"
                )
                self._safe_disconnect(
                    self.viewModel.stock_data_updated, "stock_data_updated"
                )
                self._safe_disconnect(
                    self.viewModel.refresh_error_occurred, "refresh_error_occurred"
                )

            # 3. 断开自定义信号
            self._safe_disconnect(self.update_table_signal, "update_table_signal")

            # 4. 停止任务栏行情条
            if getattr(self, "taskbar_quote_bar", None) is not None:
                try:
                    self.taskbar_quote_bar.stop()
                except Exception:
                    app_logger.debug("停止任务栏行情条失败", exc_info=True)

            # 5. 停止工作线程（轮询式停止，不会长阻塞或误导关闭连接池）
            if hasattr(self, "viewModel"):
                try:
                    self.viewModel.stop_workers()
                except Exception:
                    app_logger.error("停止工作线程失败", exc_info=True)

            # 6. 销毁系统托盘
            if getattr(self, "tray_icon", None) is not None:
                self.tray_icon.hide()
                self.tray_icon.deleteLater()
                self.tray_icon = None

            # 7. 关闭数据库连接池
            if hasattr(self, "viewModel"):
                try:
                    self.viewModel.close_database()
                except Exception:
                    app_logger.error("关闭数据库连接池失败", exc_info=True)

            app_logger.info("退出资源释放完成")
        except Exception:
            # 退出清理路径：任何失败都不应阻止进程退出
            app_logger.error("释放退出资源失败", exc_info=True)

    def setup_ui(self) -> None:
        """设置主窗口UI"""
        self._setup_window_properties()
        self._setup_ui_components()

        # 初始化数据缓存，用于即时重排交互
        self._last_data = []

    def _setup_taskbar_quote_bar(self) -> None:
        """根据配置初始化任务栏行情条（仅 Windows 有效）。"""
        from stock_monitor.core.config_center import config_center

        if not config_center.get_bool(ConfigKeys.TASKBAR_QUOTE_ENABLED, False):
            return
        try:
            from stock_monitor.ui.widgets.taskbar_quote_bar import TaskbarQuoteBar

            bar = TaskbarQuoteBar()
            bar.configure(
                per_page=config_center.get_int(ConfigKeys.TASKBAR_PER_PAGE, 3),
                carousel_interval_sec=config_center.get_int(
                    ConfigKeys.TASKBAR_CAROUSEL_INTERVAL, 5
                ),
                carousel_enabled=True,
                show_price=config_center.get_bool(ConfigKeys.TASKBAR_SHOW_PRICE, True),
                show_change=config_center.get_bool(
                    ConfigKeys.TASKBAR_SHOW_CHANGE, True
                ),
                show_dark_flow=config_center.get_bool(
                    ConfigKeys.TASKBAR_SHOW_DARK_FLOW, False
                ),
                show_seal=config_center.get_bool(ConfigKeys.TASKBAR_SHOW_SEAL, True),
            )
            bar.embed_failed.connect(self._on_taskbar_embed_failed)
            bar.show_main_requested.connect(self._show_main_window)
            bar.settings_requested.connect(self.open_settings)
            bar.quit_requested.connect(self.quit_application)
            self.viewModel.market_stats_updated.connect(bar.update_market_stats)
            self.taskbar_quote_bar = bar
            if not bar.start():
                app_logger.warning("任务栏行情条嵌入失败，将回退到托盘展示")
            else:
                # 任务栏行情条成功显示：主界面与任务栏二选一，隐藏主浮窗
                self._taskbar_active = True
            # 若已有缓存数据，立即推送一次
            latest = self.viewModel.get_latest_stock_data()
            if latest:
                bar.set_stocks(latest)
        except Exception as e:
            app_logger.error(f"初始化任务栏行情条失败: {e}")
            self.taskbar_quote_bar = None

    def _on_taskbar_embed_failed(self, reason: str) -> None:
        """任务栏嵌入失败回调：记录并交由托盘降级。"""
        app_logger.warning(f"任务栏行情条嵌入失败: {reason}")
        if hasattr(self, "tray_icon") and self.tray_icon:
            if hasattr(self.tray_icon, "enable_quote_fallback"):
                try:
                    self.tray_icon.enable_quote_fallback(
                        self.viewModel.get_latest_stock_data()
                    )
                except Exception as e:
                    app_logger.error(f"托盘降级失败: {e}")

    def _setup_window_properties(self) -> None:
        """设置窗口属性"""
        self.setWindowTitle("A股行情监控")
        self.setup_draggable_window()
        self.resize(320, 160)

        # Ensure we always have an arrow cursor initially
        self.setCursor(QtCore.Qt.CursorShape.ArrowCursor)

        # 设置窗口图标
        if os.path.exists(ICON_FILE):
            self.setWindowIcon(QtGui.QIcon(ICON_FILE))

        app_logger.info("主窗口初始化开始")
        app_logger.debug(f"当前工作目录: {os.getcwd()}")

        # 启动日志定期清理任务
        schedule_log_cleanup(days_to_keep=7, interval_hours=24)

    def _setup_ui_components(self) -> None:
        """初始化UI组件"""
        # 初始化股市状态条，初始隐藏
        self.market_status_bar = MarketStatusBar(self)
        self.market_status_bar.hide()

        # 初始化UI，初始隐藏
        self.table = StockTable(self)
        self.table.hide()
        layout = QtWidgets.QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)  # 移除边距，使表格紧贴窗口边缘
        layout.setSpacing(0)
        layout.addWidget(self.market_status_bar)  # 添加状态条
        layout.addWidget(self.table)

        self.setLayout(layout)

        # 设置样式
        self.setSizePolicy(
            QtWidgets.QSizePolicy.Policy.Preferred,
            QtWidgets.QSizePolicy.Policy.Preferred,
        )  # type: ignore

        # 初始化透明度缓存，避免 paintEvent 高频读取配置
        from stock_monitor.core.config_center import config_center

        self._transparency = config_center.get_int(ConfigKeys.TRANSPARENCY, 80)

        # 初始化任务栏行情条（可选功能）
        self.taskbar_quote_bar = None
        # 任务栏行情条激活时，主浮窗与其二选一，不再自动显示
        self._taskbar_active = False
        self._setup_taskbar_quote_bar()

        # 从配置中读取字体大小和字体族并更新表格
        self.update_font_size()

        # 初始化菜单
        # 创建右键菜单，使用独立的菜单类确保样式不会被其他界面影响
        self.menu = AppContextMenu(self)
        self.action_settings = self.menu.addAction("设置")
        self.menu.addSeparator()
        self.action_quit = self.menu.addAction("退出")
        if self.action_settings is not None:
            self.action_settings.triggered.connect(self.open_settings)
        if self.action_quit is not None:
            self.action_quit.triggered.connect(self.quit_application)

        # 确保菜单项连接正确，避免功能不稳定
        if self.action_settings is not None:
            self.action_settings.setMenuRole(
                QtGui.QAction.MenuRole.ApplicationSpecificRole
            )
        if self.action_quit is not None:
            self.action_quit.setMenuRole(QtGui.QAction.MenuRole.ApplicationSpecificRole)

        # 初始化数据
        self.settings_dialog = None
        self.refresh_interval = config_center.get_int(ConfigKeys.REFRESH_INTERVAL, 5)
        self.current_user_stocks = self.viewModel.load_user_stocks()

        # Workers 初始化移动到了 ViewModel，这里不需要初始化 RefreshWorker
        # 信号连接也在 __init__ 中完成了
        # self.viewModel.stock_data_updated.connect(self._handle_refresh_data)
        # self.viewModel.refresh_error_occurred.connect(self._handle_refresh_error)

        # 初始化状态条

        # 加载状态指示器，初始隐藏
        self.loading_label = QtWidgets.QLabel("⏳ 数据加载中...")
        self.loading_label.setObjectName("LoadingLabel")
        self.loading_label.hide()
        layout.addWidget(self.loading_label)

        app_logger.info(
            f"初始化配置: 刷新间隔={self.refresh_interval}, 自选股={self.current_user_stocks}"
        )

        # 启动刷新线程和信号连接
        # 启动后台刷新线程 (通过 ViewModel)
        self.setup_refresh_worker()

        # 启动时立即更新一次数据库
        # 延迟一点时间再更新数据库，避免与市场状态更新冲突
        timer = QtCore.QTimer(self)
        timer.setSingleShot(True)
        timer.timeout.connect(self.viewModel.check_and_update_database)
        timer.start(2000)

        # 不再在这里显示窗口，而是在_try_load_session_cache或_on_refresh_update中显示
        # 为自身和子控件安装事件过滤器
        self.install_event_filters(self)
        # 但是排除菜单，避免菜单事件被拦截
        if hasattr(self, "menu"):
            self.menu.removeEventFilter(self)

        # 立即更新市场状态条，提高优先级
        # 确保窗口尽快显示，然后再更新市场状态（任务栏行情条激活时不弹出）
        if not self._taskbar_active and not self.isVisible():
            self.show()
            self.load_position()
            self.raise_()

        app_logger.info("主窗口初始化完成")
        app_logger.debug("主窗口UI组件初始化完成")

    def setup_refresh_worker(self) -> None:
        """设置刷新工作线程"""
        # 启动后台刷新线程 (通过 ViewModel)，数据由后台线程获取后通过信号推送
        # 注意：不在主线程中同步调用 refresh_now()，避免阻塞界面弹出
        self.viewModel.start_workers(self.current_user_stocks, self.refresh_interval)

    def _handle_refresh_error(self) -> None:
        """处理刷新错误 - 在主线程中执行"""
        try:
            app_logger.error("连续多次刷新失败")
            error_stocks = [
                StockRowData(
                    code="网络连接异常",
                    name="网络连接异常",
                    price="--",
                    change_str="--",
                    color_hex=COLORS.STOCK_NEUTRAL,
                    seal_vol="",
                    seal_type="",
                )
            ] * max(3, len(self.current_user_stocks))
            self.update_table_signal.emit(error_stocks)

            # 即使出错也要显示窗口，避免一直隐藏（任务栏行情条激活时不弹出）
            if not self._taskbar_active and not self.isVisible():
                self.show()
                self.load_position()
                self.raise_()
        except Exception as e:
            app_logger.error(f"处理刷新错误时出错: {e}")

    def _handle_refresh_data(self, data, all_failed=False) -> None:
        """
        处理刷新数据更新 - 在主线程中执行

        Args:
            data: 股票数据列表
            all_failed: 是否所有股票都获取失败
        """
        try:
            # 1. 停止加载超时计时器
            self._loading_timer.stop()

            # 缓存最新数据副本，用于即时重排交互优化
            self._last_data = data

            # 2. 对返回的数据进行强制排序以同步 UI 列表顺序
            data = sort_stocks_by_user_order(data, self.current_user_stocks)

            # 3. 更新表格数据
            self.update_table_signal.emit(data)

            # 3b. 同步推送到任务栏行情条（如启用）
            if getattr(self, "taskbar_quote_bar", None) is not None:
                try:
                    self.taskbar_quote_bar.set_stocks(data)
                except Exception as e:
                    app_logger.debug(f"更新任务栏行情条失败: {e}")

            # 3c. 同步推送到托盘降级面板（如已启用）
            if hasattr(self, "tray_icon") and self.tray_icon:
                if hasattr(self.tray_icon, "update_quote_fallback"):
                    try:
                        self.tray_icon.update_quote_fallback(data)
                    except Exception as e:
                        app_logger.debug(f"更新托盘降级面板失败: {e}")

            # 仅在首次加载数据且窗口未显示时才强制显示
            # 任务栏行情条激活时，主浮窗与其二选一，不自动弹出
            if not hasattr(self, "_first_show_done") or not self._first_show_done:
                if not self._taskbar_active and not self.isVisible():
                    self.show()
                    self.load_position()
                    self.raise_()
                self._first_show_done = True

            # 如果窗口可见，确保子组件也可见
            if self.isVisible():
                self.market_status_bar.show()
                self.table.show()

            # 隐藏加载状态 (由于有了 QTimer，这里仅作为成功时的正常关闭)
            self.loading_label.hide()

            # 调整窗口大小
            self.adjust_window_height()

            # 保存会话缓存（仅当数据有效时）
            # 如果所有股票都获取失败，不保存缓存，避免下次启动加载到无效数据
            if not all_failed:
                try:
                    self.viewModel.save_session([self.pos().x(), self.pos().y()], data)
                except Exception as e:
                    app_logger.warning(f"保存会话缓存失败: {e}")
        except Exception as e:
            app_logger.error(f"刷新更新处理失败: {e}")

    def _try_load_session_cache(self) -> bool:
        """尝试加载会话缓存以加快启动速度；命中缓存返回 True，否则 False。"""
        try:
            cached_session = self.viewModel.load_session()
            if cached_session:
                # 恢复窗口位置
                pos = cached_session.get("window_position")
                if pos and isinstance(pos, list) and len(pos) == 2:
                    self.move(pos[0], pos[1])

                # 显示缓存的股票数据
                stock_data = cached_session.get("stock_data")
                if stock_data:
                    self.viewModel.set_latest_stock_data(stock_data)
                    self.update_table_signal.emit(stock_data)

                # 显示窗口和所有组件
                self.market_status_bar.show()
                self.table.show()
                if not self._taskbar_active:
                    self.show()
                    self.raise_()
                    self.activateWindow()

                app_logger.info("使用会话缓存快速启动界面")
                return True
            else:
                # 没有缓存：立即显示加载中状态，不再等待数据
                if not self._taskbar_active:
                    self.show()
                    self.load_position()
                    self.raise_()
                self.loading_label.show()
                app_logger.info("无会话缓存，立即显示窗口，等待后台数据")

        except Exception as e:
            app_logger.warning(f"加载会话缓存失败: {e}")
            # 出错时也立即显示窗口，不阻塞用户
            if not self._taskbar_active:
                self.show()
                self.load_position()
                self.raise_()
            self.loading_label.show()

        return False

    def save_position(self) -> None:
        """保存窗口位置到配置文件（防抖落盘，避免拖拽/隐藏高频写盘）"""
        pos = self.pos()
        config_center.set_deferred(
            ConfigKeys.WINDOW_POS, [pos.x(), pos.y()], publish_event=False
        )

    def load_position(self) -> None:
        """从配置文件加载窗口位置"""
        pos = config_center.get("window_pos")
        if pos and isinstance(pos, list) and len(pos) == 2:
            self.move(pos[0], pos[1])
        else:
            self.move_to_bottom_right()

    def open_settings(self) -> None:
        """打开设置对话框"""
        if self.settings_dialog is None:
            self.settings_dialog = NewSettingsDialog(main_window=self)
            self.settings_dialog.config_changed.connect(self.on_config_changed)
            # 连接手动复盘请求信号
            self.settings_dialog.manual_report_requested.connect(
                self.on_manual_report_requested
            )
        self.settings_dialog.show()

    def handle_context_menu(self, event) -> bool:
        """自定义右键菜单，支持选择特定股票查看波浪图"""
        # 1. 映射点击位置到 table 的 viewport 坐标系
        pos = self.table.viewport().mapFromGlobal(QtGui.QCursor.pos())
        index = self.table.indexAt(pos)

        selected_stock = None
        if index.isValid():
            row = index.row()
            if row < len(self.table._model._data):
                selected_stock = self.table._model._data[row]

        # 2. 创建右键菜单
        menu = AppContextMenu(self)

        if selected_stock:
            # 找到股票了，添加 "波浪图" 菜单项
            action_wave = menu.addAction("📈 波浪图")
            action_wave.triggered.connect(
                lambda: self.show_wave_chart_dialog(
                    selected_stock.code, selected_stock.name
                )
            )
            menu.addSeparator()

        action_settings = menu.addAction("设置")
        menu.addSeparator()
        action_quit = menu.addAction("退出")

        action_settings.triggered.connect(self.open_settings)
        action_quit.triggered.connect(self.quit_application)

        # 设置 MenuRole (规避 Qt 菜单项的系统特殊劫持行为)
        action_settings.setMenuRole(QtGui.QAction.MenuRole.ApplicationSpecificRole)
        action_quit.setMenuRole(QtGui.QAction.MenuRole.ApplicationSpecificRole)

        # 弹出菜单
        menu.popup(QtGui.QCursor.pos())
        event.accept()
        return True

    def show_wave_chart_dialog(self, symbol: str, name: str) -> None:
        """显示波浪理论及斐波那契分析图弹窗"""
        # 确保 symbol 格式正确
        if not symbol.startswith(("sh", "sz", "bj", "hk")):
            if symbol.startswith("6"):
                symbol = "sh" + symbol
            elif symbol.startswith(("0", "3")):
                symbol = "sz" + symbol
            elif symbol.startswith(("4", "8")):
                symbol = "bj" + symbol

        try:
            from stock_monitor.ui.dialogs.wave_chart_dialog import WaveChartDialog

            # 通过 ViewModel 获取 engine 实例
            engine = self.viewModel.get_quant_engine()
            dialog = WaveChartDialog(symbol, name, engine, self)
            dialog.exec()
        except Exception as e:
            app_logger.error(f"打开波浪图弹窗失败: {e}", exc_info=True)
            QtWidgets.QMessageBox.warning(self, "错误", f"打开波浪图弹窗失败: {e}")

    def on_manual_report_requested(self) -> None:
        """处理来自设置界面的手动复盘请求"""
        self.viewModel.trigger_manual_report()

    def _handle_daily_report_ready(self, report_type: str) -> None:
        """后台复盘报告生成完成后的 UI 反馈。

        报告已在 QuantWorker 后台线程生成完毕，此处仅回到 UI 线程提示用户，
        不再阻塞主线程。
        """
        if report_type == "manual":
            QtWidgets.QMessageBox.information(
                self, "复盘报告", "全量复盘报告已生成并推送至企业微信。"
            )

    def on_config_changed(self, stocks, refresh_interval) -> None:
        """当配置更改时的处理函数"""
        app_logger.info(
            f"接收到配置更改信号: 股票列表={stocks}, 刷新间隔={refresh_interval}"
        )

        # 更新股票列表和刷新间隔
        self.current_user_stocks = stocks
        self.refresh_interval = refresh_interval

        # 更新后台刷新线程的配置 (通过 ViewModel)
        self.viewModel.update_workers_config(stocks, refresh_interval)

        # UX 优化：在触发异步刷新前，先利用上一次缓存数据按照新顺序进行本地即时重排，实现“零延迟”响应
        if hasattr(self, "_last_data") and self._last_data:
            stock_order_map = {code: i for i, code in enumerate(stocks)}
            # 1. 过滤并重排现有数据
            resorted_data = sorted(
                [
                    d
                    for d in self._last_data
                    if (d.code if hasattr(d, "code") else getattr(d, "name", ""))
                    in stock_order_map
                ],
                key=lambda x: stock_order_map.get(
                    x.code if hasattr(x, "code") else getattr(x, "name", ""), 999
                ),
            )
            # 2. 补齐新加入股票的占位
            existing_codes = {
                (d.code if hasattr(d, "code") else getattr(d, "name", ""))
                for d in resorted_data
            }
            for code in stocks:
                if code not in existing_codes:
                    resorted_data.insert(
                        stock_order_map[code],
                        StockRowData(
                            code=code,
                            name="加载中",
                            price="--",
                            change_str="--",
                            color_hex=COLORS.STOCK_NEUTRAL,
                            seal_vol="",
                            seal_type="",
                        ),
                    )
            # 立即渲染，消除 2s 等待感
            self.update_table_signal.emit(resorted_data)

        # 更新主题透明度缓存
        new_transparency = config_center.get_int(ConfigKeys.TRANSPARENCY, 80)
        if new_transparency != getattr(self, "_transparency", None):
            self._transparency = new_transparency
            self.request_update()  # 节流重绘请求

        # 立即同步刷新显示（跳过占位，因为上面已经完成了更有意义的本地重排渲染）
        self.refresh_now(stocks, skip_placeholders=True)

        # 更新主窗口字体大小
        self.update_font_size()

        # 同步任务栏行情条配置（每页数量/轮播间隔/显示字段实时生效）
        self._reconfigure_taskbar_quote_bar()

    def _reconfigure_taskbar_quote_bar(self) -> None:
        """将最新配置应用到运行中的任务栏行情条，无需重启。"""
        bar = getattr(self, "taskbar_quote_bar", None)
        if bar is None:
            return
        from stock_monitor.core.config_center import config_center

        try:
            bar.configure(
                per_page=config_center.get_int(ConfigKeys.TASKBAR_PER_PAGE, 3),
                carousel_interval_sec=config_center.get_int(
                    ConfigKeys.TASKBAR_CAROUSEL_INTERVAL, 5
                ),
                carousel_enabled=True,
                show_price=config_center.get_bool(ConfigKeys.TASKBAR_SHOW_PRICE, True),
                show_change=config_center.get_bool(
                    ConfigKeys.TASKBAR_SHOW_CHANGE, True
                ),
                show_dark_flow=config_center.get_bool(
                    ConfigKeys.TASKBAR_SHOW_DARK_FLOW, False
                ),
                show_seal=config_center.get_bool(ConfigKeys.TASKBAR_SHOW_SEAL, True),
            )
        except Exception as e:
            app_logger.warning(f"更新任务栏行情条配置失败: {e}")

    def request_update(self) -> None:
        """请求 UI 更新（节流模式，合并 50ms 内的多次请求）"""
        # [SAFETY] 检查属性是否已初始化，避免初始化顺序问题
        if not hasattr(self, "_pending_update"):
            return

        if not self._pending_update:
            self._pending_update = True
            self._update_timer.start()

    def _do_update(self) -> None:
        """执行实际的 UI 更新（由节流计时器触发）"""
        # [SAFETY] 检查属性是否已初始化
        if hasattr(self, "_pending_update"):
            self._pending_update = False
        self.update()
        app_logger.debug("UI 更新已节流合并")

    def _on_config_changed_event(self, event) -> None:
        """配置变更事件的幂等 UI 刷新回调"""
        try:
            key = None
            if isinstance(event.data, dict):
                key = event.data.get("key")
            if key in (ConfigKeys.FONT_FAMILY, ConfigKeys.FONT_SIZE):
                self.update_font_size()
            elif key == ConfigKeys.TRANSPARENCY:
                # 刷新透明度缓存，否则 paintEvent 仍用旧值渲染
                new_transparency = config_center.get_int(ConfigKeys.TRANSPARENCY, 80)
                if new_transparency != getattr(self, "_transparency", None):
                    self._transparency = new_transparency
                self.request_update()
        except Exception as e:
            app_logger.warning(f"处理配置变更事件失败: {e}")

    def update_font_size(self) -> None:
        """更新主窗口字体大小"""
        try:
            # 优先使用内存预览值，避免取消时也落盘
            font_family = getattr(self, "_preview_font_family", None)
            font_size = getattr(self, "_preview_font_size", None)

            if font_family is None:
                font_family = config_center.get_str(ConfigKeys.FONT_FAMILY, "微软雅黑")
            if font_size is None:
                font_size = config_center.get_int(ConfigKeys.FONT_SIZE, 13)

            font_size = sanitize_font_size(font_size)

            app_logger.info(f"更新主窗口字体: {font_family}, {font_size}px")

            # 主窗口字体
            self.setObjectName("MainWindow")

            # 更新表格字体
            if hasattr(self, "table") and self.table:
                self.table.set_font_size(font_family, font_size)
                # 触发窗口更新样式
                from stock_monitor.ui.styles import load_global_stylesheet

                qss = load_global_stylesheet(font_family, font_size)
                if qss:
                    # 确保在应用全局样式时，MainWindow 的直角属性被显式保留
                    # 将 #MainWindow 的直角定义追加到 QSS 末尾，利用 CSS 层叠特性覆盖可能的冲突
                    corner_fix_qss = """
                    #MainWindow {
                        background-color: transparent;
                        border: none;
                        border-radius: 0px;
                    }
                    """
                    self.setStyleSheet(qss + corner_fix_qss)

            # 调整主窗口高度
            self.adjust_window_height()
        except Exception as e:
            app_logger.error(f"更新主窗口字体大小失败: {e}")

    def _schedule_topmost_restore(self, delay_ms: int = 0) -> None:
        """合并置顶修正请求，避免重复抢占。"""
        if getattr(self, "_topmost_restore_pending", False):
            return

        self._topmost_restore_pending = True

        def _restore() -> None:
            """延迟回调：清除待办标志并执行置顶修正。"""
            self._topmost_restore_pending = False
            self._ensure_topmost()

        QtCore.QTimer.singleShot(delay_ms, _restore)

    def showEvent(self, event: QtGui.QShowEvent) -> None:
        """窗口显示事件：调度一次置顶修正。"""
        super().showEvent(event)
        self._schedule_topmost_restore()

    def changeEvent(self, event: QtCore.QEvent) -> None:
        """窗口状态变化事件：失去激活时延迟调度置顶修正。"""
        super().changeEvent(event)
        if (
            event.type() == QtCore.QEvent.Type.ActivationChange
            and not self.isActiveWindow()
        ):
            self._schedule_topmost_restore(100)

    def moveEvent(self, event: QtGui.QMoveEvent) -> None:
        """窗口移动事件：调度一次置顶修正。"""
        super().moveEvent(event)
        self._schedule_topmost_restore()

    def resizeEvent(self, event: QtGui.QResizeEvent) -> None:
        """窗口尺寸变化事件：调度一次置顶修正。"""
        super().resizeEvent(event)
        self._schedule_topmost_restore()

    def nativeEvent(self, event_type, message) -> tuple:
        """原生事件钩子：委托 DraggableWindowMixin 处理标题栏拖拽。

        Returns:
            tuple: (handled, result)；未处理时返回 (False, 0)。
        """
        handled, result = DraggableWindowMixin.nativeEvent(self, event_type, message)
        if handled:
            return handled, result
        return False, 0

    def refresh_now(self, stocks_list=None, skip_placeholders=False) -> None:
        """
        发起立即刷新请求（异步）
        不再阻塞 UI 线程，实际更新由 _handle_refresh_data 信号处理器完成
        """
        if stocks_list is None:
            stocks_list = self.current_user_stocks

        try:
            # 更新本地缓存的列表
            self.current_user_stocks = stocks_list

            # 开启 10s 超时强制收敛，解决“数据加载中”状态残留问题
            self._loading_timer.start(10000)

            # 仅在非跳过模式下发送占位数据 (UX 优化: 防止覆盖本地重排的结果)
            if not skip_placeholders:
                placeholder_data = []
                for code in stocks_list:
                    # 填充符合 StockRowData 定义的数据
                    placeholder_data.append(
                        StockRowData(
                            code=code,
                            name="加载中",
                            price="--",
                            change_str="--",
                            color_hex=COLORS.STOCK_NEUTRAL,
                            seal_vol="",
                            seal_type="",
                        )
                    )
                self.update_table_signal.emit(placeholder_data)
                # 显示加载状态提示
                self.loading_label.show()

            # 通过 ViewModel 向后台 Worker 发放刷新指令
            app_logger.debug(f"请求手动异步刷新: {len(stocks_list)} 只股票")
            self.viewModel.request_immediate_refresh(stocks_list)

        except Exception as e:
            app_logger.error(f"发起异步刷新请求失败: {e}")
            self.loading_label.hide()
            self._loading_timer.stop()

    def _on_loading_timeout(self) -> None:
        """加载状态超时处理"""
        if hasattr(self, "loading_label") and self.loading_label.isVisible():
            self.loading_label.hide()
            app_logger.warning("刷新请求超时 (10s)，强制收敛加载状态")

    def paintEvent(self, event) -> None:
        """窗口绘制事件，用于绘制半透明背景"""
        painter = QtGui.QPainter(self)
        painter.setRenderHint(QtGui.QPainter.RenderHint.Antialiasing)  # type: ignore
        rect = self.rect()

        # 读取缓存的透明度配置，不进行昂贵的容器获取和IO查找
        transparency = getattr(self, "_transparency", 80)

        if hasattr(self, "_preview_transparency"):
            transparency = self._preview_transparency

        alpha = compute_background_alpha(transparency)
        bg_color = QtGui.QColor(30, 30, 30, alpha)
        painter.setBrush(bg_color)
        painter.setPen(QtCore.Qt.PenStyle.NoPen)  # type: ignore
        painter.drawRect(rect)

    def adjust_window_height(self) -> None:
        """根据内容调整窗口高度和宽度"""
        if self.table.rowCount() == 0:
            return  # 无数据时不调整，避免窗口高度异常

        vh = self.table.verticalHeader()
        row_height = vh.sectionSize(0)
        layout_margin = 0
        table_height = self.table.rowCount() * row_height
        new_height = table_height + layout_margin + self.market_status_bar.height()
        # 不使用绝对高度限制，改用 resize 让窗口可以自适应内容

        table_width = sum(
            self.table.columnWidth(col) for col in range(self.table.columnCount())
        )

        # 预留一点额外空间避免滚动条闪烁
        target_width = table_width + 5
        target_height = new_height + 5

        # 不要使用 setFixedSize，这样在高分辨率或不同字体时会导致窗口卡死，允许用户自由调整
        self.setMinimumSize(target_width, min(target_height, 200))
        self.resize(target_width, target_height)

        self.request_update()  # 节流布局更新
        self.updateGeometry()

    def closeEvent(self, event: QtGui.QCloseEvent) -> None:
        """窗口关闭事件处理：点 X（或 Alt+F4）仅最小化到系统托盘。

        资源释放在应用退出流程中由 :meth:`_shutdown_resources` 统一执行，因此
        这里不做任何破坏性清理（不断信号、不销毁托盘、不停止工作线程、不关库），
        否则关闭窗口即销毁托盘 + ``setQuitOnLastWindowClosed(False)`` 会导致进程
        变成无法退出的僵尸进程。
        """
        app_logger.info("主窗口关闭事件触发：最小化到系统托盘")
        event.ignore()
        self.hide()

    def hideEvent(self, event: QtGui.QHideEvent) -> None:
        """
        窗口隐藏事件处理
        保存当前状态以便快速恢复
        """
        try:
            # 保存窗口位置（用于下次启动时快速恢复）
            self.save_position()
        except Exception as e:
            app_logger.warning(f"hideEvent 保存位置失败：{e}")

        super().hideEvent(event)
