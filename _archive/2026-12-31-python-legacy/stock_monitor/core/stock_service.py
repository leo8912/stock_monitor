"""
股票数据服务模块
提供统一的股票数据获取接口
"""

import threading
from typing import Any

from stock_monitor.models.stock_data import StockRowData
from stock_monitor.utils.logger import app_logger

from .data.stock_data_fetcher import StockDataFetcher
from .data.stock_data_processor import StockDataProcessor
from .data.stock_data_validator import StockDataValidator


class StockDataService:
    """股票数据服务类 - 协调各个数据模块"""

    def __init__(
        self,
        fetcher: StockDataFetcher | None = None,
        validator: StockDataValidator | None = None,
        processor: StockDataProcessor | None = None,
    ):
        """
        初始化股票数据服务

        Args:
            fetcher: 数据获取器(可选,用于依赖注入)
            validator: 数据验证器(可选,用于依赖注入)
            processor: 数据处理器(可选,用于依赖注入)
        """
        # 支持依赖注入,同时保持向后兼容
        self.fetcher = fetcher or StockDataFetcher()
        self.validator = validator or StockDataValidator()
        self.processor = processor or StockDataProcessor()
        self._sina_engine = None
        self._engine_lock = threading.Lock()  # 保护 sina 引擎懒初始化
        app_logger.info("股票数据服务初始化完成")

    def get_stock_data(self, code: str) -> dict[str, Any] | None:
        """
        获取单只股票数据,带重试机制

        Args:
            code (str): 股票代码

        Returns:
            Optional[Dict[str, Any]]: 股票数据,获取失败则返回None
        """
        return self.fetcher.fetch_single(code)

    def get_multiple_stocks_data(
        self, codes: list[str]
    ) -> dict[str, dict[str, Any] | None]:
        """
        批量获取多只股票数据,按市场类型分组处理

        Args:
            codes (List[str]): 股票代码列表

        Returns:
            Dict[str, Optional[Dict[str, Any]]]: 股票数据字典,键为股票代码,值为股票数据或None
        """
        return self.fetcher.fetch_multiple(codes)

    def is_stock_data_valid(self, stock_data: dict[str, Any]) -> bool:
        """
        检查股票数据是否完整有效

        Args:
            stock_data: 股票数据字典

        Returns:
            bool: 数据是否有效
        """
        return self.validator.is_valid(stock_data)

    def process_stock_data(
        self, data: dict[str, Any] | None, stocks_list: list[str]
    ) -> list[StockRowData]:
        """
        处理股票数据,返回格式化的股票列表

        Args:
            data: 股票数据字典,None 视为无数据
            stocks_list: 股票代码列表

        Returns:
            List[StockRowData]: 格式化后的股票数据列表
        """
        from stock_monitor.data.market.quotation import get_name_by_code

        if data is None:
            app_logger.error("process_stock_data 接收到 None 数据，按无数据处理")
            data = {}

        stocks: list[StockRowData] = []

        for code in stocks_list:
            try:
                info = self.validator.get_stock_info(data, code)

                if info:
                    # 使用 StockDataProcessor 处理单只股票数据
                    result = self.processor.process_raw_data(code, info)
                    stocks.append(result)
                    app_logger.debug(f"股票 {code} 数据处理完成")
                else:
                    # 如果没有获取到数据,显示默认值（与正常分支保持同构，避免 tuple 混排）
                    name = code
                    # 尝试从本地数据获取股票名称
                    local_name = get_name_by_code(code)
                    if local_name:
                        name = local_name
                        # 对于港股,只保留中文部分
                        if code.startswith("hk") and "-" in name:
                            name = name.split("-")[0].strip()
                    stocks.append(
                        StockRowData(
                            code=code,
                            name=name,
                            price="--",
                            change_str="--",
                            color_hex="#e6eaf3",
                            seal_vol="",
                            seal_type="",
                        )
                    )
                    app_logger.warning(f"未获取到股票 {code} 的数据")
            except Exception as e:
                # 单只股票处理异常不影响整批，生成占位数据继续
                app_logger.warning(f"处理股票 {code} 数据时异常，使用占位数据: {e}")
                stocks.append(
                    StockRowData(
                        code=code,
                        name=code,
                        price="--",
                        change_str="--",
                        color_hex="#e6eaf3",
                        seal_vol="",
                        seal_type="",
                    )
                )

        app_logger.debug(f"共处理 {len(stocks)} 只股票数据")
        app_logger.info(f"股票数据处理完成: 总计 {len(stocks)} 只股票")
        return stocks

    def _init_sina_if_needed(self):
        import easyquotation

        if self._sina_engine is None:
            with self._engine_lock:
                if self._sina_engine is None:
                    self._sina_engine = easyquotation.use("sina")
        return self._sina_engine

    def _fetch_market_snapshot(self):
        engine = self._init_sina_if_needed()
        return engine.market_snapshot(prefix=True)

    def get_all_market_data(self) -> dict[str, Any] | None:
        """
        获取全市场股票数据

        Returns:
            Optional[Dict[str, Any]]: 全市场股票数据字典,失败返回None
        """
        try:
            quotation_engine = self._init_sina_if_needed()
        except Exception as e:
            app_logger.error(f"初始化行情引擎时失败: {e}")
            return None

        if quotation_engine:
            try:
                return self._fetch_market_snapshot()
            except Exception as e:
                app_logger.error(f"获取全市场数据失败: {e}")
                return None
        return None


# 创建全局实例
stock_data_service = StockDataService()
