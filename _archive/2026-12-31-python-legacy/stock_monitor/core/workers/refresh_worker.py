import datetime

from PyQt6 import QtCore

from stock_monitor.core.market.market_manager import MarketManager
from stock_monitor.utils.logger import app_logger

from .base import DEFAULT_STOP_TIMEOUT_MS, wait_for_thread_stop


class RefreshWorker(QtCore.QThread):
    """
    后台刷新工作线程

    负责在后台定期获取股票数据并更新UI。
    使用独立线程避免阻塞主UI线程。

    Signals:
        data_updated: 数据更新信号，参数为(股票列表, 是否全部失败)
        refresh_error: 刷新错误信号，连续失败时触发

    Attributes:
        refresh_interval: 刷新间隔（秒）
        current_user_stocks: 当前用户自选股列表
    """

    # 定义信号
    data_updated = QtCore.pyqtSignal(list, bool)  # 数据列表, 是否全部失败
    refresh_error = QtCore.pyqtSignal()
    # 封单骤减预警：采集线程内判定完成，投递主线程弹窗（参数为 SealAlertEvent 列表）
    seal_alert_triggered = QtCore.pyqtSignal(list)

    def __init__(self) -> None:
        """初始化刷新工作线程"""
        super().__init__()
        self._is_running = False
        self.refresh_interval = 5
        self.current_user_stocks: list[str] = []
        self._lock = QtCore.QMutex()  # 使用Qt互斥锁
        self._consecutive_failures = 0
        self._max_consecutive_failures = 3
        self._max_startup_retries = 10  # 开机启动时首次获取数据的最大重试次数
        self._closing_data_fetched = False  # 当日收盘数据是否已获取
        self._closing_data_date = None  # 记录获取收盘数据的日期，用于次日重置
        self._last_market_open = None  # 追踪上次市场开闭状态，用于检测状态转换
        self._initial_update_done = False  # 首次更新是否完成

        # 封单骤减预警状态机（纯 Python，仅供采集线程使用）
        from stock_monitor.core.workers.seal_alert import SealAlertTracker

        self._seal_tracker = SealAlertTracker()
        self._seal_alerts: list = []  # 每轮采集暂存的预警事件

        # 线程同步机制：用于支持立即触发刷新
        self._wait_condition = QtCore.QWaitCondition()
        self._manual_trigger_flag = False

    def start_refresh(self, user_stocks: list[str], refresh_interval: int) -> None:
        """
        启动刷新

        Args:
            user_stocks: 用户股票列表
            refresh_interval: 刷新间隔（秒）
        """
        self._lock.lock()
        try:
            self.current_user_stocks = user_stocks
            self.refresh_interval = refresh_interval
            # 启动判定与 start() 必须在同一把锁内完成，避免快速连续调用时
            # isRunning() 尚未变真而重复启动线程（QThread::start 重复调用告警）
            if not self.isRunning():
                self._is_running = True
                self.start()
        finally:
            self._lock.unlock()

        app_logger.info_ctx("后台刷新线程已启动", interval=self.refresh_interval)

    def stop_refresh(self) -> None:
        """停止刷新线程（轮询等待线程真正结束，避免固定 wait 误判）。"""
        # 与 run()/_smart_sleep 的读写统一在 _lock 下进行，并唤醒 QWaitCondition，
        # 让休眠中的线程立即感知停止标志（而非等下一个 500ms 片超时）
        self._lock.lock()
        try:
            self._is_running = False
            self._wait_condition.wakeAll()
        finally:
            self._lock.unlock()
        if not wait_for_thread_stop(self):
            app_logger.warning(
                f"后台刷新线程停止超时（>{DEFAULT_STOP_TIMEOUT_MS}ms），线程可能仍在收尾"
            )
        app_logger.info("后台刷新线程已停止")

    def update_stocks(self, user_stocks: list[str]) -> None:
        """更新用户股票列表"""
        self._lock.lock()
        self.current_user_stocks = user_stocks
        self._lock.unlock()
        app_logger.info(f"刷新线程股票列表已更新: {user_stocks}")

    def update_interval(self, refresh_interval: int) -> None:
        """更新刷新间隔"""
        self._lock.lock()
        self.refresh_interval = refresh_interval
        self._lock.unlock()
        app_logger.info(f"刷新线程间隔已更新: {refresh_interval}")

    def _configure_seal_alert(self) -> None:
        """从配置中心热更新封单预警参数（每轮刷新前调用）。"""
        try:
            from stock_monitor.core.config_center import config_center
            from stock_monitor.core.workers.seal_alert import SealAlertConfig

            cfg = SealAlertConfig.from_dict(
                {
                    key: config_center.get(key, default)
                    for key, default in {
                        "seal_alert_enabled": True,
                        "seal_alert_window": 180,
                        "seal_alert_decay_ratio": 0.40,
                        "seal_alert_min_seal_amount": 10_000_000.0,
                        "seal_alert_min_net_outflow": 3_000_000.0,
                        "seal_alert_cooldown": 180,
                        "seal_alert_open_board": True,
                        "seal_alert_min_seal_duration": 180,
                        "seal_alert_sample_interval": 5,
                    }.items()
                }
            )
            self._seal_tracker.configure(cfg)
        except Exception as e:
            app_logger.debug(f"读取封单预警配置失败，沿用默认值: {e}")

    def _on_raw_quote(self, code: str, info: dict) -> None:
        """采集线程回调：把单只股票原始行情喂入封单预警状态机。"""
        try:
            alerts = self._seal_tracker.update(code, info, name=info.get("name", ""))
            self._seal_alerts.extend(alerts)
        except Exception as e:
            app_logger.debug(f"封单预警状态更新异常（忽略）: {e}")

    def trigger_now(self) -> None:
        """立即触发一次刷新（中断当前的休眠）"""
        self._lock.lock()
        self._manual_trigger_flag = True
        self._wait_condition.wakeAll()
        self._lock.unlock()
        app_logger.debug("收到手动刷新请求，已唤醒刷新线程")

    def run(self) -> None:
        """线程执行入口"""
        # 快速预热，首次数据获取时自然完成初始化
        app_logger.info("后台刷新线程启动...")
        self.msleep(200)

        if not self._is_running:
            return

        # 首次启动标记：无论是否开市，都先获取一次数据
        first_fetch_done = False
        startup_retry_count = 0  # 首次获取重试计数

        # 循环热路径使用：只导入一次（模块级缓存，避免每轮字典查找）
        from stock_monitor.core.market.stock_manager import stock_manager

        while self._is_running:
            try:
                # 获取当前配置
                self._lock.lock()
                local_user_stocks = self.current_user_stocks[:]
                local_refresh_interval = self.refresh_interval
                self._lock.unlock()

                # 检查是否需要等待下次刷新（无股票时）
                if not local_user_stocks:
                    app_logger.debug("没有自选股，休眠等待...")
                    self._smart_sleep(5)
                    continue

                # 重置手动触发标志
                self._lock.lock()
                is_manual = self._manual_trigger_flag
                self._manual_trigger_flag = False
                self._lock.unlock()

                # 检查市场状态（首次启动或手动触发跳过此检查，确保至少获取一次数据）
                market_open = MarketManager().is_market_open()
                force_fetch = not first_fetch_done or is_manual

                # 检测开市→闭市的状态转换，重置收盘数据获取标志
                # 解决中午休市(11:30)消费掉下午收盘(15:00)唯一获取机会的问题
                if self._last_market_open is True and not market_open:
                    self._lock.lock()
                    try:
                        self._closing_data_fetched = False
                    finally:
                        self._lock.unlock()
                    app_logger.info("检测到市场从开市转为闭市，重置收盘数据获取标志")
                self._last_market_open = market_open

                # 每日重置收盘数据获取标记
                today = datetime.date.today()
                self._lock.lock()
                try:
                    if self._closing_data_date != today:
                        self._closing_data_fetched = False
                        self._closing_data_date = today
                finally:
                    self._lock.unlock()

                # 如果市场关闭且不是首次/手动启动，则尝试获取收盘数据或休眠等待
                if not market_open and not force_fetch:
                    # 休市后尝试获取一次收盘数据
                    if not self._closing_data_fetched:
                        app_logger.info("市场已关闭，尝试获取收盘数据...")
                        self._fetch_closing_data(local_user_stocks)
                    sleep_duration = self._get_pre_market_sleep_time()
                    if sleep_duration < 60:
                        app_logger.debug(f"临近开市，缩短休眠至{sleep_duration}秒")
                    else:
                        app_logger.debug("市场已关闭，休眠等待开市...")
                    self._smart_sleep(sleep_duration, check_interval=True)
                    continue

                # 获取数据
                # app_logger.debug(f"开始刷新 {len(local_user_stocks)} 只股票数据")

                # 封单骤减预警：热更新配置并清空本轮事件暂存
                self._configure_seal_alert()
                self._seal_alerts = []

                # 使用 stock_manager 获取和处理数据
                stock_manager.set_raw_quote_callback(self._on_raw_quote)
                stocks, failed_count = stock_manager.fetch_and_process_stocks(
                    local_user_stocks,
                    wait_for_quant_data=False,  # 始终异步获取量化数据，避免阻塞UI
                )

                # 把采集线程内判定出的预警投递主线程弹窗
                if self._seal_alerts:
                    self.seal_alert_triggered.emit(list(self._seal_alerts))
                    self._seal_alerts = []

                # 检查变化并更新
                force_update = not self._initial_update_done
                # 使用 stock_manager 进行变更检测
                if force_update or stock_manager.has_stock_data_changed(stocks):
                    stock_manager.update_last_stock_data(stocks)
                    if not self._initial_update_done:
                        self._initial_update_done = True
                        app_logger.info("首次数据更新完成")

                    # 发送信号
                    self.data_updated.emit(
                        stocks,
                        failed_count == len(local_user_stocks)
                        and len(local_user_stocks) > 0,
                    )

                # 连续失败计数：全部失败递增并在达阈值时告警，未全部失败才清零
                all_failed = (
                    failed_count == len(local_user_stocks)
                    and len(local_user_stocks) > 0
                )
                self._lock.lock()
                try:
                    if all_failed:
                        self._consecutive_failures += 1
                        current_failures = self._consecutive_failures
                    else:
                        self._consecutive_failures = 0
                        current_failures = 0
                finally:
                    self._lock.unlock()

                if all_failed and current_failures >= self._max_consecutive_failures:
                    self.refresh_error.emit()
                    self._lock.lock()
                    try:
                        self._consecutive_failures = 0
                    finally:
                        self._lock.unlock()

                # 标记首次获取已完成（仅当成功获取到数据时）
                # 如果全部失败，不标记完成，继续重试获取数据
                if not first_fetch_done:
                    should_continue, startup_retry_count = (
                        self._handle_first_fetch_result(
                            failed_count, len(local_user_stocks), startup_retry_count
                        )
                    )
                    if not should_continue:
                        continue  # 跳过后续休眠，立即重试
                    first_fetch_done = True

                # 休眠
                sleep_time = local_refresh_interval
                if sleep_time < 1:
                    sleep_time = 1

                self._smart_sleep(sleep_time, check_interval=True)

            except Exception as e:
                # 缩小异常捕获范围风险高（循环体依赖外部行情服务，边界模糊），
                # 先保留统一兜底但补全堆栈，便于区分网络故障与编程错误
                app_logger.error(f"行情刷新异常: {e}", exc_info=True)
                self._lock.lock()
                try:
                    self._consecutive_failures += 1
                    current_failures = self._consecutive_failures
                finally:
                    self._lock.unlock()

                if current_failures >= self._max_consecutive_failures:
                    self.refresh_error.emit()
                    self._lock.lock()
                    try:
                        self._consecutive_failures = 0
                    finally:
                        self._lock.unlock()
                    self._exponential_backoff_sleep(current_failures)
                else:
                    self._smart_sleep(5)

    def _smart_sleep(self, duration, check_interval=False) -> None:
        """
        智能休眠，支持快速响应停止信号和配置变更

        Args:
            duration: 休眠时长(秒)
            check_interval: 是否检查刷新间隔变更
        """
        # 将时长转换为0.5秒的时间片
        steps = int(duration * 2)
        if steps < 1:
            steps = 1

        current_interval = self.refresh_interval

        for _ in range(steps):
            if not self._is_running:
                return

            # 使用 try-finally 确保锁释放，避免死锁
            self._lock.lock()
            try:
                # 使用 QWaitCondition 在锁上等待，支持超时唤醒
                # wait 会在等待时释放锁，被唤醒或超时后重新获取锁
                self._wait_condition.wait(self._lock, 500)

                # 检查是否由于手动触发或停止而提前退出
                if self._manual_trigger_flag or not self._is_running:
                    return

                # 如果需要检查配置变更
                if check_interval:
                    new_interval = self.refresh_interval
                    # 如果刷新间隔变小了，立即结束休眠以应用新配置
                    if new_interval < current_interval:
                        return
                    current_interval = new_interval
            finally:
                self._lock.unlock()

    def _exponential_backoff_sleep(
        self, attempt: int, base_delay: float = 1.0, max_delay: float = 60.0
    ) -> None:
        """指数退避休眠（网络异常场景使用）"""
        delay = min(base_delay * (2**attempt), max_delay)
        app_logger.debug(f"网络异常，指数退避：{delay:.1f}s (attempt={attempt})")
        return self._smart_sleep(delay)

    def _get_pre_market_sleep_time(self) -> int:
        """
        获取盘前休眠时间

        临近开市时缩短休眠时间，确保能快速响应开盘

        Returns:
            int: 休眠时间（秒）
        """
        now = datetime.datetime.now()
        t = now.time()

        # 周末直接返回长休眠
        if now.weekday() >= 5:
            return 60

        # 9:10-9:15 临近上午开市（9:15开始获取行情）
        if datetime.time(9, 10) <= t < datetime.time(9, 15):
            return 5

        # 12:55-13:00 临近下午开市
        if datetime.time(12, 55) <= t < datetime.time(13, 0):
            return 5

        # 其他时间使用正常休眠时间
        return 60

    def _fetch_closing_data(self, user_stocks: list[str]) -> None:
        """
        休市后获取收盘数据

        采用「延迟 + 多次获取」策略，确保拿到最终收盘价：
        1. 先等待数秒，让数据源有时间更新收盘集合竞价的最终价格
        2. 多次获取（每次间隔数秒），确保数据源已完全刷新

        Args:
            user_stocks: 用户股票列表
        """
        # 收盘数据获取策略配置
        initial_delay = 5  # 首次获取前等待秒数
        total_attempts = 3  # 总获取次数
        retry_interval = 5  # 每次获取间隔秒数

        # 延迟等待，让数据源有时间更新为最终收盘价
        app_logger.info(
            f"等待 {initial_delay} 秒后开始获取收盘数据，确保数据源已更新最终收盘价..."
        )
        # [OPTIMIZED] 使用智能休眠替代 msleep，支持快速响应停止信号
        self._smart_sleep(initial_delay)

        # 多次获取，逐步逼近最终收盘价；仅至少一次拿到有效数据才标记完成，
        # 彻底失败时保持 False，让下一轮循环继续重试（而非当天放弃）
        got_valid_data = False
        for attempt in range(total_attempts):
            if not self._is_running:
                # 停止时不能置 _closing_data_fetched=True：数据并未真正取到，
                # 同日重启刷新还需再走收盘获取路径
                return

            try:
                from stock_monitor.core.market.stock_manager import stock_manager

                stocks, failed_count = stock_manager.fetch_and_process_stocks(
                    user_stocks,
                    wait_for_quant_data=True,  # 收盘数据需要同步等待
                )
                all_failed = failed_count == len(user_stocks) and len(user_stocks) > 0

                if not all_failed and stocks:
                    # 有有效数据，用最新数据覆盖本地
                    stock_manager.update_last_stock_data(stocks)
                    self.data_updated.emit(stocks, False)
                    got_valid_data = True
                    app_logger.info(
                        f"收盘数据获取完成（第{attempt + 1}/{total_attempts}次），"
                        f"已更新 {len(stocks)} 只股票的收盘行情"
                    )
                else:
                    app_logger.warning(
                        f"收盘数据获取失败（第{attempt + 1}/{total_attempts}次），"
                        "无有效数据返回"
                    )

            except Exception as e:
                app_logger.error(
                    f"收盘数据获取异常（第{attempt + 1}/{total_attempts}次）: {e}"
                )

            # 非最后一次获取时，等待后继续
            if attempt < total_attempts - 1:
                # [OPTIMIZED] 使用智能休眠替代 msleep 循环，每 50ms 检查一次停止标志
                # 失败后增加等待时间（指数退避）
                backoff_time = retry_interval * (attempt + 1)
                self._smart_sleep(backoff_time)

        if got_valid_data:
            self._closing_data_fetched = True
        else:
            app_logger.warning("收盘数据获取全部失败，本轮不标记完成，稍后将重试")
        app_logger.info("收盘数据获取流程结束")

    def _handle_first_fetch_result(
        self, failed_count: int, total_count: int, startup_retry_count: int
    ) -> tuple[bool, int]:
        """
        处理首次获取结果

        Args:
            failed_count: 失败的股票数量
            total_count: 总股票数量
            startup_retry_count: 当前重试次数

        Returns:
            (是否应该继续主循环, 更新后的重试次数)
        """
        all_failed = failed_count == total_count and total_count > 0

        if not all_failed:
            app_logger.info("首次行情获取完成，后续将根据市场状态决定是否刷新")
            return True, startup_retry_count

        startup_retry_count += 1
        if startup_retry_count < self._max_startup_retries:
            # 全部失败时，不标记完成，短暂休眠后重试
            # 这通常发生在开机启动时网络尚未就绪
            app_logger.warning(
                f"首次行情获取失败（共{failed_count}只股票），"
                f"第{startup_retry_count}/{self._max_startup_retries}次重试..."
            )
            self._smart_sleep(5)
            return False, startup_retry_count
        else:
            # 达到最大重试次数，放弃重试
            app_logger.error(
                f"首次行情获取失败，已达最大重试次数({self._max_startup_retries})，"
                "放弃重试，将等待下次刷新周期"
            )
            return True, startup_retry_count
