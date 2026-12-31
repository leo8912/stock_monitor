#!/usr/bin/env python3

"""
右键菜单模块
负责创建和管理应用程序的右键菜单
"""

from PyQt6 import QtGui, QtWidgets


class AppContextMenu(QtWidgets.QMenu):
    """
    应用程序右键菜单类
    独立管理右键菜单的样式和行为，确保菜单样式不会被其他界面影响
    """

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setup_style()

    def setup_style(self):
        """设置菜单标识（供 QSS 选择器 QMenu#AppContextMenu 命中）。"""
        self.setObjectName("AppContextMenu")


# 示例用法和测试代码
if __name__ == "__main__":
    import sys

    app = QtWidgets.QApplication(sys.argv)

    # 创建测试窗口
    window = QtWidgets.QWidget()
    window.resize(300, 200)
    window.show()

    # 创建右键菜单
    menu = AppContextMenu(window)
    action_settings = menu.addAction("设置")
    menu.addSeparator()
    action_quit = menu.addAction("退出")

    # 连接信号
    action_settings.triggered.connect(lambda: print("设置"))
    action_quit.triggered.connect(app.quit)

    # 显示菜单
    menu.popup(QtGui.QCursor.pos())

    sys.exit(app.exec())
