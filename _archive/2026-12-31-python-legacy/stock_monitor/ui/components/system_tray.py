import os
import weakref

from PyQt6 import QtGui, QtWidgets

from stock_monitor.utils.helpers import resource_path
from stock_monitor.utils.logger import app_logger

ICON_FILE = resource_path("icon.ico")


class SystemTray(QtWidgets.QSystemTrayIcon):
    """
    系统托盘类
    负责处理系统托盘图标和相关菜单
    """

    def __init__(self, main_window) -> None:
        """初始化系统托盘图标与右键菜单。

        Args:
            main_window: 主窗口引用，用于显示/设置/退出等动作转发。
        """
        icon = (
            QtGui.QIcon(ICON_FILE)
            if os.path.exists(ICON_FILE)
            else QtWidgets.QApplication.style().standardIcon(
                QtWidgets.QStyle.StandardPixmap.SP_ComputerIcon
            )
        )
        super().__init__(icon)
        self._main_window_ref = weakref.ref(main_window)
        self.menu = QtWidgets.QMenu()
        self.action_show = self.menu.addAction("显示")
        self.action_settings = self.menu.addAction("设置")
        self.menu.addSeparator()
        self.action_quit = self.menu.addAction("退出")
        self.setContextMenu(self.menu)

        self.action_show.triggered.connect(self.show_main_window)
        self.action_settings.triggered.connect(self.open_settings)
        self.action_quit.triggered.connect(self.quit_application)
        self.activated.connect(self.on_activated)

        # 托盘行情降级面板（任务栏嵌入失败时启用）
        self._quote_fallback = None

    @property
    def main_window(self):
        """通过 weakref 访问主窗口，避免循环引用导致内存泄漏。"""
        return self._main_window_ref()

    def enable_quote_fallback(self, stocks=None) -> None:
        """启用托盘行情轮播降级方案。"""
        try:
            from stock_monitor.core.config_center import config_center
            from stock_monitor.ui.widgets.tray_quote_panel import TrayQuotePanel
            from stock_monitor.utils.config_helper import ConfigKeys

            if self._quote_fallback is None:
                self._quote_fallback = TrayQuotePanel(self)
                self._quote_fallback.configure(
                    per_page=config_center.get_int(ConfigKeys.TASKBAR_PER_PAGE, 3),
                    carousel_interval_sec=config_center.get_int(
                        ConfigKeys.TASKBAR_CAROUSEL_INTERVAL, 5
                    ),
                )
            self._quote_fallback.start(stocks)
        except Exception as e:
            app_logger.warning(f"启用托盘行情降级面板失败: {e}", exc_info=True)

    def update_quote_fallback(self, stocks) -> None:
        """向托盘降级面板推送最新行情。"""
        if self._quote_fallback is not None:
            self._quote_fallback.set_stocks(stocks)

    def show_main_window(self) -> None:
        """显示主窗口"""
        mw = self.main_window
        if mw is None:
            app_logger.debug("托盘: 主窗口已释放，跳过显示")
            return
        mw.show()
        mw.raise_()
        mw.activateWindow()
        # 确保置顶生效
        if hasattr(mw, "_ensure_topmost"):
            mw._ensure_topmost()

    def open_settings(self) -> None:
        """打开设置窗口"""
        mw = self.main_window
        if mw is None:
            app_logger.debug("托盘: 主窗口已释放，跳过设置")
            return
        mw.open_settings()

    def quit_application(self) -> None:
        """退出应用程序"""
        mw = self.main_window
        if mw is None:
            app_logger.debug("托盘: 主窗口已释放，跳过退出转发")
            QtWidgets.QApplication.quit()
            return
        mw.quit_application()

    def on_activated(self, reason) -> None:
        """
        托盘图标激活事件处理

        Args:
            reason: 激活原因
        """
        if reason == QtWidgets.QSystemTrayIcon.ActivationReason.Trigger:
            mw = self.main_window
            if mw is None:
                app_logger.debug("托盘: 主窗口已释放，跳过显隐切换")
                return
            if mw.isVisible():
                mw.hide()
            else:
                mw.show()
                mw.raise_()
                mw.activateWindow()
                # 确保置顶生效
                if hasattr(mw, "_ensure_topmost"):
                    mw._ensure_topmost()
        elif reason == QtWidgets.QSystemTrayIcon.ActivationReason.Context:
            self.contextMenu().popup(QtGui.QCursor.pos())
