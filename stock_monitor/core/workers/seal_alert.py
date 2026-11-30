"""封单骤减预警 tracker（纯 Python，无 Qt 依赖，便于单测）。

采集口径沿用 :meth:`StockDataProcessor._calculate_seal_info`：
涨停 = now≈high≈bid1 且 bid1 量>0 且 ask1≈0；封单量取原始数值（股），
不使用 ``StockRowData.seal_vol`` 格式化字符串。

核心近似（涨停方向）：封板期间价格锁定，成交全部吃在买一，于是
    净撤离量 = max(0, S_peak - S_now - ΔV)     （ΔV = 窗口内累计成交量增量，股）
    净撤离额 = 净撤离量 × 现价                  （元）
    缩水比 R = 1 - S_now / S_peak
跌停方向完全对称（S 取 ask1 量）。
"""

from __future__ import annotations

import datetime
import math
from collections import deque
from collections.abc import Callable
from dataclasses import dataclass
from typing import Any

# 集合竞价排除时段（含端点判断在 is_in_call_auction 内）
_MORNING_AUCTION_START = datetime.time(9, 15)
_MORNING_AUCTION_END = datetime.time(9, 30)
_AFTERNOON_AUCTION_START = datetime.time(14, 57)
_AFTERNOON_AUCTION_END = datetime.time(15, 0)

# 历史缓冲默认覆盖时长（秒），按 5 秒采样 = 60 点
_BUFFER_HORIZON_SECONDS = 300
# 超过该间隔（取 max(60s, 10×采样间隔)）视为数据断流（午休/网络），清空窗口
_DISCONTINUITY_FACTOR = 10


def is_in_call_auction(ts: datetime.datetime) -> bool:
    """是否处于集合竞价时段：9:15–9:30 / 14:57–15:00。"""
    if ts is None:
        return False
    t = ts.time()
    return (
        _MORNING_AUCTION_START <= t < _MORNING_AUCTION_END
        or _AFTERNOON_AUCTION_START <= t < _AFTERNOON_AUCTION_END
    )


def _safe_float(value: Any, default: float = 0.0) -> float:
    if value is None:
        return default
    try:
        return float(value)
    except (TypeError, ValueError):
        return default


def compute_seal_state(info: dict[str, Any], price: float) -> tuple[str, float]:
    """复刻 ``_calculate_seal_info`` 的结构判定，返回 ``(seal_type, 封单量股数)``。

    - 涨停: now≈high≈bid1 且 bid1 量>0 且 ask1≈0 → ("up", bid1 量)
    - 跌停: now≈low≈ask1 且 ask1 量>0 且 bid1≈0 → ("down", ask1 量)
    - 否则: ("", 0.0)

    兼容两种键：easyquotation 原始 ``bid1_volume/volume`` 与适配后的
    ``bid_vol1/vol``；封单量与累计成交量均为「股」，单位一致。
    """
    if not info or price is None or price <= 0:
        return "", 0.0

    high = _safe_float(info.get("high"))
    low = _safe_float(info.get("low"))
    bid1 = _safe_float(info.get("bid1"))
    ask1 = _safe_float(info.get("ask1"))

    def _first_present(keys: tuple[str, ...]) -> float:
        for key in keys:
            if key in info and info[key] is not None:
                return _safe_float(info[key])
        return 0.0

    bid1_vol = _first_present(("bid1_volume", "bid_vol1", "volume_2"))
    ask1_vol = _first_present(("ask1_volume", "ask_vol1", "volume_3"))

    if (
        math.isclose(price, high, rel_tol=1e-5)
        and math.isclose(price, bid1, rel_tol=1e-5)
        and bid1_vol > 0
        and ask1 <= 1e-6
    ):
        return "up", bid1_vol

    if (
        math.isclose(price, low, rel_tol=1e-5)
        and math.isclose(price, ask1, rel_tol=1e-5)
        and ask1_vol > 0
        and bid1 <= 1e-6
    ):
        return "down", ask1_vol

    return "", 0.0


@dataclass
class SealAlertConfig:
    """封单骤减预警的全部可调参数（对应 ``seal_alert_*`` 配置键）。"""

    enabled: bool = True
    window: int = 180  # 评估窗口（秒）
    decay_ratio: float = 0.40  # 缩水比阈值 R
    min_seal_amount: float = 10_000_000.0  # 最小封单额（元），S_peak×现价
    min_net_outflow: float = 3_000_000.0  # 最小净撤离额（元）
    cooldown: int = 180  # 同股冷却（秒）
    open_board: bool = True  # 开板立即提醒
    min_seal_duration: int = 180  # 本次封板持续至少该秒数才评估（默认=窗口）
    sample_interval: int = 5  # 采样间隔（秒），用于窗口缓冲容量

    @classmethod
    def from_dict(cls, config: dict[str, Any] | None) -> SealAlertConfig:
        """从配置字典读取；缺失键使用默认值。"""
        c = config or {}

        def _get(key: str, default: Any) -> Any:
            return c.get("seal_alert_" + key, default)

        return cls(
            enabled=bool(_get("enabled", True)),
            window=max(1, int(_get("window", 180))),
            decay_ratio=float(_get("decay_ratio", 0.40)),
            min_seal_amount=float(_get("min_seal_amount", 10_000_000.0)),
            min_net_outflow=float(_get("min_net_outflow", 3_000_000.0)),
            cooldown=max(0, int(_get("cooldown", 180))),
            open_board=bool(_get("open_board", True)),
            min_seal_duration=max(0, int(_get("min_seal_duration", 180))),
            sample_interval=max(1, int(_get("sample_interval", 5))),
        )


@dataclass
class SealSnapshot:
    """单个采样点。"""

    ts: datetime.datetime
    seal_type: str
    seal_vol: float  # 封单量（股）
    price: float  # 现价（元）
    cum_vol: float  # 累计成交量（股）
    cum_amt: float = 0.0  # 累计成交额（元）


@dataclass
class SealAlertEvent:
    """一次预警事件（交给主线程弹窗）。"""

    code: str
    name: str
    event_type: str  # "SEAL_DECAY" | "OPEN_BOARD"
    side: str  # "up" | "down" | ""
    ts: datetime.datetime
    seal_peak: float = 0.0  # 窗口峰值（股）
    seal_now: float = 0.0  # 当前封单（股）
    decay_ratio: float = 0.0  # R
    net_outflow_amt: float = 0.0  # 净撤离额（元）
    open_times: int = 0

    @property
    def is_open_board(self) -> bool:
        return self.event_type == "OPEN_BOARD"


@dataclass
class _StockState:
    """单只股票的状态机。"""

    seal_type: str = ""
    seal_since: datetime.datetime | None = None
    peak: float = 0.0
    open_times: int = 0
    last_alert_ts: datetime.datetime | None = None


class SealAlertTracker:
    """封单状态机 + 窗口历史 + 阈值判定。

    线程约束：本类不含任何 Qt 依赖，应在采集线程内调用 :meth:`update`；
    返回的事件列表由调用方经信号投递主线程弹窗。
    """

    def __init__(
        self,
        config: SealAlertConfig | None = None,
        now_fn: Callable[[], datetime.datetime] | None = None,
    ) -> None:
        self.config = config or SealAlertConfig()
        self._now_fn = now_fn or datetime.datetime.now
        self._buffers: dict[str, deque[SealSnapshot]] = {}
        self._states: dict[str, _StockState] = {}

    def configure(self, config: SealAlertConfig) -> None:
        """热更新参数（配置变更后调用）。"""
        self.config = config

    def _maxlen(self) -> int:
        return max(12, math.ceil(_BUFFER_HORIZON_SECONDS / self.config.sample_interval))

    def reset(self, code: str | None = None) -> None:
        """清空状态（换股/测试用）。"""
        if code is None:
            self._buffers.clear()
            self._states.clear()
        else:
            self._buffers.pop(code, None)
            self._states.pop(code, None)

    def update(
        self,
        code: str,
        info: dict[str, Any],
        name: str = "",
        ts: datetime.datetime | None = None,
    ) -> list[SealAlertEvent]:
        """喂入一个采样点，返回本次产生的预警事件（可能为空）。

        Args:
            code: 股票代码。
            info: 原始行情 dict（含 high/low/bid1/ask1/封单量/累计成交量）。
            name: 股票名称（用于弹窗文案）。
            ts: 采样时间；缺省用注入的 now_fn（正式运行时为当前时间）。
        """
        if not self.config.enabled or not info:
            return []

        ts = ts or self._now_fn()
        price = _safe_float(info.get("price", info.get("now")))
        if price <= 0:
            return []

        seal_type, seal_vol = compute_seal_state(info, price)
        cum_vol = _first_cum_vol(info)
        cum_amt = _safe_float(info.get("amount", info.get("turnover")))

        snap = SealSnapshot(ts, seal_type, seal_vol, price, cum_vol, cum_amt)
        buf = self._buffers.setdefault(code, deque(maxlen=self._maxlen()))
        st = self._states.setdefault(code, _StockState())

        # 数据断流（午休/网络恢复）：清空窗口并重置本次封板起点，避免跨休市误判
        if buf:
            gap = (ts - buf[-1].ts).total_seconds()
            if gap > max(60.0, _DISCONTINUITY_FACTOR * self.config.sample_interval):
                buf.clear()
                if st.seal_type:
                    st.seal_since = ts
                    st.peak = seal_vol
        buf.append(snap)

        events: list[SealAlertEvent] = []

        # ---- 1. 封板状态机 ----
        if seal_type == "" and st.seal_type != "":
            # 刚开板：立即报警，不受冷却限制
            st.open_times += 1
            if self.config.open_board:
                events.append(
                    SealAlertEvent(
                        code=code,
                        name=name,
                        event_type="OPEN_BOARD",
                        side=st.seal_type,
                        ts=ts,
                        seal_peak=st.peak,
                        seal_now=0.0,
                        open_times=st.open_times,
                    )
                )
            st.seal_type = ""
            st.seal_since = None
            st.peak = 0.0
            return events

        if seal_type != "" and st.seal_type == "":
            # 刚封板/回封：建立起点与峰值，本点不评估
            st.seal_type = seal_type
            st.seal_since = ts
            st.peak = seal_vol
            return events

        if seal_type == "":
            # 非封板：只维护窗口
            return events

        # 封板方向切换（涨停→跌停极罕见）：视为新封板
        if seal_type != st.seal_type:
            st.seal_type = seal_type
            st.seal_since = ts
            st.peak = seal_vol
            return events

        # ---- 2. 前置条件 ----
        st.peak = max(st.peak, seal_vol)
        if st.seal_since is None:
            return events
        if (ts - st.seal_since).total_seconds() < self.config.min_seal_duration:
            return events
        if st.peak * price < self.config.min_seal_amount:
            return events
        if is_in_call_auction(ts):
            return events

        # ---- 3. 窗口指标 ----
        cutoff = ts - datetime.timedelta(seconds=self.config.window)
        window = [s for s in buf if s.ts >= cutoff and s.seal_type == st.seal_type]
        if len(window) < 2:
            return events

        s_peak = max(s.seal_vol for s in window)
        s_now = seal_vol
        d_v = max(0.0, window[-1].cum_vol - window[0].cum_vol)
        net_out = max(0.0, s_peak - s_now - d_v)
        r = 1.0 - s_now / max(s_peak, 1e-9)
        net_amt = net_out * price

        # ---- 4. 判定 + 冷却 ----
        hit = r >= self.config.decay_ratio and net_amt >= self.config.min_net_outflow
        if not hit:
            return events
        if (
            st.last_alert_ts is not None
            and (ts - st.last_alert_ts).total_seconds() < self.config.cooldown
        ):
            return events

        st.last_alert_ts = ts
        events.append(
            SealAlertEvent(
                code=code,
                name=name,
                event_type="SEAL_DECAY",
                side=st.seal_type,
                ts=ts,
                seal_peak=s_peak,
                seal_now=s_now,
                decay_ratio=r,
                net_outflow_amt=net_amt,
                open_times=st.open_times,
            )
        )
        return events


def _first_cum_vol(info: dict[str, Any]) -> float:
    """取累计成交量（股）：兼容原始 ``volume`` 与适配后 ``vol``。"""
    for key in ("volume", "vol"):
        if key in info and info[key] is not None:
            return _safe_float(info[key])
    return 0.0
