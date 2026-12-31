# -*- coding: utf-8 -*-
"""量取 stock_monitor 主窗口的精确视觉参数（复刻 Rust/egui 用）。

输出：窗口/表格/状态条尺寸、行高、各列宽、字体、DPI 缩放、行颜色示例。
"""

import os
import sys

os.environ.setdefault("QT_ENABLE_HIGHDPI_SCALING", "1")
sys.path.insert(0, r"D:\code\stock")

from PyQt6 import QtCore, QtWidgets  # noqa: E402


def main():
    app = QtWidgets.QApplication(sys.argv[:1])
    from stock_monitor.ui.main_window import MainWindow

    win = MainWindow()
    win.show()

    def dump():
        table = win.table
        vh = table.verticalHeader()
        hh = table.horizontalHeader()
        screen = win.screen()
        print("== window ==")
        print("geometry        :", win.geometry().getRect())
        print("size            :", win.width(), "x", win.height())
        print("devicePixelRatio:", win.devicePixelRatioF())
        print("logicalDotsPerInch:", screen.logicalDotsPerInch() if screen else "?")
        print("status bar h    :", win.market_status_bar.height(),
              "visible:", win.market_status_bar.isVisible())
        print("== table ==")
        print("rows            :", table.rowCount())
        print("cols            :", table.columnCount())
        print("row height      :", vh.sectionSize(0))
        print("col widths      :", [table.columnWidth(c) for c in range(table.columnCount())])
        print("table geometry  :", table.geometry().getRect())
        fm = table.font()
        print("table font      :", fm.family(), fm.pixelSize(), "bold=", fm.bold())
        model = table.model()
        for r in range(min(3, table.rowCount())):
            cells = []
            for c in range(table.columnCount()):
                idx = model.index(r, c)
                text = model.data(idx, QtCore.Qt.ItemDataRole.DisplayRole)
                color = model.data(idx, QtCore.Qt.ItemDataRole.ForegroundRole)
                bg = model.data(idx, QtCore.Qt.ItemDataRole.BackgroundRole)
                cells.append(f"{text!r}/{color.name() if color else '-'}/"
                             f"{bg.name() if bg else '-'}")
            print(f"row{r}         :", " | ".join(cells))
        app.quit()

    QtCore.QTimer.singleShot(6000, dump)
    app.exec()


if __name__ == "__main__":
    main()
