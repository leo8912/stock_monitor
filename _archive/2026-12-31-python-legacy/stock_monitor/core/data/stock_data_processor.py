"""
数据处理核心模块
负责统一处理股票数据的清洗、转换和计算
"""

import math
from typing import Any

from stock_monitor.models.stock_data import StockRowData
from stock_monitor.utils.logger import app_logger

# 涨跌颜色常量 —— 值与 ui.constants.COLORS 保持同步
# 不直接 import ui.constants，避免 core → ui 循环依赖
_STOCK_COLORS = {
    "UP_LIMIT": "#FF0000",  # 涨停
    "UP_BRIGHT": "#FF4500",  # 大涨
    "UP": "#e74c3f",  # 上涨
    "NEUTRAL": "#e6eaf3",  # 平盘
    "DOWN": "#27ae60",  # 下跌
    "DOWN_DEEP": "#1e8449",  # 大跌
    "DOWN_LIMIT": "#145a32",  # 跌停
}


class StockDataProcessor:
    """股票数据处理器"""

    @staticmethod
    def process_raw_data(code: str, raw_data: dict[str, Any]) -> tuple:
        """
        处理原始股票数据，返回UI展示所需的元组格式

        Args:
            code: 股票代码
            raw_data: 原始数据字典

        Returns:
            StockRowData: 填充完毕的单行股票数据对象
        """
        from stock_monitor.core.data.stock_data_validator import StockDataValidator

        # 1. 处理特殊股票名称（如上证指数）—— 统一使用 Validator 中的映射逻辑
        pure_code = code[2:] if code.startswith(("sh", "sz")) else code
        info = StockDataValidator.handle_special_cases(raw_data, pure_code, code)

        # 2. 提取名称
        name = StockDataProcessor._extract_name(code, info)

        # 3. 提取价格数据
        price_info = StockDataProcessor._extract_price_info(code, info)

        if not price_info:
            return StockRowData(
                code=code,
                name=name,
                price="--",
                change_str="--",
                color_hex="#e6eaf3",
                seal_vol="",
                seal_type="",
            )

        price, change_str, color, now_price, close_price = price_info

        # 4. 计算封单信息
        seal_vol, seal_type = StockDataProcessor._calculate_seal_info(info, now_price)

        # 5. 处理大单信息 (large_order_vol 格式: (buy_vol, sell_vol, recent_net))
        large_order_vol = raw_data.get("large_order_vol", (0.0, 0.0, 0.0))
        large_order_info = ""
        recent_net_out = 0.0  # 传递给 UI 的实时净流入量（手），用于动态着色

        if isinstance(large_order_vol, (tuple, list)) and len(large_order_vol) >= 2:
            try:
                buy_vol = float(large_order_vol[0])
                sell_vol = float(large_order_vol[1])
                recent_net = (
                    float(large_order_vol[2]) if len(large_order_vol) > 2 else 0.0
                )
            except (TypeError, ValueError):
                # 大单缓存可能被上游写入非数值内容，单只异常不能中断整批行情处理
                buy_vol = 0.0
                sell_vol = 0.0
                recent_net = 0.0
        else:
            buy_vol = 0.0
            if large_order_vol:
                try:
                    buy_vol = float(large_order_vol)
                except (TypeError, ValueError):
                    # 非数值内容（字符串/字典等）不能中断整批行情处理
                    buy_vol = 0.0
            sell_vol = 0.0
            recent_net = 0.0

        if buy_vol > 0 or sell_vol > 0:
            net = buy_vol - sell_vol
            abs_net = abs(net)

            # 使用标准的万/亿单位换算
            if abs_net >= 100000000:
                val_str = f"{abs_net / 100000000.0:.2f}亿"
            elif abs_net >= 10000:
                val_str = f"{abs_net / 10000.0:.1f}万"
            else:
                val_str = f"{int(abs_net)}"

            sign = "+" if net >= 0 else "-"
            recent_net_out = recent_net

            # 最终展示字符串：例如 "+3.82亿" 或 "-2745万"
            large_order_info = f"{sign}{val_str}"

        # 6. 处理集合竞价 [NEW]
        auc_data = raw_data.get("auction_data")
        if not isinstance(auc_data, dict):
            auc_data = {}
        auction_price = auc_data.get("price", 0.0)
        auction_vol = auc_data.get("volume", 0.0)
        auction_intensity = auc_data.get("intensity", 0.0)

        # 返回数据类实例
        return StockRowData(
            code=code,
            name=name,
            price=price,
            change_str=change_str,
            color_hex=color,
            seal_vol=seal_vol,
            seal_type=seal_type,
            large_order_info=large_order_info,
            recent_net_out=recent_net_out,
            auction_price=auction_price,
            auction_vol=auction_vol,
            auction_intensity=auction_intensity,
        )

    @staticmethod
    def _extract_name(code: str, info: dict[str, Any]) -> str:
        """提取并格式化股票名称"""
        name = info.get("name", code)
        # 港股处理：去除英文部分
        if code.startswith("hk") and "-" in name:
            name = name.split("-")[0].strip()
        return name

    @staticmethod
    def _extract_price_info(code: str, info: dict[str, Any]) -> tuple | None:
        """
        提取价格信息
        Returns:
            (price_str, change_str, color_str, float_now, float_close)
        """
        try:
            now = info.get("now") or info.get("price")
            close = (
                info.get("close")
                or info.get("last_close")
                or info.get("lastPrice")
                or now
            )

            # 价格有效性检查与回退逻辑
            is_now_valid = False
            if now is not None:
                try:
                    if float(now) > 0:
                        is_now_valid = True
                except (ValueError, TypeError):
                    pass

            if not is_now_valid and close is not None:
                try:
                    if float(close) > 0:
                        # Debug log removed to avoid spam, or kept at debug level
                        now = close
                except (ValueError, TypeError):
                    pass

            # 最终验证
            if now is None or close is None:
                return None

            try:
                f_now = float(now)
            except (TypeError, ValueError):
                return None
            try:
                f_close = float(close)
            except (TypeError, ValueError):
                # close 回退链未经 is_valid 校验，字段级失败时退回现价保平盘展示，
                # 不让整行降级为 "--"
                f_close = f_now

            # 计算涨跌幅
            percent = ((f_now - f_close) / f_close * 100) if f_close != 0 else 0

            # 颜色逻辑 - 使用统一的颜色常量
            if percent >= 10:
                color = _STOCK_COLORS["UP_LIMIT"]  # 涨停-最亮红
            elif percent >= 5:
                color = _STOCK_COLORS["UP_BRIGHT"]  # 大涨-亮红
            elif math.isclose(percent, 0, abs_tol=1e-9):
                color = _STOCK_COLORS["NEUTRAL"]  # 平盘-灰白
            elif percent > 0:
                color = _STOCK_COLORS["UP"]  # 上涨-标准红
            elif percent > -5:
                color = _STOCK_COLORS["DOWN"]  # 下跌-标准绿
            elif percent > -10:
                color = _STOCK_COLORS["DOWN_DEEP"]  # 大跌-深绿
            else:
                color = _STOCK_COLORS["DOWN_LIMIT"]  # 跌停-最深绿

            return (f"{f_now:.2f}", f"{percent:+.2f}%", color, f_now, f_close)

        except Exception as e:
            app_logger.warning(f"处理股票 {code} 价格信息失败: {e}")
            return None

    @staticmethod
    def _calculate_seal_info(info: dict[str, Any], now_price: float) -> tuple[str, str]:
        """计算封单信息"""
        try:
            high = float(info.get("high", 0))
            low = float(info.get("low", 0))
            bid1 = float(info.get("bid1", 0))
            ask1 = float(info.get("ask1", 0))
            # 取首个「存在」的字段：不能用 or 链，否则主字段有效 0 值
            # （无挂单）会被跳过而误用回退字段的历史数据
            bid1_vol = 0.0
            for key in ("bid1_volume", "bid_vol1", "volume_2"):
                if key in info and info[key] is not None:
                    try:
                        bid1_vol = float(info[key])
                    except (TypeError, ValueError):
                        bid1_vol = 0.0
                    break
            ask1_vol = 0.0
            for key in ("ask1_volume", "ask_vol1", "volume_3"):
                if key in info and info[key] is not None:
                    try:
                        ask1_vol = float(info[key])
                    except (TypeError, ValueError):
                        ask1_vol = 0.0
                    break

            # 涨停判断
            # 简单判断：价格等于最高价，且等于买一价，且买一量>0，卖一为0
            if (
                math.isclose(now_price, high, rel_tol=1e-5)
                and math.isclose(now_price, bid1, rel_tol=1e-5)
                and bid1_vol > 0
                and ask1 <= 1e-6
            ):  # ask1 <= 1e-6 used to safely evaluate 0.0 or 0 for floats
                # 注意：原始逻辑中校验的是 str(ask1) == "0.0"
                # 这里使用更稳健的比较

                vol = int(bid1_vol)
                display_vol = f"{int(vol / 100000)}k" if vol >= 100000 else str(vol)
                return (display_vol, "up")

            # 跌停判断
            if (
                math.isclose(now_price, low, rel_tol=1e-5)
                and math.isclose(now_price, ask1, rel_tol=1e-5)
                and ask1_vol > 0
                and bid1 <= 1e-6
            ):
                vol = int(ask1_vol)
                display_vol = f"{int(vol / 100000)}k" if vol >= 100000 else str(vol)
                return (display_vol, "down")

        except Exception as e:
            app_logger.debug(f"计算股票封单信息失败: {e}")
        return ("", "")
