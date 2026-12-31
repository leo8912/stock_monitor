import contextlib
import io
import json
import os
import sys
import threading
import time

import pandas as pd

from stock_monitor.config.manager import get_config_dir
from stock_monitor.utils.logger import app_logger

from .symbol_resolver import SymbolResolver, SymbolType

# stdout/stderr 无窗口模式补丁的进程级互斥：还原时仅当流仍等于本线程写入的
# 占位对象才置回，避免覆盖其他线程的补丁
_stdout_patch_lock = threading.Lock()

# resolve_missing 触发全量同步的节流间隔（秒）
_SYNC_THROTTLE_SECONDS = 1800


def safe_log_info(msg: str) -> None:
    """安全的日志 info 方法，防止日志系统关闭导致异常。"""
    try:
        app_logger.info(msg)
    except Exception:
        # 日志系统不可用时的最后兜底输出（非普通日志，刻意用 print，故不替换）
        print(f"INFO: {msg}")


def safe_log_warning(msg: str) -> None:
    """安全的日志 warning 方法，防止日志系统关闭导致异常。"""
    try:
        app_logger.warning(msg)
    except Exception:
        # 日志系统不可用时的最后兜底输出（非普通日志，刻意用 print，故不替换）
        print(f"WARNING: {msg}")


def safe_log_error(msg: str) -> None:
    """安全的日志 error 方法，防止日志系统关闭导致异常。"""
    try:
        app_logger.error(msg)
    except Exception:
        # 日志系统不可用时的最后兜底输出（非普通日志，刻意用 print，故不替换）
        print(f"ERROR: {msg}")


class MootdxNameRegistry:
    """负责单独管理标的名称的手工缓存和更新映射

    原使用 mootdx stocks() 全量同步名称，现已切换为 easyquotation + 批量行情获取。
    缓存文件仍使用 mootdx_names.json 以保持向后兼容。
    """

    def __init__(self, mootdx_client=None, parent=None) -> None:
        """初始化名称登记表。

        Args:
            mootdx_client: 数据适配器 client，可为 None（后续通过 update_client 注入）。
            parent: 持有该登记表的父对象，用于延迟获取 client。
        """
        self.mootdx_client = mootdx_client
        self._parent = parent  # 持有父对象引用以访问延迟初始化的 client
        self._name_cache = self._load_name_cache()
        self._last_sync_ts = 0.0  # 上次全量同步时间（monotonic，用于节流）
        self._sync_throttle_lock = threading.Lock()  # 保护节流检查-占位的原子性

    def update_client(self, client) -> None:
        """更新 MarketDataAdapter client 引用"""
        self.mootdx_client = client

    def _get_client(self):
        """获取 MarketDataAdapter client，支持延迟初始化"""
        if self._parent is not None:
            # 通过父对象的 property 触发延迟初始化
            adapter = getattr(self._parent, "market_adapter", None)
            if adapter is not None:
                return adapter
            # 向后兼容
            return getattr(self._parent, "mootdx_client", None)
        return self.mootdx_client

    def _get_name_cache_file(self) -> str:
        """返回名称缓存文件的绝对路径。"""
        return os.path.join(get_config_dir(), "mootdx_names.json")

    def _load_name_cache(self) -> dict:
        """从磁盘加载名称缓存，失败时返回空字典。"""
        cache_file = self._get_name_cache_file()
        if os.path.exists(cache_file):
            try:
                with open(cache_file, encoding="utf-8") as f:
                    data = json.load(f)
                    # 清洗可能存在的 \x00
                    return {
                        k: str(v).replace("\x00", "").strip() for k, v in data.items()
                    }
            except Exception as e:
                safe_log_warning(f"加载名称缓存失败（{cache_file}）：{e}，将使用空缓存")
        return {}

    def _save_name_cache(self) -> None:
        """将名称缓存写入磁盘，失败时记录错误但不抛出。"""
        cache_file = self._get_name_cache_file()
        try:
            os.makedirs(os.path.dirname(cache_file), exist_ok=True)
            with open(cache_file, "w", encoding="utf-8") as f:
                json.dump(self._name_cache, f, ensure_ascii=False)
        except Exception as e:
            # 使用安全的日志方法
            safe_log_error(f"保存缓存失败：{e}")

    def sync_mootdx_names(self) -> None:
        """全量同步名称字典（使用 MarketDataAdapter stocks() 方法）"""
        client = self._get_client()

        if client is None:
            safe_log_error("MarketDataAdapter client 为 None，无法同步名称")
            if self._parent is not None:
                try:
                    safe_log_error(f"parent: {self._parent}")
                    safe_log_error(
                        f"parent.market_adapter: {getattr(self._parent, 'market_adapter', 'N/A')}"
                    )
                except Exception as e:
                    safe_log_error(f"访问 parent 属性失败：{e}")
            return

        # 防御 PyInstaller 窗口模式下 sys.stdout/stderr 为 None 的问题：
        # 无窗口模式下直接赋值补丁占位流，用模块级锁保证补丁/还原成对出现，
        # 且还原前校验流仍等于本线程写入的占位，避免覆盖其他线程的补丁
        with _stdout_patch_lock:
            _sentinel = io.StringIO()
            _patched_stdout = sys.stdout is None
            _patched_stderr = sys.stderr is None
            if _patched_stdout:
                sys.stdout = _sentinel
            if _patched_stderr:
                sys.stderr = _sentinel

            _stderr_capture = io.StringIO()

            safe_log_info("本地缓存中存在未知名称，触发全量名称字典同步...")
            try:
                safe_log_info(
                    f"调用 client.stocks(market=0)，client 类型：{type(client)}"
                )

                with (
                    contextlib.redirect_stdout(io.StringIO()),
                    contextlib.redirect_stderr(_stderr_capture),
                ):
                    sz_df = client.stocks(market=0)
                    sh_df = client.stocks(market=1)

                safe_log_info(
                    f"sz_df 获取成功，行数：{len(sz_df) if sz_df is not None else 'None'}"
                )
                safe_log_info(
                    f"sh_df 获取成功，行数：{len(sh_df) if sh_df is not None else 'None'}"
                )

                # client.stocks() 可能合法返回 None，先过滤再拼接
                frames = [df for df in (sz_df, sh_df) if df is not None]
                full_df = pd.concat(frames) if frames else pd.DataFrame()
                safe_log_info(f"数据合并成功，总行数：{len(full_df)}")

                temp_names = {}
                for df, market in [(sz_df, 0), (sh_df, 1)]:
                    if df is not None:
                        for _, row in df.iterrows():
                            code = str(row["code"])
                            name = str(row["name"])

                            # [ELEGANT] 使用 SymbolResolver 统一识别逻辑
                            config = SymbolResolver.resolve(code, market)
                            full_symbol = f"{SymbolResolver.get_market_prefix(config.market)}{config.code}"

                            # 特殊修正：如果是上证指数，确保名称正确
                            if (
                                config.type == SymbolType.INDEX
                                and config.code in ("000001", "999999")
                                and config.market == 1
                            ):
                                name = "上证指数"

                            # 存储带前缀的完整键
                            temp_names[full_symbol] = name

                self._name_cache.update(temp_names)

                # 最终兜底：确保上证指数 sh000001 不会被任何逻辑篡改
                self._name_cache["sh000001"] = "上证指数"

                # 保存缓存前检查是否有数据
                if (sz_df is not None and not sz_df.empty) or (
                    sh_df is not None and not sh_df.empty
                ):
                    self._save_name_cache()
                    safe_log_info(
                        f"全量字典同步完毕，共计 {len(full_df)} 只标的写入缓存。"
                    )
                else:
                    safe_log_warning("获取到的数据为空")
            except Exception as e:
                import traceback

                error_detail = traceback.format_exc()
                error_msg = f"全量同步名称字典失败：{e}\n详细堆栈:\n{error_detail}"
                safe_log_error(error_msg)
            finally:
                # 仅当流仍是本线程写入的占位时才还原，避免覆盖他人补丁
                if _patched_stdout and sys.stdout is _sentinel:
                    sys.stdout = None
                if _patched_stderr and sys.stderr is _sentinel:
                    sys.stderr = None

    def get_name(self, symbol: str) -> str:
        """从缓存安全获取名称，支持通过 SymbolResolver 归一化键"""
        # 1. 尝试归一化键 (如 sh000001 -> sh999999)；解析失败时回退原始键
        try:
            config = SymbolResolver.resolve(symbol)
            prefix = SymbolResolver.get_market_prefix(config.market)
            normalized_key = f"{prefix}{config.code}"
        except (ValueError, IndexError, AttributeError, TypeError):
            normalized_key = symbol

        # 2. 依次尝试：归一化键 -> 原始键 -> 原始键本身
        return self._name_cache.get(
            normalized_key, self._name_cache.get(symbol, symbol)
        )

    def resolve_missing(self, missing_codes: list[str]) -> None:
        """若存在缺失代码则触发全量名称同步（30 分钟节流，避免频繁全量拉取）。

        get_name 未命中时本就返回代码本身作兜底，无需写自映射污染缓存。
        """
        if not missing_codes:
            return
        # 锁内完成"检查-占位"，防止并发线程同时通过节流检查触发重复全量同步
        with self._sync_throttle_lock:
            now = time.monotonic()
            if now - self._last_sync_ts < _SYNC_THROTTLE_SECONDS:
                return
            # 先占位时间戳，防止并发路径在同步期间重复触发
            self._last_sync_ts = now
        self.sync_mootdx_names()
