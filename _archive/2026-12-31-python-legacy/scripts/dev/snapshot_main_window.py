# -*- coding: utf-8 -*-
"""把当前 stock_monitor 主窗口渲染成 PNG，作为 Rust/egui 复刻的视觉基准。

只用于对照 UI，不参与业务。
用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\dev\\snapshot_main_window.py out.png [等待毫秒]
"""

import os
import sys

os.environ.setdefault("QT_ENABLE_HIGHDPI_SCALING", "0")
sys.path.insert(0, r"D:\code\stock")

from PyQt6 import QtCore, QtWidgets  # noqa: E402


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "main_window.png"
    wait_ms = int(sys.argv[2]) if len(sys.argv) > 2 else 6000

    app = QtWidgets.QApplication(sys.argv[:1])

    from stock_monitor.ui.main_window import MainWindow

    win = MainWindow()
    win.show()

    def shoot():
        # 抓取窗口内容（含子控件）
        pix = win.grab()
        pix.save(out)
        print(f"saved {out} size={pix.width()}x{pix.height()}")
        app.quit()

    QtCore.QTimer.singleShot(wait_ms, shoot)
    app.exec()


if __name__ == "__main__":
    main()
