"""
股市状态条组件
显示整体股市涨跌情况的可视化状态条
"""

from PyQt6 import QtCore, QtGui, QtWidgets

# 常量定义
MARKET_STATUS_BAR_HEIGHT = 3  # 市场状态条高度（像素）- 极窄
DEFAULT_UP_COUNT = 100  # 默认上涨股票数
DEFAULT_DOWN_COUNT = 0  # 默认下跌股票数
DEFAULT_FLAT_COUNT = 0  # 默认平盘股票数
DEFAULT_TOTAL_COUNT = 100  # 默认总股票数


class MarketStatusBar(QtWidgets.QWidget):
    """
    市场状态条组件

    显示市场整体涨跌情况的可视化条形图。
    红色表示上涨股票比例，绿色表示下跌股票比例，灰色表示平盘股票比例。
    """

    def __init__(self, parent=None):
        super().__init__(parent)
        self.up_count = DEFAULT_UP_COUNT
        self.down_count = DEFAULT_DOWN_COUNT
        self.flat_count = DEFAULT_FLAT_COUNT
        self.total_count = DEFAULT_TOTAL_COUNT
        self.setMinimumHeight(MARKET_STATUS_BAR_HEIGHT)
        self.setMaximumHeight(MARKET_STATUS_BAR_HEIGHT)
        self.setSizePolicy(
            QtWidgets.QSizePolicy.Policy.Preferred,
            QtWidgets.QSizePolicy.Policy.Preferred,
        )

        # 创建右键菜单（一次性构建，show_context_menu 只做 popup）
        self.menu = QtWidgets.QMenu(self)
        self.menu.setObjectName("AppContextMenu")
        action_settings = self.menu.addAction("设置")
        action_settings.triggered.connect(self.open_settings)
        self.menu.addSeparator()
        action_quit = self.menu.addAction("退出")
        action_quit.triggered.connect(self.quit_app)
        self.setContextMenuPolicy(QtCore.Qt.ContextMenuPolicy.CustomContextMenu)
        self.customContextMenuRequested.connect(self.show_context_menu)

    def show_context_menu(self, position):
        """显示右键菜单（菜单已在 __init__ 中构建完毕，此处只弹出）。"""
        self.menu.popup(QtGui.QCursor.pos())

    def open_settings(self):
        """打开设置窗口"""
        if self.parent():
            self.parent().open_settings()

    def quit_app(self):
        """退出应用"""
        QtWidgets.QApplication.quit()

    def update_status(self, up_count, down_count, flat_count, total_count):
        """更新状态条显示"""
        self.up_count = up_count
        self.down_count = down_count
        self.flat_count = flat_count
        self.total_count = total_count
        self.update()

    def paintEvent(self, event):
        """绘制状态条（渐变效果）"""
        painter = QtGui.QPainter(self)
        painter.setRenderHint(QtGui.QPainter.RenderHint.Antialiasing)  # type: ignore

        if self.total_count == 0:
            # 如果没有数据，显示红色渐变
            gradient = QtGui.QLinearGradient(0, 0, self.width(), 0)
            gradient.setColorAt(0, QtGui.QColor(231, 76, 60, 220))
            gradient.setColorAt(1, QtGui.QColor(231, 76, 60, 180))
            painter.fillRect(self.rect(), gradient)
            return

        # 计算各部分宽度
        total_width = self.width()
        up_width = int(total_width * self.up_count / self.total_count)
        down_width = int(total_width * self.down_count / self.total_count)
        flat_width = total_width - up_width - down_width  # 剩余部分为平盘

        # 按照 红色(上涨) - 灰色(平盘) - 绿色(下跌) 的顺序绘制
        x_pos = 0

        # 绘制上涨部分（红色渐变）
        if up_width > 0:
            gradient = QtGui.QLinearGradient(x_pos, 0, x_pos + up_width, 0)
            gradient.setColorAt(0, QtGui.QColor(255, 69, 0, 220))  # 亮红
            gradient.setColorAt(1, QtGui.QColor(231, 76, 60, 200))  # 标准红
            painter.fillRect(x_pos, 0, up_width, self.height(), gradient)
            x_pos += up_width

        # 绘制平盘部分（灰色）
        if flat_width > 0:
            painter.fillRect(
                x_pos, 0, flat_width, self.height(), QtGui.QColor(128, 128, 128, 100)
            )
            x_pos += flat_width

        # 绘制下跌部分（绿色渐变）
        if down_width > 0:
            gradient = QtGui.QLinearGradient(x_pos, 0, x_pos + down_width, 0)
            gradient.setColorAt(0, QtGui.QColor(39, 174, 96, 200))  # 标准绿
            gradient.setColorAt(1, QtGui.QColor(30, 132, 73, 220))  # 深绿
            painter.fillRect(x_pos, 0, down_width, self.height(), gradient)
