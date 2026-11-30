"""封单骤减预警单元测试（纯 Python，无 Qt 依赖）。"""

import datetime

import pytest

from stock_monitor.core.workers.seal_alert import (
    SealAlertConfig,
    SealAlertTracker,
    compute_seal_state,
    is_in_call_auction,
)

M = 1_000_000
BASE = datetime.datetime(2026, 11, 30, 10, 0, 0)


def _info(seal_vol, price=10.0, cum_vol=0.0, sealed=True, *, key="bid1_volume"):
    """构造 easyquotation 原始行情 dict（价格单位元，量单位股）。"""
    if sealed:
        return {
            "name": "测试股",
            "price": price,
            "now": price,
            "high": price,
            "low": price - 1.0,
            "bid1": price,
            key: seal_vol,
            "ask1": 0.0,
            "volume": cum_vol,
            "amount": cum_vol * price,
        }
    return {
        "name": "测试股",
        "price": price,
        "now": price - 0.2,
        "high": price,
        "low": price - 1.0,
        "bid1": price - 0.3,
        key: seal_vol,
        "ask1": price - 0.1,
        "volume": cum_vol,
    }


def _cfg(**overrides):
    defaults = {
        "enabled": True,
        "window": 180,
        "decay_ratio": 0.40,
        "min_seal_amount": 10_000_000.0,
        "min_net_outflow": 3_000_000.0,
        "cooldown": 180,
        "open_board": True,
        "min_seal_duration": 0,  # 测试默认关闭持续时间门槛，单独用例再验证
        "sample_interval": 5,
    }
    defaults.update(overrides)
    return SealAlertConfig(**defaults)


def _feed(tracker, code, vols, *, start=BASE, step=5, cum_vol=0.0, name="测试股"):
    all_events = []
    for i, vol in enumerate(vols):
        ts = start + datetime.timedelta(seconds=i * step)
        all_events.extend(
            tracker.update(code, _info(vol, cum_vol=cum_vol), name=name, ts=ts)
        )
    return all_events


# ---------- 封板判定 / 状态机 ----------


def test_compute_seal_state():
    assert compute_seal_state(_info(2 * M), 10.0) == ("up", 2 * M)
    assert compute_seal_state(_info(0, sealed=False), 9.8) == ("", 0.0)
    # 回退字段 bid_vol1
    info = _info(1.5 * M, key="bid_vol1")
    assert compute_seal_state(info, 10.0) == ("up", 1.5 * M)
    # 跌停方向
    down = {
        "price": 9.0,
        "now": 9.0,
        "high": 10.0,
        "low": 9.0,
        "bid1": 0.0,
        "ask1": 9.0,
        "ask1_volume": 2 * M,
    }
    assert compute_seal_state(down, 9.0) == ("down", 2 * M)


def test_state_machine_new_seal_then_open():
    tracker = SealAlertTracker(_cfg())
    events = _feed(tracker, "sh600001", [2 * M, 2 * M, 0], cum_vol=0)
    # 前两点封板不报警，第三点开板 → OPEN_BOARD
    assert len(events) == 1
    assert events[0].is_open_board
    assert events[0].side == "up"
    assert events[0].open_times == 1


def test_open_board_ignores_cooldown():
    tracker = SealAlertTracker(_cfg())
    # 跌停方向同样可用
    _feed(tracker, "sh600002", [2 * M] * 37 + [1 * M])
    ev = tracker.update(
        "sh600002",
        _info(0, sealed=False),
        ts=BASE + datetime.timedelta(seconds=185),
    )
    assert len(ev) == 1 and ev[0].is_open_board


# ---------- 阈值触发 / 不触发 ----------


def test_threshold_trigger():
    tracker = SealAlertTracker(_cfg())
    # 36 点峰值 2M，末点骤降到 1M（R=50%，净撤离≈10M 元）
    events = _feed(tracker, "sh600010", [2 * M] * 36 + [1 * M])
    assert len(events) == 1
    ev = events[0]
    assert not ev.is_open_board
    assert ev.seal_peak == 2 * M
    assert ev.seal_now == 1 * M
    assert pytest.approx(ev.decay_ratio, abs=1e-9) == 0.5
    assert pytest.approx(ev.net_outflow_amt, abs=1) == 10 * M


def test_no_trigger_ratio_below_threshold():
    tracker = SealAlertTracker(_cfg())
    # 缩水仅 5% → 不触发
    events = _feed(tracker, "sh600011", [2 * M] * 36 + [1.9 * M])
    assert events == []


def test_no_trigger_net_outflow_below_threshold():
    tracker = SealAlertTracker(_cfg())
    # 封单缩水达标但窗口内成交量增量 ΔV 抵消净撤离 → 不触发
    events = []
    for i in range(37):
        vol = 2 * M if i < 36 else 1.2 * M
        cum = 0 if i < 36 else 1 * M
        ts = BASE + datetime.timedelta(seconds=i * 5)
        events.extend(
            tracker.update("sh600012", _info(vol, cum_vol=cum), ts=ts)
        )
    assert events == []


def test_no_trigger_below_min_seal_amount():
    tracker = SealAlertTracker(_cfg())
    # 封单额 0.5M 股 × 10 元 = 500 万 < 1000 万门槛 → 不触发
    events = _feed(tracker, "sh600013", [0.5 * M] * 36 + [0.1 * M])
    assert events == []


# ---------- 冷却 ----------


def test_cooldown_suppresses_then_allows():
    tracker = SealAlertTracker(_cfg(cooldown=180))
    # 首次触发
    events = _feed(tracker, "sh600020", [2 * M] * 36 + [1 * M])
    assert len(events) == 1
    # 回封到峰值后再次骤降，但距上次告警 < 冷却 → 不触发
    later = []
    for i in range(37, 43):  # t=185..210
        vol = 2 * M if i < 42 else 1 * M
        ts = BASE + datetime.timedelta(seconds=i * 5)
        later.extend(tracker.update("sh600020", _info(vol), ts=ts))
    assert later == []
    # 超过冷却后再次骤降 → 触发
    after = []
    for i in range(43, 74):  # t=215..365
        vol = 2 * M if i < 73 else 1 * M
        ts = BASE + datetime.timedelta(seconds=i * 5)
        after.extend(tracker.update("sh600020", _info(vol), ts=ts))
    assert len(after) == 1


# ---------- 集合竞价排除 ----------


def test_call_auction_exclusion():
    # 早盘集合竞价 9:20：满足阈值也不报警
    tracker = SealAlertTracker(_cfg())
    auction_base = datetime.datetime(2026, 11, 30, 9, 20, 0)
    events = _feed(
        tracker, "sh600030", [2 * M] * 36 + [1 * M], start=auction_base
    )
    assert events == []
    # 尾盘集合竞价 14:57–15:00（用 4 秒间隔确保 37 点都落在窗口内）
    tracker2 = SealAlertTracker(_cfg())
    tail_base = datetime.datetime(2026, 11, 30, 14, 57, 0)
    events2 = _feed(
        tracker2, "sh600031", [2 * M] * 36 + [1 * M], start=tail_base, step=4
    )
    assert events2 == []


def test_is_in_call_auction():
    assert is_in_call_auction(datetime.datetime(2026, 11, 30, 9, 15))
    assert is_in_call_auction(datetime.datetime(2026, 11, 30, 9, 29, 59))
    assert not is_in_call_auction(datetime.datetime(2026, 11, 30, 9, 30))
    assert is_in_call_auction(datetime.datetime(2026, 11, 30, 14, 57))
    assert not is_in_call_auction(datetime.datetime(2026, 11, 30, 15, 0))
    assert not is_in_call_auction(datetime.datetime(2026, 11, 30, 10, 0))


# ---------- 开关 / 配置 ----------


def test_disabled_emits_nothing():
    tracker = SealAlertTracker(_cfg(enabled=False))
    events = _feed(tracker, "sh600040", [2 * M] * 36 + [1 * M])
    assert events == []


def test_min_seal_duration_guard():
    tracker = SealAlertTracker(_cfg(min_seal_duration=180))
    # 封板仅 60 秒（12 点）就骤降 → 不触发
    events = _feed(tracker, "sh600041", [2 * M] * 11 + [1 * M], step=5)
    assert events == []


def test_config_from_dict_defaults_and_overrides():
    cfg = SealAlertConfig.from_dict({})
    assert cfg.enabled is True
    assert cfg.window == 180
    assert cfg.decay_ratio == 0.40
    assert cfg.min_seal_amount == 10_000_000.0
    assert cfg.min_net_outflow == 3_000_000.0
    assert cfg.cooldown == 180
    assert cfg.open_board is True

    cfg2 = SealAlertConfig.from_dict(
        {"seal_alert_window": 300, "seal_alert_enabled": False}
    )
    assert cfg2.window == 300 and cfg2.enabled is False
