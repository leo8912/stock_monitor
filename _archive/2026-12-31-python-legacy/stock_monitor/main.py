"""
股票监控主程序入口

用于监控A股股票实时行情
"""

import sys

from PyQt6 import QtCore, QtWidgets

# 设置高DPI缩放策略 (必须在 QApplication 创建前设置)
QtWidgets.QApplication.setHighDpiScaleFactorRoundingPolicy(
    QtCore.Qt.HighDpiScaleFactorRoundingPolicy.PassThrough
)

# 数据底座开关（Rust 化阶段 1）：默认纯 Python，只有显式设置
# STOCK_QUOTATION_BACKEND=rust / auto 才会启用 pyeasyquotation。
# 必须在导入任何业务模块之前执行：业务模块顶层的 `import easyquotation`
# 一旦绑定旧实现，再替换 sys.modules 也改变不了已有绑定。
from stock_monitor.quotation_backend import activate

activate()

# Windows：设置 AppUserModelID，让任务栏按钮使用应用自身图标
# 而不是默认的 Python 图标（必须在创建 QApplication 之前）
if sys.platform == "win32":
    try:
        import ctypes

        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID(
            "stock.monitor.main"
        )
    except Exception as e:
        from stock_monitor.utils.logger import app_logger

        app_logger.debug(f"设置 AppUserModelID 失败: {e}")

from stock_monitor.core.application import StockMonitorApp


def main():
    """主函数"""
    app = StockMonitorApp()
    sys.exit(app.run())


if __name__ == "__main__":
    main()
