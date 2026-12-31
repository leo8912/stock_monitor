"""
市场数据适配器模块
替代 mootdx，使用 easyquotation + 腾讯/新浪 API 提供统一接口。

提供与 mootdx Quotes 客户端兼容的接口方法:
  - bars(symbol, market, category, start, offset)  → K线 DataFrame
  - index(symbol, market, category, start, offset) → 指数 K线 DataFrame
  - quotes(symbol=[...]) → 实时行情 DataFrame
  - transaction(symbol, market, start, count) → 逐笔成交 DataFrame
  - stocks(market=0/1) → 股票列表 DataFrame

数据源:
  - 日/周/月K线: 腾讯 web.ifzq.gtimg.cn (前复权)
  - 分钟K线(5/15/30/60m): 新浪 money.finance.sina.com.cn
  - 实时行情: easyquotation (新浪)
  - 逐笔成交: 无可靠替代 (返回空 DataFrame，调用方已降级)
"""

from __future__ import annotations

import threading

import pandas as pd
import requests

from stock_monitor.utils.helpers import safe_float
from stock_monitor.utils.logger import app_logger

# ====== 常量 ======
_DEFAULT_HEADERS = {
    "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36"
}
_REQUEST_TIMEOUT = 10  # 秒

# mootdx category → 腾讯 period 映射 (日/周/月)
_CATEGORY_TO_TENCENT_PERIOD = {
    4: "day",
    5: "week",
    6: "month",
    9: "day",
}

# mootdx category → 新浪 scale 映射 (分钟)
_CATEGORY_TO_SINA_SCALE = {
    0: 5,  # 5m
    1: 15,  # 15m
    2: 30,  # 30m
    3: 60,  # 60m
    7: 5,  # 1m → fallback to 5m (新浪不支持1m)
    8: 60,  # 120m → fallback to 60m (新浪不支持120m)
}

# 是否为日/周/月类K线
_DAILY_CATEGORIES = {4, 5, 6, 9}


def _market_prefix(market: int) -> str:
    """market int → 'sh' / 'sz'"""
    return "sh" if market == 1 else "sz"


def _tencent_kline_url(symbol: str, market: int, period: str, count: int = 250) -> str:
    """构造腾讯 K线 API URL (start_date/end_date 留空)"""
    prefix = _market_prefix(market)
    return (
        f"https://web.ifzq.gtimg.cn/appstock/app/fqkline/get"
        f"?param={prefix}{symbol},{period},,,{count},qfq"
    )


class _ThreadLocalSession:
    """每线程独立的 ``requests.Session`` 代理（用于替换第三方共享 Session）。

    依据（A4）：``easyquotation`` 的 ``Sina`` 客户端在
    ``basequotation.BaseQuotation.__init__`` 中创建单个 ``requests.Session``
    （``self._session = requests.session()``）并跨请求复用；该 Session 非线程安全，
    却被本项目的量化线程池并发调用。本代理把 ``get``/``post`` 转发到「当前线程」
    的独立 Session，在不改动 easyquotation 调用方式的前提下消除共享竞态。
    """

    def __init__(self, base_headers: dict) -> None:
        """初始化线程本地 Session 代理并保存基础请求头。"""
        self._local = threading.local()
        self._base_headers = dict(base_headers)

    def _current_session(self) -> requests.Session:
        """获取（惰性创建）当前线程绑定的 Session。"""
        session = getattr(self._local, "session", None)
        if session is None:
            session = requests.Session()
            session.headers.update(self._base_headers)
            self._local.session = session
        return session

    def get(self, *args, **kwargs) -> requests.Response:
        """转发 GET 请求到当前线程的 Session。"""
        return self._current_session().get(*args, **kwargs)

    def post(self, *args, **kwargs) -> requests.Response:
        """转发 POST 请求到当前线程的 Session。"""
        return self._current_session().post(*args, **kwargs)


class MarketDataAdapter:
    """
    市场数据适配器 — 模拟 mootdx Quotes 接口。
    使用 easyquotation (新浪) 获取实时行情，腾讯 K线 API 获取历史 K线。
    """

    def __init__(self) -> None:
        """初始化适配器：创建 easyquotation Sina 客户端并线程本地化其 Session。"""
        import easyquotation

        self._sina = easyquotation.use("sina")
        # A4：easyquotation 的 Sina 客户端内部复用一个 requests.Session
        # （basequotation.BaseQuotation.__init__ → self._session = requests.session()），
        # 非线程安全，却被量化线程池（2~32 线程）并发调用。这里把其 session 换成
        # 「每线程独立」代理，与 G-10 的 _session 处理保持一致。
        from stock_monitor.quotation_backend import backend_name

        sina_session = getattr(self._sina, "_session", None)
        if isinstance(sina_session, requests.Session):
            self._sina._session = _ThreadLocalSession(_DEFAULT_HEADERS)
        elif backend_name() == "rust":
            # Rust 桥用 reqwest 连接池（Send + Sync），本就不需要这个补丁；
            # PyO3 的 Quotation 也没有 _session 属性，不应报「未暴露预期属性」告警。
            app_logger.info("Rust 行情底座连接池线程安全，跳过 Session 线程本地化")
        else:
            app_logger.warning(
                "easyquotation Sina 未暴露预期的 _session 属性，"
                "跳过线程本地化，请复核其线程安全性"
            )
        # G-10：requests.Session 非线程安全，被量化线程池（2~32 线程）并发使用
        # 会导致连接池竞态、响应解析错乱。改为「每线程独立 Session」，
        # 通过 threading.local 惰性创建。
        self._session_local = threading.local()

    @property
    def _session(self) -> requests.Session:
        """返回当前线程绑定的 requests.Session（G-10：每线程一个）。"""
        session = getattr(self._session_local, "session", None)
        if session is None:
            session = requests.Session()
            session.headers.update(_DEFAULT_HEADERS)
            self._session_local.session = session
        return session

    # ------------------------------------------------------------------
    #  K线接口（bars / index）
    # ------------------------------------------------------------------

    def bars(
        self,
        symbol: str,
        market: int = 0,
        category: int = 9,
        start: int = 0,
        offset: int = 250,
        count: int = None,
        **_kwargs,
    ) -> pd.DataFrame:
        """获取个股 K线数据（兼容 mootdx bars 接口签名）"""
        if count is not None:
            offset = count
        total_needed = start + offset

        if category in _DAILY_CATEGORIES:
            # 日/周/月 K线 → 腾讯 API
            period = _CATEGORY_TO_TENCENT_PERIOD.get(category, "day")
            df = self._fetch_tencent_kline(symbol, market, period, total_needed)
        else:
            # 分钟 K线 → 新浪 API
            scale = _CATEGORY_TO_SINA_SCALE.get(category)
            if scale is None:
                app_logger.warning(f"不支持的K线周期 category={category}")
                return pd.DataFrame()
            df = self._fetch_sina_kline(symbol, market, scale, total_needed)

        if df is None or df.empty:
            return pd.DataFrame()

        # mootdx/TDX 语义: start=从最新一根往回偏移的条数, offset=取多少条。
        # df 按时间升序, 需丢弃最新的 start 条后取 offset 条（升序下即
        # 窗口 [len-start-offset, len-start)），start=0 时等价 tail(offset)。
        end = len(df) - max(start, 0)
        if end <= 0:
            return pd.DataFrame()
        return df.iloc[max(end - offset, 0) : end].reset_index(drop=True)

    def index(
        self,
        symbol: str,
        market: int = 0,
        category: int = 9,
        start: int = 0,
        offset: int = 250,
        count: int = None,
        **_kwargs,
    ) -> pd.DataFrame:
        """获取指数 K线数据（与 bars 相同实现，指数走同一 API）"""
        return self.bars(symbol, market, category, start, offset, count=count)

    def _fetch_tencent_kline(
        self, symbol: str, market: int, period: str, count: int = 250
    ) -> pd.DataFrame | None:
        """从腾讯 K线 API 拉取日/周/月K线数据"""
        url = _tencent_kline_url(symbol, market, period, count)
        try:
            resp = self._session.get(url, timeout=_REQUEST_TIMEOUT)
            raw = resp.json()
            data = raw.get("data", {})
            prefix = _market_prefix(market)
            stock_data = data.get(f"{prefix}{symbol}", {})

            if not isinstance(stock_data, dict):
                app_logger.debug(
                    f"腾讯K线数据格式异常: {prefix}{symbol} data={type(stock_data)}"
                )
                return None

            # 腾讯返回格式: qfqday / day / qfqweek / qfqmonth 等
            klines = stock_data.get(f"qfq{period}") or stock_data.get(period, [])
            if not klines:
                app_logger.debug(f"腾讯K线无数据: {prefix}{symbol} period={period}")
                return None

            rows = []
            for kline in klines:
                if len(kline) < 6:
                    continue
                dt_str = str(kline[0])
                # 日线补充收盘时间以统一格式
                if len(dt_str) <= 10:
                    dt_str += " 15:00"

                rows.append(
                    {
                        "datetime": dt_str,
                        "open": safe_float(kline[1]),
                        "close": safe_float(kline[2]),
                        "high": safe_float(kline[3]),
                        "low": safe_float(kline[4]),
                        "vol": safe_float(kline[5]),
                        # 腾讯 vol 单位为「手」(1手=100股)，amount = vol * 100 * close
                        "amount": safe_float(kline[5]) * safe_float(kline[2]) * 100,
                    }
                )

            if not rows:
                return None

            df = pd.DataFrame(rows)
            df["datetime"] = pd.to_datetime(df["datetime"])
            # bars/index 切片假设升序（旧→新），显式排序保证与 API 返回顺序无关
            df.sort_values("datetime", inplace=True)
            df.reset_index(drop=True, inplace=True)
            return df

        except Exception as e:
            app_logger.warning(f"腾讯K线获取失败 [{symbol} period={period}]: {e}")
            return None

    def _fetch_sina_kline(
        self, symbol: str, market: int, scale: int, count: int = 250
    ) -> pd.DataFrame | None:
        """
        从新浪 K线 API 拉取分钟级K线数据。
        scale: 5/15/30/60 (分钟)
        """
        prefix = _market_prefix(market)
        sina_code = f"{prefix}{symbol}"
        url = (
            f"https://money.finance.sina.com.cn/quotes_service/api/json_v2.php"
            f"/CN_MarketData.getKLineData?symbol={sina_code}&scale={scale}&datalen={count}"
        )
        try:
            resp = self._session.get(
                url,
                timeout=_REQUEST_TIMEOUT,
                headers={**_DEFAULT_HEADERS, "Referer": "https://finance.sina.com.cn"},
            )
            klines = resp.json()
            if not klines or not isinstance(klines, list):
                return None

            rows = []
            for item in klines:
                dt_str = item.get("day", "")
                if not dt_str:
                    continue
                # 新浪返回 "2026-09-10 14:30:00" → 去掉秒
                if len(dt_str) > 16:
                    dt_str = dt_str[:16]

                rows.append(
                    {
                        "datetime": dt_str,
                        "open": safe_float(item.get("open")),
                        "close": safe_float(item.get("close")),
                        "high": safe_float(item.get("high")),
                        "low": safe_float(item.get("low")),
                        "vol": safe_float(item.get("volume")),
                        # 新浪 volume 单位为「股」（已实测与日线股数一致），
                        # amount = volume(股) * close = 元，不能再乘 100
                        "amount": safe_float(item.get("volume"))
                        * safe_float(item.get("close")),
                    }
                )

            if not rows:
                return None

            df = pd.DataFrame(rows)
            df["datetime"] = pd.to_datetime(df["datetime"])
            # bars/index 切片假设升序（旧→新），显式排序保证与 API 返回顺序无关
            df.sort_values("datetime", inplace=True)
            df.reset_index(drop=True, inplace=True)
            return df

        except Exception as e:
            app_logger.warning(f"新浪K线获取失败 [{sina_code} scale={scale}]: {e}")
            return None

    # ------------------------------------------------------------------
    #  实时行情接口（quotes）
    # ------------------------------------------------------------------

    # 上证指数等指数代码在 easyquotation/Sina 中会映射到同代码的深圳股票
    # (000001 → 平安银行)，因此指数必须走腾讯行情接口
    _INDEX_SYMBOLS = {
        "000001",  # 上证指数 (sh)
        "999999",  # 上证指数 (内部代码)
        "399001",  # 深证成指
        "399006",  # 创业板指
        "399005",  # 中小板指
        "000300",  # 沪深300
        "000016",  # 上证50
        "000688",  # 科创50
        "000905",  # 中证500
        "000852",  # 中证1000
    }

    def _is_index_symbol(self, raw_code: str) -> bool:
        """判断代码是否为已知指数"""
        return raw_code in self._INDEX_SYMBOLS

    def _fetch_tencent_realtime(self, symbols: list[str]) -> dict:
        """
        通过腾讯行情接口获取指数实时数据。
        symbols: 带市场前缀的代码列表, 如 ['sh000001', 'sz399001']
        返回 { 'sh000001': { 'name': ..., 'now': ..., 'close': ..., ... }, ... }
        """
        if not symbols:
            return {}
        query = ",".join(symbols)
        url = f"https://qt.gtimg.cn/q={query}"
        try:
            resp = self._session.get(url, timeout=_REQUEST_TIMEOUT)
            resp.encoding = "gbk"
            result = {}
            for line in resp.text.strip().split("\n"):
                line = line.strip().rstrip(";")
                if "=" not in line:
                    continue
                key, _, val = line.partition("=")
                # key = "v_sh000001", val = '"1~上证指数~000001~3261.56~..."'
                val = val.strip('"')
                parts = val.split("~")
                if len(parts) < 35:
                    continue
                # 腾讯行情字段: 0=市场 1=名称 2=代码 3=现价 4=昨收 5=今开
                #   6=成交量(手) 7=外盘 8=内盘 9=买一价 ... 30=最高 31=最低
                #   32=现价 33=最高 34=最低
                # （前置守卫已保证 len(parts) >= 35，>33/>34 恒真，直接索引）
                stock_key = key.replace("v_", "")
                result[stock_key] = {
                    "name": parts[1],
                    "code": parts[2],
                    "now": safe_float(parts[3]),
                    "close": safe_float(parts[4]),
                    "open": safe_float(parts[5]),
                    "volume": safe_float(parts[6]),
                    "high": safe_float(parts[33]),
                    "low": safe_float(parts[34]),
                    "turnover": safe_float(parts[37]) if len(parts) > 37 else 0.0,
                }
            return result
        except Exception as e:
            app_logger.warning(f"腾讯实时行情获取失败: {e}")
            return {}

    def quotes(self, symbol: list[str] = None, **_kwargs) -> pd.DataFrame:
        """
        获取实时行情（兼容 mootdx quotes 接口）。
        symbol: 如 ['000001', 'sh600519'] 或 ['600519', '000001']
        返回 DataFrame，列名兼容 mootdx: price, last_close, open, high, low, vol, ...
        """
        if not symbol:
            return pd.DataFrame()

        try:
            # 将代码分为指数和个股两组
            clean_codes = []  # easyquotation 用的纯数字代码
            code_map = {}  # clean_code → original code
            index_symbols = []  # 需要走腾讯的指数代码 (带前缀)
            index_code_map = {}  # tencent_code → original code

            for s in symbol:
                # 提取纯数字代码
                clean = s[2:] if s.startswith(("sh", "sz")) else s

                # 判断是否为指数。sz 前缀的 000xxx 是深市个股（如 sz000001
                # 平安银行），仅 399xxx 才可能是深市指数，不能仅凭裸代码判定
                is_index = self._is_index_symbol(clean)
                if is_index and s.startswith("sz") and not clean.startswith("399"):
                    is_index = False

                if is_index:
                    # 构造带市场前缀的代码给腾讯
                    if s.startswith(("sh", "sz")):
                        tencent_code = s
                    else:
                        # 000001/999999 默认上海, 399xxx 默认深圳
                        mk = 1 if clean.startswith(("000", "999")) else 0
                        tencent_code = f"{'sh' if mk == 1 else 'sz'}{clean}"
                    index_symbols.append(tencent_code)
                    index_code_map[tencent_code] = s
                else:
                    clean_codes.append(clean)
                    code_map[clean] = s

            raw = {}

            # 1. 指数走腾讯实时行情
            if index_symbols:
                raw.update(self._fetch_tencent_realtime(index_symbols))

            # 2. 个股走 easyquotation (Sina)
            if clean_codes:
                sina_raw = self._sina.stocks(clean_codes)
                if sina_raw:
                    raw.update(sina_raw)

            if not raw:
                return pd.DataFrame()

            rows = []
            # 处理个股数据
            for clean_code in clean_codes:
                info = raw.get(clean_code)
                if not info or not isinstance(info, dict):
                    continue
                row = self._build_quote_row(
                    code_map.get(clean_code, clean_code), info, is_index=False
                )
                if row:
                    rows.append(row)

            # 处理指数数据
            for tencent_code in index_symbols:
                info = raw.get(tencent_code)
                if not info or not isinstance(info, dict):
                    continue
                row = self._build_quote_row(
                    index_code_map.get(tencent_code, tencent_code), info, is_index=True
                )
                if row:
                    rows.append(row)

            return pd.DataFrame(rows) if rows else pd.DataFrame()

        except Exception as e:
            app_logger.warning(f"easyquotation 行情获取失败: {e}")
            return pd.DataFrame()

    @staticmethod
    def _build_quote_row(code: str, info: dict, is_index: bool = False) -> dict | None:
        """统一构造行情行数据，兼容 mootdx 列名"""
        now = safe_float(info.get("now"))
        if now <= 0:
            return None

        name = info.get("name", "")
        # 腾讯返回格式与 Sina 不同，需要统一
        close = safe_float(info.get("close"))
        open_ = safe_float(info.get("open"))
        high = safe_float(info.get("high"))
        low = safe_float(info.get("low"))
        volume = safe_float(info.get("volume"))
        turnover = safe_float(info.get("turnover", 0))

        return {
            "code": code,
            "name": name,
            "price": now,
            "last_close": close,
            "open": open_,
            "high": high,
            "low": low,
            "vol": volume,
            "cur_vol": turnover / max(now, 0.01) if turnover else 0.0,
            "amount": turnover,
            "bid1": safe_float(info.get("bid1")),
            "bid_vol1": safe_float(info.get("bid1_volume")),
            "ask1": safe_float(info.get("ask1")),
            "ask_vol1": safe_float(info.get("ask1_volume")),
        }

    # ------------------------------------------------------------------
    #  逐笔成交接口（transaction）
    # ------------------------------------------------------------------

    def transaction(
        self,
        symbol: str,
        market: int = 0,
        start: int = 0,
        count: int = 2000,
        **_kwargs,
    ) -> pd.DataFrame:
        """
        获取逐笔成交数据（兼容 mootdx transaction 接口）。
        返回 DataFrame，列: time, price, vol, buyorsell

        注意：当前无可靠的第三方逐笔数据源完全替代 mootdx 的 TDX 逐笔接口。
        返回空 DataFrame 表示无数据。调用方已有降级逻辑。
        """
        # 尝试 akshare 逐笔接口（东方财富分钟成交）
        try:
            return self._fetch_akshare_transaction(symbol, market, start, count)
        except Exception as e:
            app_logger.debug(f"逐笔成交获取失败 [{symbol}]: {e}", exc_info=True)

        return pd.DataFrame()

    def _fetch_akshare_transaction(
        self, symbol: str, market: int, start: int, count: int
    ) -> pd.DataFrame:
        """通过 akshare 获取逐笔数据"""
        try:
            import akshare as ak

            # akshare 内部按首位数字推断市场，传 sh/sz 前缀代码会拼出错误 secid
            df = ak.stock_intraday_em(symbol=symbol)
            if df is None or df.empty:
                return pd.DataFrame()

            # akshare 各版本列序不同：旧版 [成交时间,成交价,涨跌幅,成交量,成交额,
            # 动态市盈率,买卖类型]，新版 [时间,成交价,手数,买卖盘性质]——按列名选取
            time_col = "时间" if "时间" in df.columns else "成交时间"
            vol_col = "手数" if "手数" in df.columns else "成交量"
            side_col = "买卖盘性质" if "买卖盘性质" in df.columns else "买卖类型"

            result = pd.DataFrame()
            result["time"] = df[time_col].astype(str)  # 成交时间
            result["price"] = pd.to_numeric(df["成交价"], errors="coerce")
            result["vol"] = pd.to_numeric(df[vol_col], errors="coerce")
            # 买卖类型: 买盘/卖盘/中性(盘)
            if side_col in df.columns:
                buy_sell = df[side_col].astype(str)
                result["buyorsell"] = buy_sell.map(
                    {"买盘": 0, "卖盘": 1, "中性": 2, "中性盘": 2}
                ).fillna(2)
            else:
                result["buyorsell"] = 2

            # 处理 start/offset
            if start > 0:
                result = result.iloc[start:]
            if count and len(result) > count:
                result = result.tail(count)

            return result.reset_index(drop=True)

        except Exception as e:
            app_logger.debug(f"akshare 逐笔获取失败 [{symbol}]: {e}")
            raise

    # ------------------------------------------------------------------
    #  股票列表接口（stocks）
    # ------------------------------------------------------------------

    def stocks(self, market: int = 0) -> pd.DataFrame:
        """
        获取指定市场的全部股票列表（兼容 mootdx stocks 接口）。
        返回 DataFrame，列: code, name
        """
        try:
            prefix = _market_prefix(market)
            # easyquotation stock_list 返回一个包含逗号分隔代码字符串的列表
            raw_list = self._sina.stock_list
            if not raw_list:
                return pd.DataFrame(columns=["code", "name"])

            # stock_list 可能是一个 list，其中第一个元素是逗号分隔的代码字符串
            all_codes_str = raw_list[0] if isinstance(raw_list, list) else str(raw_list)
            all_codes = [c.strip() for c in all_codes_str.split(",") if c.strip()]

            # 筛选对应市场
            market_codes = [c for c in all_codes if c.startswith(prefix)]

            # 获取名称 — 批量查询
            pure_codes = [c[2:] for c in market_codes]
            names = {}
            if pure_codes:
                # 分批查询，每批最多50只
                batch_size = 50
                for i in range(0, len(pure_codes), batch_size):
                    batch = pure_codes[i : i + batch_size]
                    try:
                        raw_data = self._sina.stocks(batch)
                        if raw_data:
                            for code, info in raw_data.items():
                                if isinstance(info, dict):
                                    names[code] = info.get("name", code)
                                else:
                                    names[code] = code
                    except Exception:
                        for code in batch:
                            names[code] = code

            rows = []
            for full_code in market_codes:
                pure = full_code[2:]
                rows.append({"code": pure, "name": names.get(pure, pure)})

            return (
                pd.DataFrame(rows) if rows else pd.DataFrame(columns=["code", "name"])
            )

        except Exception as e:
            app_logger.warning(f"获取股票列表失败 (market={market}): {e}")
            return pd.DataFrame(columns=["code", "name"])
