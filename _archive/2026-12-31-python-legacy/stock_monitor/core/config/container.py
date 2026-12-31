"""
依赖注入容器模块
用于管理核心组件的依赖关系
"""

from __future__ import annotations

import inspect
import threading
import warnings
from collections.abc import Callable
from typing import Any, TypeVar

from stock_monitor.config.manager import ConfigManager
from stock_monitor.core.data import StockDataFetcher
from stock_monitor.core.market import StockManager
from stock_monitor.core.stock_service import StockDataService
from stock_monitor.data.stock.stock_db import StockDatabase
from stock_monitor.utils.logger import app_logger

# 类型变量用于泛型
T = TypeVar("T")

# 已知的自动创建服务类型注册表
# 使用 frozenset 提高成员检查效率
_AUTO_CREATEABLE_TYPES: frozenset[type] = frozenset(
    [
        ConfigManager,
        StockDataService,
        StockManager,
        StockDatabase,
        StockDataFetcher,
    ]
)


class DIContainer:
    """依赖注入容器 - 支持类型和字符串键"""

    _instance = None
    _lock = threading.Lock()

    def __new__(cls):
        if cls._instance is None:
            with cls._lock:
                if cls._instance is None:
                    cls._instance = super().__new__(cls)
                    cls._instance._initialized = False
        return cls._instance

    def __init__(self):
        if self._initialized:
            return
        # 用类级锁保护初始化，避免 check-then-act 竞态。
        # 必须先创建 _access_lock 再发布 _initialized = True，
        # 确保任何观察到 _initialized == True 的线程都能拿到 _access_lock。
        with self._lock:
            if self._initialized:
                return
            self._factories: dict[type | str, Callable] = {}
            self._singletons: dict[type | str, Any] = {}
            self._access_lock = threading.Lock()
            self._initialized = True
            app_logger.debug("DI容器初始化完成")

    def register_singleton(self, key: type | str, instance: Any) -> None:
        """
        注册单例服务

        Args:
            key: 服务类型或字符串键
            instance: 服务实例
        """
        with self._access_lock:
            self._singletons[key] = instance
        app_logger.debug(f"注册单例服务: {key}")

    def register_factory(self, key: type | str, factory: Callable) -> None:
        """
        注册工厂函数

        Args:
            key: 服务类型或字符串键
            factory: 工厂函数
        """
        with self._access_lock:
            self._factories[key] = factory
        app_logger.debug(f"注册工厂: {key}")

    def register(self, key: type | str, instance: Any) -> None:
        """
        注册服务实例(向后兼容)

        Args:
            key: 服务类型或字符串键
            instance: 服务实例
        """
        self.register_singleton(key, instance)

    def get(self, key: type | str) -> Any:
        """
        获取服务实例

        Args:
            key: 服务类型或字符串键

        Returns:
            服务实例

        Raises:
            KeyError: 如果服务未注册且无法自动创建
        """
        # 优先返回已注册的单例
        if key in self._singletons:
            with self._access_lock:
                if key in self._singletons:
                    return self._singletons[key]

        # 使用工厂创建：锁内只取工厂，工厂在锁外执行（工厂内部可能再调 get()，持锁会自死锁）
        factory = None
        with self._access_lock:
            if key in self._singletons:
                return self._singletons[key]
            factory = self._factories.get(key)
        if factory is not None:
            instance = factory()
            with self._access_lock:
                # 复查，避免并发时单例被覆盖
                existing = self._singletons.get(key)
                if existing is not None:
                    return existing
                self._singletons[key] = instance
            app_logger.debug(f"通过工厂创建服务: {key}")
            return instance

        # 向后兼容:自动创建已知服务类型
        if isinstance(key, type):
            # 检查是否为已知的可自动创建类型
            if key in _AUTO_CREATEABLE_TYPES:
                warnings.warn(
                    f"服务 {key.__name__} 未显式注册，自动创建仅用于向后兼容。"
                    f"建议使用 container.register_singleton({key.__name__}, {key.__name__}()) 显式注册。",
                    DeprecationWarning,
                    stacklevel=2,
                )
                instance = self._auto_create(key)
                if instance is not None:
                    with self._access_lock:
                        # 锁内复查 _singletons，避免并发时单例被覆盖
                        if key in self._singletons:
                            return self._singletons[key]
                        self._singletons[key] = instance
                    return instance
            else:
                # 类型不在注册表中，无法自动创建
                app_logger.error(
                    f"服务未注册且无法自动创建: {key.__name__}。"
                    f"请使用 container.register_singleton() 显式注册。"
                )

        raise KeyError(f"服务未注册: {key}")

    def _auto_create(self, service_type: type[T]) -> T | None:
        """
        自动创建服务实例(向后兼容)

        警告: 此功能仅为向后兼容而保留。新代码应显式注册所有服务。

        Args:
            service_type: 服务类型

        Returns:
            服务实例或None

        Raises:
            TypeError: 如果服务类型不在已知注册表中
        """
        # 使用 is 进行身份检查（更类型安全）
        if service_type is ConfigManager:
            app_logger.debug("自动创建ConfigManager")
            return ConfigManager()
        elif service_type is StockDataService:
            app_logger.debug("自动创建StockDataService")
            return StockDataService()
        elif service_type is StockManager:
            app_logger.debug("复用模块级 StockManager 单例")
            from stock_monitor.core.market.stock_manager import stock_manager

            return stock_manager
        elif service_type is StockDatabase:
            app_logger.debug("自动创建StockDatabase")
            return StockDatabase()
        elif service_type is StockDataFetcher:
            app_logger.debug("自动创建StockDataFetcher")
            return StockDataFetcher()

        # 类型不在已知注册表中
        app_logger.warning(
            f"尝试自动创建未知服务类型: {service_type.__name__}。"
            f"已知类型: {[t.__name__ for t in _AUTO_CREATEABLE_TYPES]}。"
            f"请显式注册此服务。"
        )
        return None

    def resolve(self, cls: type) -> Any:
        """
        自动解析类的依赖并创建实例

        Args:
            cls: 要创建的类

        Returns:
            类实例
        """
        try:
            # 获取构造函数签名
            sig = inspect.signature(cls.__init__)
            params = {}

            for param_name, param in sig.parameters.items():
                if param_name == "self":
                    continue
                # *args/**kwargs 不是必需依赖
                if param.kind in (param.VAR_POSITIONAL, param.VAR_KEYWORD):
                    continue

                has_annotation = param.annotation != inspect.Parameter.empty
                resolved = False
                # 有注解时优先按注解解析，失败再回退参数名（避免同名字符串键注入错误类型）
                lookup_keys = (
                    (param.annotation, param_name) if has_annotation else (param_name,)
                )
                for key in lookup_keys:
                    try:
                        params[param_name] = self.get(key)
                        resolved = True
                        break
                    except KeyError:
                        continue

                if not resolved:
                    if param.default == inspect.Parameter.empty:
                        app_logger.error(
                            f"无法解析必需依赖: {cls.__name__}.{param_name} "
                            f"(类型: {param.annotation if has_annotation else '无注解'})"
                        )
                        raise KeyError(
                            f"无法解析必需依赖: {cls.__name__}.{param_name}"
                        ) from None
                    app_logger.debug(
                        f"可选依赖未找到，使用默认值: {cls.__name__}.{param_name}"
                    )

            instance = cls(**params)
            app_logger.debug(f"自动解析并创建: {cls.__name__}")
            return instance

        except Exception as e:
            app_logger.error(f"解析依赖失败: {cls.__name__}, 错误: {e}")
            raise

    def has(self, key: type | str) -> bool:
        """
        检查服务是否已注册

        Args:
            key: 服务类型或字符串键

        Returns:
            是否已注册
        """
        with self._access_lock:
            return key in self._singletons or key in self._factories

    def clear(self) -> None:
        """清空所有注册的服务(主要用于测试)"""
        with self._access_lock:
            self._factories.clear()
            self._singletons.clear()
        app_logger.debug("DI容器已清空")


# 创建全局容器实例
container = DIContainer()
