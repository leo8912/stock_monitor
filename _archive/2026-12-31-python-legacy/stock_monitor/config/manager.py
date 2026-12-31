import json
import os
import shutil
import sys
import threading
from pathlib import Path
from typing import Any

from ..utils.logger import app_logger

APP_DIR_NAME = "stock_monitor"
CONFIG_DIR_NAME = ".stock_monitor"


def _get_legacy_repo_config_dir() -> Path:
    """返回旧版开发环境使用的仓库内配置目录。"""
    package_root = Path(__file__).resolve().parent.parent
    return package_root / CONFIG_DIR_NAME


def _get_user_data_root() -> Path:
    """返回当前用户的数据根目录。"""
    if sys.platform == "win32":
        base_dir = os.environ.get("LOCALAPPDATA") or os.environ.get("APPDATA")
        if base_dir:
            return Path(base_dir)
    return Path.home() / ".local" / "share"


def _get_user_config_dir() -> Path:
    """开发环境统一使用用户目录，避免污染仓库。"""
    return _get_user_data_root() / APP_DIR_NAME


def _migrate_legacy_repo_config_if_needed(target_dir: Path) -> None:
    """首次切换到用户目录时，迁移旧仓库内的配置和缓存。"""
    legacy_dir = _get_legacy_repo_config_dir()
    if legacy_dir.resolve() == target_dir.resolve():
        return

    if not legacy_dir.exists() or target_dir.exists():
        return

    try:
        target_dir.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(legacy_dir, target_dir)
        app_logger.info(f"已迁移旧配置目录: {legacy_dir} -> {target_dir}")
    except Exception as e:
        app_logger.warning(f"迁移旧配置目录失败，将继续使用新目录: {e}")


def get_config_dir():
    """获取配置目录路径，区分开发环境和生产环境。"""
    if hasattr(sys, "_MEIPASS"):
        config_dir = Path(os.path.dirname(sys.executable)) / CONFIG_DIR_NAME
    else:
        config_dir = _get_user_config_dir()
        _migrate_legacy_repo_config_if_needed(config_dir)

    config_dir.mkdir(parents=True, exist_ok=True)
    app_logger.info(f"使用配置目录: {config_dir}")
    return str(config_dir)


CONFIG_DIR = get_config_dir()
CONFIG_PATH = os.path.join(CONFIG_DIR, "config.json")


class ConfigManager:
    """配置管理器，封装配置的加载和保存操作"""

    _instance = None
    _default_config_path = CONFIG_PATH  # 类级别默认值
    _class_lock = threading.Lock()

    def __new__(cls, config_path: str = CONFIG_PATH):
        """
        实现单例模式，确保全局只有一个配置管理器实例

        Args:
            config_path: 配置文件路径（仅首次调用生效）

        Note:
            单例模式下，首次调用确定配置路径，后续调用忽略参数
        """
        if cls._instance is None:
            with cls._class_lock:
                if cls._instance is None:
                    # 首次创建：存储路径到类属性
                    cls._default_config_path = config_path
                    cls._instance = super().__new__(cls)
                    cls._instance._initialized = False
                    cls._instance._config_path = config_path  # 直接存储到实例
        return cls._instance

    def __init__(self, config_path: str = CONFIG_PATH):
        """
        初始化配置管理器

        Args:
            config_path: 配置文件路径（仅首次调用生效）

        Note:
            单例模式下，首次调用确定配置路径，后续调用忽略参数
        """
        # 类锁保护首次初始化，避免双线程同时 _load_config
        with self._class_lock:
            if self._initialized:
                if (
                    config_path != self._config_path
                    and config_path != self.__class__._default_config_path
                ):
                    app_logger.warning(
                        f"ConfigManager 单例已初始化，忽略传入的 config_path: {config_path} "
                        f"(已使用: {self._config_path})"
                    )
                return

            self._config_path = config_path
            self.config_path = config_path  # 保持向后兼容
            self._config: dict[str, Any] = {}
            self._instance_lock = threading.Lock()
            self._dirty = False
            self._flush_timer: threading.Timer | None = None
            self._load_config()
            self._initialized = True

    def _load_config(self) -> None:
        """加载配置文件，包含完整的错误处理和默认值"""
        try:
            if not os.path.exists(self.config_path):
                self._handle_missing_config_file()
                return

            with open(self.config_path, encoding="utf-8") as f:
                config: dict[str, Any] = json.load(f)

            # 确保必要的键存在
            self._ensure_required_keys_exist(config)
            self._config = config
        except json.JSONDecodeError:
            self._handle_corrupted_config_file("JSON解码错误")
        except PermissionError:
            self._handle_permission_error_config()
        except Exception as e:
            self._handle_unknown_error_config(e)

    def _handle_missing_config_file(self) -> None:
        """处理配置文件不存在的情况"""
        self._create_default_config()

    def _save_config(self) -> bool:
        """
        保存配置文件（原子写入，防止中断导致文件损坏）

        Returns:
            bool: 保存是否成功
        """
        try:
            # 先写入临时文件，再原子替换，防止写入中断导致文件损坏
            tmp_path = self.config_path + ".tmp"
            with open(tmp_path, "w", encoding="utf-8") as f:
                json.dump(self._config, f, ensure_ascii=False, indent=2)
            # 原子替换（Windows 上 os.replace 是原子操作）
            os.replace(tmp_path, self.config_path)
            app_logger.info("配置文件保存成功")
            return True
        except Exception as e:
            app_logger.error(f"保存配置文件时发生错误: {e}")
            # 清理临时文件
            try:
                if os.path.exists(tmp_path):
                    os.remove(tmp_path)
            except OSError:
                pass
            return False

    def get(self, key: str, default: Any = None) -> Any:
        """
        获取配置项的值

        Args:
            key: 配置项键名
            default: 默认值

        Returns:
            配置项的值或默认值
        """
        with self._instance_lock:
            return self._config.get(key, default)

    def set(self, key: str, value: Any, *, flush: bool = True) -> bool:
        """
        设置配置项的值

        Args:
            key: 配置项键名
            value: 配置项的值
            flush: True 立即落盘；False 仅更新内存并防抖落盘

        Returns:
            bool: 内存更新成功；flush=True 时同时表示落盘结果
        """
        with self._instance_lock:
            self._config[key] = value
            if not flush:
                self._dirty = True
                self._schedule_flush_locked()
                return True
            return self._save_config()

    def _schedule_flush_locked(self, delay: float = 0.5) -> None:
        """在已持有 _instance_lock 时调度防抖落盘。"""
        if self._flush_timer is not None:
            self._flush_timer.cancel()

        def _fire() -> None:
            with self._instance_lock:
                if not getattr(self, "_dirty", False):
                    return
                # 保存成功才清除脏标记，失败时保留以便下次 set/flush 重试
                if self._save_config():
                    self._dirty = False

        t = threading.Timer(delay, _fire)
        t.daemon = True
        self._flush_timer = t
        t.start()

    def flush(self) -> bool:
        """立即写出防抖中的配置。"""
        with self._instance_lock:
            if self._flush_timer is not None:
                self._flush_timer.cancel()
                self._flush_timer = None
            if not getattr(self, "_dirty", False):
                return True
            if not self._save_config():
                return False
            self._dirty = False
            return True

    def _create_default_config(self) -> dict[str, Any]:
        """创建默认配置文件（原子写入）"""
        default_config = self._get_default_config()
        tmp_path = self.config_path + ".tmp"
        with open(tmp_path, "w", encoding="utf-8") as f:
            json.dump(default_config, f, ensure_ascii=False, indent=2)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp_path, self.config_path)
        self._config = default_config
        return default_config

    def _get_default_config(self) -> dict[str, Any]:
        """获取默认配置"""
        return {
            "user_stocks": ["sh600460", "sh603986", "sh600030", "sh000001"],
            "refresh_interval": 5,
            "window_pos": [],
            "quant_enabled": False,
            "wecom_webhook": "",
            "push_mode": "webhook",
            "wecom_corpid": "",
            "wecom_corpsecret": "",
            "wecom_agentid": "",
            "auto_start": False,
            "font_size": 13,
            "font_family": "微软雅黑",
            "transparency": 80,
            "drag_sensitivity": 5,
            "auto_export_excel": False,
            "auto_close_export": False,
            # 任务栏行情条配置
            "taskbar_quote_enabled": False,
            "taskbar_carousel_interval": 5,
            "taskbar_per_page": 3,
            "taskbar_show_price": True,
            "taskbar_show_change": True,
            "taskbar_show_dark_flow": False,
            "taskbar_show_seal": True,
            # 封单骤减弹窗预警（默认中性方案，全部可配置）
            "seal_alert_enabled": True,
            "seal_alert_window": 180,  # 评估窗口（秒）
            "seal_alert_decay_ratio": 0.40,  # 缩水比 R 阈值
            "seal_alert_min_seal_amount": 10000000,  # 最小封单额（元）
            "seal_alert_min_net_outflow": 3000000,  # 最小净撤离额（元）
            "seal_alert_cooldown": 180,  # 同股冷却（秒）
            "seal_alert_open_board": True,  # 开板立即提醒
            "seal_alert_min_seal_duration": 180,  # 封板持续时间门槛（秒）
            "seal_alert_sample_interval": 5,  # 采样间隔（秒）
            # 量化推送防抖动配置
            "quant_alert_cooldown": 1800,  # 基础冷却时间（秒），默认30分钟
            "quant_alert_score_threshold": 2,  # 评分变化阈值，超过此值才重新推送
            "quant_alert_merge_enabled": True,  # 是否启用信号合并推送
            "quant_min_push_score": 2,  # 最低推送评分，低于该分值不推送
            "report_trigger_window_minutes": 30,  # 定时复盘触发时间窗（分钟）
            "quant_max_workers": None,  # 量化扫描线程数（None=自动）
            "quant_scan_interval": 5 * 60,  # 量化扫描间隔（秒），默认 300
            "daily_report_times": ["11:35", "15:05"],  # 每日复盘触发时刻
            # 斐波那契配置
            "fib_levels": ["0.382", "0.500", "0.618"],  # 显示的斐波那契级别
            "fib_target_coefficients": {
                "wave_5_target": 0.618,  # 浪5目标系数
                "wave_4_retrace": 0.382,  # 浪4回调系数
                "wave_b_retrace": 0.5,  # B浪反弹系数
            },
        }

    def _ensure_required_keys_exist(self, config: dict[str, Any]) -> None:
        """确保必要的键存在"""
        default_config = self._get_default_config()
        for key, default_value in default_config.items():
            if key not in config:
                config[key] = default_value

    def _handle_corrupted_config_file(self, error_type: str) -> dict[str, Any]:
        """处理损坏的配置文件"""
        # 如果配置文件损坏，备份原文件并创建新配置
        error_msg = f"配置文件损坏({error_type})，正在创建新的配置文件..."
        app_logger.error(error_msg)

        if os.path.exists(self.config_path):
            # 备份原文件
            backup_path = self.config_path + ".bak"
            shutil.copy2(self.config_path, backup_path)
            backup_msg = f"原配置文件已备份为: {backup_path}"
            app_logger.info(backup_msg)

        # 创建默认配置文件（原子写入，防止中断导致文件损坏）
        default_config = self._get_default_config()
        tmp_path = self.config_path + ".tmp"
        with open(tmp_path, "w", encoding="utf-8") as f:
            json.dump(default_config, f, ensure_ascii=False, indent=2)
        os.replace(tmp_path, self.config_path)
        app_logger.info(f"默认配置文件已创建: {self.config_path}")
        self._config = default_config
        return default_config

    def _handle_permission_error_config(self) -> dict[str, Any]:
        """处理配置文件权限错误"""
        error_msg = "配置文件权限错误，请检查文件权限"
        app_logger.error(error_msg)
        default_config = self._get_default_config()
        self._config = default_config
        return default_config

    def _handle_unknown_error_config(self, e: Exception) -> dict[str, Any]:
        """处理未知错误"""
        app_logger.error(f"加载配置文件时发生未知错误: {e}")
        self._config = self._get_default_config()
        return self._config


def load_config() -> dict[str, Any]:
    """加载配置文件，包含完整的错误处理和默认值"""
    manager = ConfigManager()
    # 加锁读取，避免与 set() 并发写产生竞态
    with manager._instance_lock:
        return manager._config.copy()


def save_config(cfg: dict[str, Any]) -> bool:
    """
    保存配置文件

    Args:
        cfg: 配置字典

    Returns:
        bool: 保存是否成功
    """
    manager = ConfigManager()
    # 加锁合并保存，避免整体替换导致丢失未在 cfg 中的配置键
    with manager._instance_lock:
        merged = manager._config.copy()
        merged.update(cfg)
        # 确保必要的键存在
        manager._ensure_required_keys_exist(merged)
        manager._config = merged
        return manager._save_config()
