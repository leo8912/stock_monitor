import unittest
from unittest.mock import MagicMock, patch

from stock_monitor.core.data.stock_data_fetcher import StockDataFetcher


class TestStockDataFetcher(unittest.TestCase):
    def setUp(self):
        patcher = patch("easyquotation.use")
        self.mock_init_use = patcher.start()
        self.addCleanup(patcher.stop)

        self.fetcher = StockDataFetcher()
        # Ensure we start with a clean mock for each test if needed,
        # though individual tests set it again.
        # But importantly, __init__ didn't fail.

    def test_fetch_single_a_stock(self):
        """Test fetching a single A-share stock"""
        mock_quotation = MagicMock()

        # Mock successful response
        mock_quotation.stocks.return_value = {
            "sh600000": {"name": "浦发银行", "now": 10.0}
        }

        # Mock get_quotation_engine to return our mock for A-shares
        with patch.object(
            self.fetcher, "get_quotation_engine", return_value=mock_quotation
        ):
            result = self.fetcher.fetch_single("sh600000")

            self.assertIsNotNone(result)
            self.assertIn("sh600000", result)
            self.assertEqual(result["sh600000"]["name"], "浦发银行")
            self.assertEqual(result["sh600000"]["now"], 10.0)

            # Test retry logic on failure
            mock_quotation.stocks.side_effect = [
                Exception("Network error"),
                {"sh600000": {"name": "Retry", "now": 10.1}},
            ]
            result_retry = self.fetcher.fetch_single("sh600000")
            self.assertIsNotNone(result_retry)
            self.assertEqual(result_retry["sh600000"]["name"], "Retry")

    def test_fetch_multiple_stocks(self):
        """Test fetching multiple stocks (A-share) with adapter + Sina fallback"""
        mock_adapter = MagicMock()
        mock_adapter.quotes.return_value = None  # adapter 返回空

        mock_sina = MagicMock()
        mock_sina.stocks.return_value = {
            "600000": {"name": "浦发银行", "now": 10.0, "close": 9.9}
        }

        self.fetcher._market_adapter = mock_adapter
        self.fetcher._sina_client = mock_sina

        codes = ["sh600000"]
        result = self.fetcher.fetch_multiple(codes)
        self.assertIn("sh600000", result)
        self.assertEqual(result["sh600000"]["name"], "浦发银行")

    def test_fetch_hk_stock_logic(self):
        """Test HK stock fetching logic"""
        # Configure the patcher from setUp to return our mock for HK
        mock_hk_engine = MagicMock()
        self.mock_init_use.return_value = mock_hk_engine

        mock_hk_engine.stocks.return_value = {
            "00700": {"name": "Tencent", "now": 300.0}
        }

        # "fetch_single" with 'hk...' calls get_quotation_engine -> easyquotation.use('hkquote')
        # which calls self.mock_init_use('hkquote')

        result = self.fetcher.fetch_single("hk00700")

        # Verify result
        self.assertIsNotNone(result)
        # Verify 'hkquote' was initialized (called on the mock)
        self.mock_init_use.assert_any_call("hkquote")

    def test_get_quotation_engine_a_share_returns_sina(self):
        """非港股路径返回 sina 客户端（修复前恒 None）。"""
        mock_sina = MagicMock()
        self.fetcher._sina_client = mock_sina
        self.assertIs(self.fetcher.get_quotation_engine("sh600000"), mock_sina)
        self.assertIs(self.fetcher.get_quotation_engine("sz000001"), mock_sina)


if __name__ == "__main__":
    unittest.main()
