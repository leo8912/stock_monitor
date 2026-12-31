"""任务栏行情条「封单」列单元测试。

不创建真实 ``TaskbarQuoteBar`` 实例（其 ``__init__``/``start`` 会触碰 Win32
``SetParent``/悬浮窗口），沿用 ``tests/test_division_guards.py`` 的 Dummy
手法：用 ``__new__`` 跳过构造器，仅设置被测方法依赖的属性。
"""

import unittest

from PyQt6 import QtWidgets

from stock_monitor.models.stock_data import StockRowData
from stock_monitor.ui.constants import COLORS
from stock_monitor.ui.widgets.taskbar_quote_bar import TaskbarQuoteBar


def _make_stock(seal_vol: str = "1234", seal_type: str = "up") -> StockRowData:
    return StockRowData(
        code="000001",
        name="平安银行",
        price="10.00",
        change_str="+1.2%",
        color_hex="#e74c3f",
        seal_vol=seal_vol,
        seal_type=seal_type,
    )


def _make_bar(show_seal: bool) -> TaskbarQuoteBar:
    """构造仅含列配置状态的最小对象（不触碰 Win32/定时器）。"""
    bar = TaskbarQuoteBar.__new__(TaskbarQuoteBar)
    bar._show_price = True
    bar._show_change = True
    bar._show_dark_flow = False
    bar._show_seal = show_seal
    return bar


class TestSealColumn(unittest.TestCase):
    """封单列文本与颜色。"""

    @classmethod
    def setUpClass(cls) -> None:
        # _column_widths 需要 QFontMetrics，离屏环境即可
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def test_seal_column_appended_when_enabled(self):
        bar = _make_bar(show_seal=True)
        stock = _make_stock(seal_vol="12k", seal_type="down")
        cols = bar._stock_columns(stock)
        self.assertEqual(len(cols), 4)
        self.assertEqual(cols[-1], "12k")

    def test_seal_column_empty_when_not_limit(self):
        bar = _make_bar(show_seal=True)
        stock = _make_stock(seal_vol="", seal_type="")
        cols = bar._stock_columns(stock)
        self.assertEqual(cols[-1], "")

    def test_seal_column_absent_when_disabled(self):
        bar = _make_bar(show_seal=False)
        stock = _make_stock()
        cols = bar._stock_columns(stock)
        self.assertEqual(len(cols), 3)
        self.assertEqual(cols, ["平安银行", "10.00", "+1.2%"])

    def test_seal_color_up_is_red(self):
        color = TaskbarQuoteBar._seal_color(_make_stock(seal_type="up"))
        self.assertEqual(color.name().lower(), "#e74c3f")

    def test_seal_color_down_is_green(self):
        color = TaskbarQuoteBar._seal_color(_make_stock(seal_type="down"))
        self.assertEqual(color.name().lower(), "#27ae60")

    def test_seal_color_empty_is_neutral(self):
        color = TaskbarQuoteBar._seal_color(_make_stock(seal_type=""))
        self.assertEqual(color.name().lower(), COLORS.STOCK_NEUTRAL.lower())

    def test_column_widths_include_seal_min_width(self):
        bar = _make_bar(show_seal=True)
        bar._all_stocks = [_make_stock(seal_vol="")]
        widths = bar._column_widths()
        self.assertEqual(len(widths), 4)
        self.assertGreaterEqual(widths[-1], 56)

    def test_column_widths_unchanged_when_disabled(self):
        bar = _make_bar(show_seal=False)
        bar._all_stocks = [_make_stock()]
        widths = bar._column_widths()
        self.assertEqual(len(widths), 3)  # 关闭封单：列数与原来一致


if __name__ == "__main__":
    unittest.main()
