# 更新日志 (CHANGELOG)

## [v4.11.0] - 2026-11-30

> 任务栏行情条支持封单列；新增封单骤减弹窗预警；图标统一为 icon.ico；行情底座 Rust 化阶段 1（可选开关）。

### ✨ 新增 (Features)
- **任务栏封单列**：任务栏行情条新增「封单」列（涨停红/跌停绿），设置页「任务栏行情条」新增「显示封单」开关（默认开启，`taskbar_show_seal`）
- **封单骤减弹窗预警**：封板期间按滑动窗口评估封单缩水比与净撤离额（净撤离 ≈ 封单减少量 − 窗口成交量增量），默认 3 分钟窗口、缩水 ≥40% 且净撤离 ≥300 万元触发弹窗；封单额门槛/同股冷却/集合竞价排除/开板立即提醒，全部 `seal_alert_*` 可配置（设置页「封单骤减预警」区）
- **行情底座开关**：`STOCK_QUOTATION_BACKEND=rust/auto` 可启用 pyeasyquotation Rust 桥（默认纯 Python）；Rust 桥连接池线程安全，跳过 Session 线程本地化

### 🐛 修复 (Fixes)
- **图标**：托盘降级面板改用 `resources/icon.ico`（缺失时才回退动态文字图标）；主程序启动设置 AppUserModelID，任务栏按钮不再显示默认 Python 图标

### 🧪 测试 (Tests)
- 773 passed / 3 skipped；新增 `test_taskbar_seal_column.py`（封单列文本/颜色/宽度/开关）与 `test_seal_alert.py`（状态机/阈值/冷却/集合竞价/开板）
# 更新日志 (CHANGELOG)

## [v4.10.10] - 2026-10-13

> 更新镜像改为用户可配置（不内置）；GitHub API 直连失败时可回退镜像。

### ✨ 新增 (Features)
- **更新镜像设置**：设置页「更新镜像」按钮，每行一个前缀（`https://example.com/`），写入配置 `update_mirrors`；留空则仅用 GitHub 官方地址
- **下载 URL**：`build_download_urls` 只拼用户配置的镜像 + 官方，不再内置 `GITHUB_MIRROR_PREFIXES`
- **检查更新**：`github_api_request` 直连失败时按配置镜像回退

### 🐛 修复 (Fixes)
- 说明：内置镜像源部分已 429/503 失效导致「无法下载」；改为配置后可自行换源

### 🧪 测试 (Tests)
- 752 passed / 3 skipped；镜像读取/规范化/空配置仅官方源

## [v4.10.9] - 2026-10-12

> 整仓 `ocr scan` 跟进：约 311 条 C/H/M 逐条核实后实修约 84 处；大量 OCR 项为过时/误报，按证据跳过。

### 🐛 修复 (Fixes)
- **引擎**：波浪图 Datetime 轴整数坐标错位；`quant_report` 空 signals/None 价量；逐笔增量切片双计；`cache_manager` `max_size<=0`；常量映射只读化
- **数据**：K 线拉取后显式升序排序；港股行情键补前缀；大单/竞价字段容错；Sina 成交额单位（×100 误乘）移除并实盘核对；批量报价并发不再共用同一 easyquotation 实例
- **服务**：暗盘 `clean_code`/交易日 UTC+8/分页中断响应停止；导出 Excel 用 `with`；收盘调度任务快照迭代
- **Worker/UI**：`refresh_worker` 停止锁 + 唤醒；`signal_cache` NaN/Inf；测试推送凭据脱敏与竞态；设置对话框若干边界
- **配置/工具**：配置损坏原子重写、`_dirty` 成功后清除；`get_list` 防御性拷贝；`session_cache` 写盘成功再清 pending；`network_helper` 仅改 scheme；更新链 checker 空 tag、哈希响应 close 兼容 mock
- **脚本**：`multi_stock_analysis` 补 `pandas_ta` 导入与背离取点；`prepare_base_db` 连接 `finally` 关闭
- **CI**：pack-release 超时与权限收紧、release 版本校验

### 🧪 测试 (Tests)
- 749 passed / 3 skipped；`ruff check` / `format` 全绿

## [v4.10.8] - 2026-10-12

> ponytail-review 跟进：防抖占位失败回滚、扫描代际守卫、更新 BAT 去 delayed expansion、事件降级日志降噪。

### 🐛 修复 (Fixes)
- **推送防抖**：`dispatch_alert` 失败时回滚 `_should_push_signal` 写入的占位，冷却期内可重试（合并/单推两条路径）
- **扫描并发**：超时 abandon 的旧线程任务按 `_scan_generation` 直接退出，不再与下一轮扫描抢写共享状态
- **更新安装**：`update.bat` 去掉 `enabledelayedexpansion`，路径含 `!` 不再被吞；等待/重试循环改 goto + `if errorlevel`
- **事件总线**：无 Qt dispatcher 的同步兜底改 `debug`，工作线程发布不再刷 error
- **市场统计**：去掉无效半角 `"A股"` 过滤（新浪实为全角 `Ａ股指数`，靠「指数」命中）

### 🧪 测试 (Tests)
- 新增 `tests/test_ponytail_review_fixes.py`：mootdx 切片方向、LRU `ttl_override`、Content-Range 起点、BAT 转义、推送回滚、扫描代际
- 补：`run_report` 拒绝覆盖、EventBus 无 dispatcher 同步分发、A 股 `get_quotation_engine` 返回 sina、全角指数过滤

## [v4.10.7] - 2026-10-12

> open-code-review 全仓审查修复：1 critical + 34 high + 72 medium，覆盖更新链、并发竞态、数据正确性与死代码。

### 🐛 修复 (Fixes)
- **更新链**：下载假成功路径（非 200/206、总长未知不判成功）、Content-Range 解析/续传起点校验、包内缺 `stock_monitor.exe` 中止安装、哈希源强制 https、4xx 不再进重试退避
- **并发**：`quant_cache`/`stock_data_fetcher`/`stock_manager` 懒初始化加锁；量化防抖检查-占位原子化防重复推送；DI 容器锁外执行工厂防自死锁；`scan_finished` 必发防 UI 卡死；`quant_worker` 超时不再 join 阻塞主循环
- **数据正确性**：mootdx `start/offset` 切片方向修正（证据链：tdxpy 协议语义）；逐笔买卖类型列索引 5→6；A 股单票 `fetch_single` 接通新浪路径；`sz000001` 不再误判指数；`resolve` 显式 market 分支复用类型识别；backtest 胜率分母只计有效信号；顶背离文案高/低点随 `top` 切换；OBV 计算补 `df.copy()`
- **可靠性**：`refresh_error` 全部失败时正常触发；停止刷新不再误标收盘数据已取；禁用自启动同删 BAT 回退项；缓存坏条目不再丢弃整个防重缓存；收盘导出失败可重试、bool 结果不冒充文件路径；DB 半初始化单例、`close_all` 先取写锁、UPSERT 降级收窄
- **安全**：`get_bool`/`get_str` 不再丢弃类型不匹配的已存值（0/1 开关可正常关闭）；NaN/Inf 行情校验拒绝
- **事件总线**：惰性检测 Qt dispatcher（修复导入期快照恒 False），无事件循环时同步兜底不丢事件

### 🧹 清理 (Cleanup)
- 删除死参数/死字段/死分支：`other_hwnd`、`_last_report_type`、`_alert_cache`（保留外部引用）、`zigzag_data`、恒真 `len(parts)` 条件、`PermissionError` 不可达分支、downloader 不可达网络异常分支等
- `hook-akshare` 去重显式清单与 `include_py_files=True`（包体瘦身）；`prepare_base_db` 猴子补丁 try/finally + WAL checkpoint + 路径锚定
- 测试脚本退出码传播（`run_tests.py`/`run_tests.ps1`），失败不再被 CI 误判成功

### 🧪 测试 (Tests)
- 736 passed / 3 skipped；`ruff check` / `ruff format --check` 全绿；同步 `test_division_guards`、`test_network_manager`、`test_symbol_resolver` 断言至修复后行为

## [v4.10.6] - 2026-10-08

> ponytail 精简：删除未使用的缓存层/健康检查/死工具，配置与重试入口收敛。

### 🧹 清理 (Cleanup)
- **删除** `SQLiteCache` / `TwoLevelCache`（生产零引用，量化仅用 `LRUCache`）及对应测试
- **删除** 启动健康检查 `health_check`（桌面应用自检无收益，`statvfs` 在 Windows 无效）
- **删除** 单实现 ABC `StockDataSource`、死函数 `is_equal` / `extract_code_from_text` / `safe_request_*`、`TimeoutConfig`、`APIResponseError`
- **删除** 手写 `retry_on_failure` / `safe_retry`（统一 `network_retry`）、`PerformanceMonitor`、`get_cache_stats`、`LRUCacheWithTTL` 空子类、`CacheWarmer.clear_caches/get_cache_status`（仅测试驱动）
- **删除** `error_handler.safe_call`：调用点改为直接 `try/except`

### 🔧 重构 (Refactor)
- **ConfigHelper 类移除**：类型安全读取内联进 `ConfigCenter`；UI 不再访问 `_config_helper` 私有属性
- **`ConfigCenter`**：去掉未用 `_cache`/`_cache_lock`/`get_float` 与未引用属性；`market_data_adapter._safe_float` 直调 `helpers.safe_float`

### 🧪 测试 (Tests)
- 全量门禁：`ruff check` / `ruff format --check` / `pytest tests/ -q`

## [v4.10.5] - 2026-09-23

> 整理全部文档与过时介绍：对齐版本/发布说明，归档历史报告，修正打包清单与死代码。

### 📚 文档 (Docs)
- **README**：去掉写死的 v4.9.0，改为指向 `pyproject.toml` 真源；升级机制改为多镜像 + 官方 SHA 信任说明
- **开发指南** `stock_monitor/docs/development_guide.md`：Python 3.11+、真实路径（`core/config/container` 等）、测试布局、**仅改 pyproject + CHANGELOG** 的发布流程
- **新增** `docs/README.md` 文档索引；导出指南指向 `services/reporting` 真源；防抖指南补全 UI/配置键对照
- **归档** `docs/archive/`：`REVIEW_REPORT-2025-04-09.md`、`新功能说明-收盘自动抓取.md`（带归档说明）
- 本地 Agent 规范（`.agents/`，不入库）同步：版本真源与 CI 触发条件纠正

### 🧹 清理 (Cleanup)
- **删除死代码** `ui/dialogs/backtest_result_dialog.py`（全库无引用）
- **stock_monitor.spec**：修正已不存在的 `dark_trade_service` / `dark_trade_stats` 隐藏导入为现包路径，并显式收集 `services.reporting`
- **scripts/\_\_init\_\_**：去掉不存在的 `data/` / `backtest/` / `research/` 目录描述

### 🧪 测试 (Tests)
- 全量门禁：`ruff check` / `ruff format --check` / `pytest tests/ -q`

## [v4.10.4] - 2026-09-23

> 精简发布流水线：打包不再重复跑 CI 已做过的 ruff/pytest，升级链路保持多镜像加速。

### 🧹 工程化 (Engineering)
- **pack-release 去重**：删除与 `ci.yml` 重复的质量门禁步骤；打包只负责依赖 → PyInstaller → SHA256 → Release
- **README**：工作流职责表同步（CI 管门禁，打包管发布）
- 日常 push 仍只跑 CI；仅 `pyproject.toml` 变更或手动 dispatch 触发打包

### 🧪 测试 (Tests)
- 升级链路：更新检查 / 多镜像 URL 构造 / 镜像可达与哈希文件内容 / 下载回退顺序
- 全量门禁：`ruff check` / `ruff format --check` / `pytest tests/ -q`

## [v4.10.3] - 2026-09-23

> 升级下载接入多 GitHub 加速镜像（替换已失效的 mirror.ghproxy.com），被墙/变慢时自动回退。

### 🚀 新功能 (Features)
- **多镜像加速下载**：`GITHUB_MIRROR_PREFIXES` 实测可用前缀（按速度粗排）`gh.ddlc.top` → `gh-proxy.cn` → `ghproxy.net` → `ghfast.top` → `gh-proxy.com`，再回退官方 `browser_download_url`
- **源失败自动切换**：沿用断点续传与多源轮询；SHA256 仍只信官方域名/Release body（镜像不参与哈希信任）

### 🔧 性能 (Performance)
- 实测（本机，Release `stock_monitor_v4.10.2`，512KB Range）：`gh.ddlc.top` ≈470 KB/s，`gh-proxy.cn`≈101、`ghproxy.net`≈91、官方≈80；旧 `mirror.ghproxy.com` SSL 失败已移除首选

### 🧪 测试 (Tests)
- `test_app_updater.py`：多镜像优先于官方、失效旧镜像不再作首源
- 全量门禁：`ruff check` / `ruff format --check` / `pytest tests/ -q`

## [v4.10.2] - 2026-09-23

> 修复本地/打包环境版本号被过期 egg-info 盖住，导致界面版本与更新检查停在旧号。

### 🐛 修复 (Fixes)
- **版本解析优先级**：`version.py` 改为 `pyproject.toml` > installed metadata > dev；过期 `egg-info`/`dist-info` 不再覆盖唯一真源
- **更新检测**：当前版本能正确读到 `pyproject.toml` 后，GitHub Release `stock_monitor_v4.10.1` 可被正常比较（已实测 `4.10.0 → 4.10.1` 可发现、`4.10.1 → 4.10.1` 为已最新）

### 🧪 测试 (Tests)
- 新增 `tests/test_version_resolution.py`：pyproject 真源、过期 metadata 覆盖、metadata/dev 兜底
- 全量门禁：`ruff check` / `ruff format --check` / `pytest tests/ -q` → **784 passed, 9 skipped, 13 deselected**

## [v4.10.1] - 2026-09-23

> 设置界面自适应与滚动、升级说明可滚动确认、升级下载改为后台线程，修复 UI 卡死与显示不全。

### 🐛 修复 (Fixes)
- **设置窗口自适应**：按可用屏幕缩放，支持最大化，标签页包入 `QScrollArea`，底部确定/取消固定宽度，解决大屏/小屏显示不全
- **升级说明可滚动**：新增 `UpdateConfirmDialog`，长文案滚动查看，确认按钮始终可见，不再被截断
- **升级下载不卡 UI**：`UpdateDownloadThread` 后台下载 + 进度回调；安全提示走 `BlockingQueuedConnection`，避免主线程同步 `download_update` 导致无响应

### 🧪 测试 (Tests)
- 滚动区/屏幕适配/更新确认框/下载线程 re-export 并入 `test_settings_pages_split.py`
- 全量门禁：`ruff check` / `ruff format --check` / `pytest tests/ -q` → **780 passed, 9 skipped, 13 deselected**；`settings_dialog.py` 保持 ≤ 500 行

## [v4.10.0] - 2026-09-23

> 全项目审查驱动的大范围优化：线程/资源安全、UI 热路径减负、HTTP 与配置收敛、工程化与 README 对齐（激进重构，部分行为可变更）。

### 🚀 新功能 (Features)
- **刷新间隔 1–60 秒自定义**：设置页由固定预设改为 spinbox，与文档一致
- **量化扫描调度可配置**：新增 `quant_scan_interval`（默认 300s）与 `daily_report_times`（默认 `11:35,15:05`）配置键及设置页「扫描调度」分组
- **独立 CI**：新增 `.github/workflows/ci.yml`（push/PR：ruff + format + pytest，Windows / Python 3.13）

### 🔧 性能 (Performance)
- **会话缓存节流**：行情刷新不再每轮主线程 `fsync` 写盘；≥30s 节流 + 关机/退出 `force`/`flush`，全部写盘在锁内串行
- **表格按需列宽**：仅布局变化或内容可能变宽时 `resizeColumnsToContents`
- **StockManager 单实例**：DI auto-create 复用模块级 `stock_manager`，消除双实例与变更检测分叉
- **去 JSON 热路径往返**：`fetch_and_process_stocks` 直接传 `dict`
- **配置写盘**：默认配置原子创建；设置批量保存改为 `set_deferred` + 一次 `flush`

### 🐛 修复 (Fixes)
- **波浪/对比弹窗 QThread 生命周期**：重载与关窗前 stop/wait，generation 丢弃过期结果
- **托盘 weakref**：主窗口已释放时回调安全跳过
- **收盘导出调度 stop**：改用 `wait_for_thread_stop`，避免固定 3s 返回
- **Excel 导出打包**：迁入 `stock_monitor/services/reporting/`，消除运行时 `from scripts.` 导入
- **线程池关闭**：`StockManager` / `stock_fetcher` atexit + 应用退出关闭
- **HTTP 统一**：`NetworkManager` 为规范客户端（共享 retry、显式 timeout、thread-local Session）；暗盘/更新下载改走该路径；失败统一返回 `None`

### 🧹 工程化 (Engineering)
- 移除 black（仅保留 ruff check/format）；`requires-python >=3.11`；pre-commit ruff 对齐
- 取消跟踪 `stock_monitor.egg-info/`、`test_output.txt`、`test_error.txt`、`.pytest_tmp_clean/` 并 gitignore
- pack-release 缓存键纳入 `pyproject.toml`
- README 重写：真实目录树、完整功能列表、版本以 `pyproject.toml` 为唯一真源

### 🧪 测试 (Tests)
- 新增：`test_project_optimization_core.py`、`test_network_manager.py`、`test_resource_close_and_excel_import.py` 及设置/资源相关补测
- 全量门禁：`ruff check stock_monitor tests` / `ruff format --check stock_monitor tests` / `pytest tests/ -q` → **778 passed, 9 skipped, 13 deselected**

## [v4.9.0] - 2026-09-22

> 量化推送接入具体指标数据、新增背离类信号、修复一批 P0 缺陷并把推送防抖配置接入设置界面。

### 🚀 新功能 (Features)
- **微信推送接入指标快照与背离量化详情**：新增 `build_push_snapshot`（RSI14 / 量比 / 布林位置 / MACD 柱 / 趋势 / 支撑压力 / 放量脉冲）与 `describe_macd_divergence` + `format_divergence_detail`（量化两个低/高点价格变化与 MACD 柱变化幅度），合并推送与单独推送两条路径均注入
- **新增信号**：MACD 顶背离（`check_macd_bearish_divergence`）、量价背离顶/底（`check_volume_price_divergence`，基于 OBV）、KDJ 金叉/死叉（`check_kdj_cross`）、均线金叉/死叉（`check_ema_cross`）；扫描接入产出并计入强度评分（底背离 +3、量价背离(底) +2、金叉类 +1；顶背离 -3、量价背离(顶) -2、死叉类 -1）
- **设置页新增「推送防抖」分组**：最低推送评分、同信号冷却（秒）、复盘触发窗口（分钟）、多信号合并推送开关，均接入 load/collect 与配置默认值（`quant_min_push_score`、`quant_alert_cooldown`、`quant_alert_merge_enabled`、`report_trigger_window_minutes`）
- **信号名唯一真源**：`quant_engine_constants.py` 新增 `SIGNAL_*` 常量块，引擎、扫描、回测、对比弹窗、推送统一引用

### 🐛 修复 (Fixes)
- **策略共振死代码**：引擎产出无空格名 "MACD底背离" 而 `is_confluence` 精确比对带空格名，生产环境共振从未触发；现比对前做空格归一化
- **OBV 信号重复**：引擎日线已产出 "OBV碎步吸筹" 时 `append_obv_signals` 跳过追加，同一现象不再推两条
- **对比弹窗 RSI 恒为 0**：`calculate_comprehensive_indicators` 缺 `rsi` 数值键，现补齐并新增 `volume_ratio`
- **报告负分显示 `+-3`**：`quant_report.format_report_content` 改用 `{score:+}` 格式化
- **BB 收口判定从未生效**：`check_bbands_squeeze` 要求 df 预含 `BBB_` 列而调用方原始 df 没有，现惰性补算且不污染调用者数据；扫描同步接入 BB 收口变盘信号产出
- **定时复盘漏报**：精确分钟相等匹配改为目标时刻后 `report_trigger_window_minutes`（默认 30）分钟窗口触发 + 当日同类型去重 + 周末交易日守护 + 时钟回拨/脏状态防护
- **推送文案字面 `**` 星号**：App/Webhook 均为 `msgtype=text` 不渲染 Markdown，`dispatch_alert` / `dispatch_report` / `dispatch_custom_message` 及 `alert_text`、`quant_worker` 上游文案统一剥离
- **报告负分与信号行格式**：报告信号行评分统一 `{score:+}`，与告警文案一致

### 🧪 测试 (Tests)
- `test_quant_indicators.py` 新增 BB 收口惰性补算两用例（不污染原始 df / 收口可判 True）
- `test_settings_pages_split.py` 设置页回环 source 补四个防抖键
- 全量门禁：`python -m pytest tests/ -q` → 731 passed, 11 skipped

## [v4.8.4] - 2026-09-22

> 修复 v4.8.3 引入的回归：更新后任务栏行情条在桌面状态下被任务栏盖住、无法恢复显示（全屏时因任务栏隐藏反而能看到）。

### 🐛 修复 (Fixes)
- **任务栏行情条被遮挡后无法恢复显示（v4.8.3 回归）**：`_is_covered` 的两个判定同时失效，导致置顶维持从"按需重抢"退化成"永不重抢"：
  - **z-order 视角**：`GetWindow(GW_HWNDFIRST)` 只比对带顶第一名，而 topmost 带顶常年驻留输入法/Shell 的**隐藏**窗口（`MSCTFIME UI`、`ForegroundStaging` 等），使"被遮挡"恒为真、防抖标志一次置位永不清零。现改为从带顶下行遍历，只认**可见且与行情条矩形真实相交**的窗口（`_rect_intersects`），上限 `_MAX_Z_PROBE` 步防死循环；
  - **命中测试视角**：`_get_window_rect` 返回 `(left, top, right, bottom)`，旧代码误按 `(x, y, w, h)` 解包，中心点算到屏幕外（如 `(1616, 1552)`），`WindowFromPoint` 恒返回 NULL。现新增 `_rect_center` 按边界求中心，并对命中窗口补充可见性过滤；
- **任务栏压住行情条后无任何抬升路径**：v4.8.3 同时给 `_reposition` 加了几何去抖（位置未变即 `return`），把附带的 `HWND_TOPMOST` 抬升也一并跳过。两处叠加后，任务栏重建 Z 序把行情条压到下面时再无代码将其抬回——桌面状态下行情条"消失"，全屏时任务栏隐藏、遮挡源消失反而能显示。现 `_keep_on_top` 改为：**未遮挡完全静默；被遮挡按 `_REASSERT_COOLDOWN_SEC`（0.5s）冷却重抢**——既保留 v4.8.3 消除 300ms 高频盲抢闪烁的收益，又保证遮挡源持续存在时最迟约 1 秒恢复一次显示；
- **辅助加固**：`_start_overlay` 重新嵌入时作废 `_last_rect` 几何缓存，强制重定位并抬升一次（覆盖 explorer 重启场景）；右键菜单弹出期间跳过 z-order 重抢，避免菜单被压住；`IsWindowVisible` 补齐 ctypes原型声明。

### 🧪 测试 (Tests)
- `test_market_bar.py` 新增 5 项回归用例：`_rect_center` 四边界解包（复现中心点算出屏幕的缺陷）、奇数跨度取整、`_rect_intersects` 相交/不相交/仅边线接触
- 实测脚本 `scripts/verify_taskbar_fix.py`：真实桌面上启动行情条 → 置顶窗口覆盖 → 断言 `_is_covered()` 判定正确且 **0.10s 恢复显示**、遮挡移除后正确复位、无遮挡 2s 完全静默（零 `SetWindowPos`）
- 相关测试子集 56 项通过（`test_market_bar`、`test_division_guards`、`test_qa_edge_cases`、`test_settings_pages_split`）；ruff check / format 通过

## [v4.8.3] - 2026-09-22

> 修复更新后桌面环境持续闪烁（全屏游戏内正常）：根因是程序以定时器高频抢占窗口 z-order，持续打断 DWM 桌面合成。本版将置顶维持从「定时盲抢」改为「按需重抢」，正常使用下不再发出任何无效 `SetWindowPos`。

### 🐛 修复 (Fixes)
- **任务栏行情条不再每 300ms 盲翻 z-order**：`_keep_on_top` 原先无条件执行 `NOTOPMOST→TOPMOST` 翻转（每秒 3 次，还带 `SWP_SHOWWINDOW`），等于持续打断 DWM 合成，导致整个桌面一闪一闪（独全屏游戏绕过 DWM 所以看不出）。现改为先用 `GetWindow(GW_HWNDFIRST)` + `WindowFromPoint` 做两个纯查询判断是否真的被遮挡：未遮挡完全静默；被遮挡时**同一遮挡期只重抢一次**（防抖），遮挡解除自动复位
- **主浮窗 `_ensure_topmost` 去掉 `SWP_FRAMECHANGED`**：该标志强制重建无边框半透明窗的整个帧并整帧重绘，旧实现在失焦/激活/每次行情刷新 resize 时都会触发。现已处于同层 Z 序顶端时直接返回（零原生调用），仅置顶位丢失或确实被压住时才调用 `SetWindowPos`
- **`moveEvent`/`resizeEvent` 不再重复抢置顶**：移动/缩放不改变 z-order，而行情每轮刷新都会触发 `resize`，是闪烁的高频触发源
- **任务栏行情条 2 秒重定位去抖**：`_reposition` 记录上次几何（`_last_rect`），位置未变化时跳过 `SetWindowPos`；`stop()` 时复位缓存

### 🧪 测试 (Tests)
- UI 相关测试子集 59 项全部通过（`test_main_window_shutdown`、`test_qa_shutdown_real`、`test_division_guards`、`test_market_bar`、`test_qa_edge_cases`、`test_settings_pages_split`）
- 全量门禁本地预跑通过：ruff check / ruff format --check / 725 passed, 11 skipped

## [v4.8.2] - 2026-09-24

> 测试覆盖率补充：填充空壳测试、添加异常路径测试、完善 safe_call 测试、添加有数据测试、网络异常测试、mock 替代 time.sleep、边界输入测试、事件总线场景补充。

### 🧪 测试 (Tests)
- **`test_di_container.py`**：填充 `test_factory_registration`（验证工厂只调用一次，返回缓存单例）和 `test_get_with_auto_creation`（自动创建已知类型）；新增 `test_get_unregistered_non_auto_type_raises`
- **`test_core_service.py`**：新增 3 个异常路径测试（fetcher 抛异常传播、空数据透传、部分失败混合结果）
- **`test_exception_handling.py`**：新增 4 个 safe_call 测试（正常返回透传、默认 None、自定义处理器、参数透传）
- **`test_stock_data_source.py`**：重写 setUp 使用真实 SQLite 文件数据库 + tearDown 恢复单例；新增 2 个有数据测试（搜索、按代码查询）
- **`test_fetcher.py`**：新增 2 个网络异常测试（HTTP 非200、请求超时）
- **`test_cache_manager.py`**：用 `unittest.mock.patch` 替换全部 `time.sleep`，消除测试中的真实等待
- **`test_symbol_resolver.py`**：新增 2 个边界输入测试（空字符串、无效代码）
- **`test_event_bus.py`**：新增 2 个场景（无订阅者发布、重复订阅同一 callback）

### 🔧 工程化 (Engineering)
- **`conftest.py`**：`sys.stderr.reconfigure` 从 `pytest_collection_modifyitems` 移入 `pytest_configure`，避免每个 test item 重复执行

## [v4.8.1] - 2026-09-22

> 项目全量代码审查后的精简优化：删除重复代码、统一散落逻辑、精简模块导出、提升运行时性能。**用户可见行为不变**。

### 🧹 代码清理 (Cleanup)
- **删除 3 个未使用的工具函数**：`handle_exception`、`_safe_bool_conversion`、`_safe_int_conversion`（`utils/helpers.py`），均为历史迁移残留，全项目无调用点
- **删除死代码 `format_stock_code` 包装器**（`data/stock/stocks.py`）：引用不存在的 `helpers.format_stock_code`，实际功能由 `StockCodeProcessor` 提供
- **删除未使用的全局实例**：`stock_processor`（`stock_data_processor.py`）和 `stock_data_validator`（`stock_data_validator.py`），均为静态方法类的冗余实例
- **修复 `stocks.py` 中的无效导入**：`from stock_monitor.utils.helpers import format_stock_code` 指向不存在的函数

### 🔄 逻辑统一 (Consolidation)
- **合并 `sh000001/sz000001` 名称映射逻辑**：删除 `StockDataProcessor._handle_special_stocks`（与 `StockDataValidator.handle_special_cases` 完全重复），处理器统一调用验证器中的映射方法
- **统一 `_get_recent_trade_dates`**：删除 `dark_trade_exporter.py` 中的重复实现，改为从 `dark_trade/utils.py` 导入

### 📦 模块精简 (Module Simplification)
- **`core/engine/__init__.py` 从 141 行精简至 46 行**：移除 50+ 个常量的 re-export（外部代码均通过子模块按需导入，包级别导出从未被使用）
- **`application.py` 移除正则样式表替换**：删除脆弱的 `re.sub(r"\* \{(.*?)\}", ...)` 逻辑，改为从 QSS 源文件（`main.qss`）中移除通配符字体规则，字体由 `QFont` 在 app 级别统一设置
- **`pyproject.toml` 更新 black target-version**：从 `['py37', 'py38', 'py39', 'py310', 'py311']` 更新为 `['py39', 'py310', 'py311']`，与 `requires-python >= 3.9` 保持一致

### ⚡ 性能优化 (Performance)
- **`_ensure_ta_active` 添加类级别缓存标志**：新增 `_ta_activation_attempted` 类变量，pandas-ta 激活尝试仅执行一次，后续调用只需一次 `hasattr` 检查即跳过全部逻辑
- **`calculate_intensity_score` 消除重复计算**：修复 `curr` 变量被计算两次的问题（先从原始 df 计算用于长度检查，copy 后又重新计算），合并为一次计算

## [v4.8.0] - 2026-09-20

> 本版本源于一次全量代码审查（107 文件 / 22,423 行），集中修复 P0 9 项、P1 14 项、P2 12 项缺陷，并完成设置对话框的结构拆分。**用户可见行为保持不变**（既有的文案不一致处亦原样保留），内部可靠性与安全能力显著增强。

### 🛡️ 安全加固 (Security)
- **日志敏感信息脱敏**：新增 `RedactionFilter`，按「字段名 + 分隔符必须含 `=`/`:`」规则自动脱敏，覆盖 `corpsecret`、`webhook`、`access_token`、`api_key`、`app_secret`、`authorization`、`cookie`、`sessionid` 等
  - 同时避免误脱：`cache key 已更新`、`secretary 提交`、`monkey patch`、`keychain` 等自然语言不再被误改
- **更新校验改为 fail-closed**：哈希校验异常 / 缺失 / 非 64 位十六进制一律拒绝，不再默认放行
  - 新增官方域名白名单（含端口校验），拒绝来自镜像站等非官方源的哈希文件
- **企微应用 Token 缓存键修正**：由 `corp_id` 改为 `(corp_id, secret)`，修复「修改 Secret 后仍沿用旧 Token，导致测试推送用错误凭证也报成功」

### 🐛 修复 (Fixes)
- 修复 SQLite 连接池跨线程共享同一连接的数据损坏风险：连接改为按线程归属，写操作统一走全局写锁
- 修复关闭主窗口后进程残留（僵尸进程）：关闭改为最小化到托盘，资源销毁统一由 `aboutToQuit` 触发
- 修复设置对话框中后台任务卡死：原生线程内 `QTimer.singleShot` 回调不执行导致 WaitCursor 无法恢复，全部改为 QThread + 信号
- 修复量化任务停止时误关闭全局连接池（`StockDatabase` 为单例）
- 修复复盘报告在 UI 线程同步执行导致界面假死，改为后台生成并通过 `daily_report_ready` 信号回传
- 修复 easyquotation 共享 `Session` 被线程池并发访问的问题，改为线程本地会话
- 修复 5 处潜在除零
- 修复日志 handler 清理时未关闭句柄导致的泄漏
- 修复 `dark_trade_exporter.py` 中 `return` 之后 121 行不可达死代码（宣称的 Excel 双 Sheet 功能实际不存在）

### 🧹 代码重构与质量提升 (Refactoring)
- **设置对话框 page 级拆分**：`settings_dialog.py` 由 1768 行降至 429 行
  - 新增 `settings_pages/{context, base, general, watchlist, display, quant}_page.py`、`settings_widgets.py`、`ui/workers/settings_workers.py`
  - 各页统一 `build` / `load` / `collect` / `restore` / `cleanup` 接口；新增 AST 防退化断言，已迁移方法不得回到外壳
- 企微推送 HTTP 逻辑收敛到 `NotifierService`，UI 层不再直接发起网络请求
- 7 个超长函数拆分，圈复杂度全部降至 15 以下

### 🧪 测试与工程化 (Testing & DevOps)
- CI 增加质量门禁：`ruff check` + `ruff format --check` + `pytest`（此前只打包不跑测试）
- 修复 `tests/test_market_bar.py` 导致 pytest 进程硬崩溃（exit 127）
- 清理 4 个引用已删除模块的失效测试
- 新增 16 个测试文件；全量 **587 passed / 10 skipped / 0 failed**
- 新增 Python 3.9 兼容性 AST 守卫（CI 运行 3.9，本地 3.13 会掩盖如「`staticmethod` 对象可调用」这类 3.10+ 行为）
  - 守卫自身在 3.9 下不可用已修复：原实现用 `ast.Match` 检测 match 语句，而该属性 3.10 才加入，
    在 3.9 上抛 `AttributeError` 导致守卫全线失败；改为 `getattr` 降级
  - 质量门禁在 `QT_QPA_PLATFORM=offscreen` 下运行：CI runner 无显示会话，Qt 走真实平台会让
    pytest-qt 在事件处理时段错误（exit 139）

### ⚠️ 升级提示 (Upgrade Notes)
- **请轮换企微凭据**：历史日志 `logs/stock_monitor.log` 中已明文残留 corpsecret 与 webhook key。脱敏只能阻止后续写入，已泄露的凭据需到企微后台重新生成

## [v4.7.4] - 2026-09-11

### ✨ 新功能 (Features)
- 任务栏行情条顶部新增全市场红绿盘比例条
  - 复用主界面市场状态条的红/灰/绿配色方案
  - 实时显示今日 A 股上涨/平盘/下跌占比，便于在任务栏中快速判断市场情绪
  - 与现有任务栏行情轮播和托盘降级逻辑兼容，Win10/Win11 均支持

### 💅 优化 (Improvements)
- 任务栏行情条与主窗口市场状态数据通过统一信号链同步，避免比例与行情状态出现脱节

## [v4.7.3] - 2026-09-11

### 🐛 修复 (Fixes)
- 修复上证指数显示平安银行股价数据的 bug
  - `MarketDataAdapter.quotes()` 对指数代码走腾讯实时行情 API，个股走 easyquotation，避免 `000001` 代码歧义
  - 增加 `_INDEX_SYMBOLS` 集合和 `_fetch_tencent_realtime()` / `_build_quote_row()` 方法
- 修复上证指数暗盘资金列显示平安银行数据的 bug
  - `DarkTradeService.get_dark_flow()` 增加指数代码排除逻辑，东方财富暗盘 API 不返回指数数据

## [v4.7.2] - 2026-09-10

### 🐛 修复 (Fixes)
- 修复 CI 构建流程：去除 mootdx 残留依赖和验证步骤，确保 GitHub Actions 能成功构建发布包
- v4.7.1 构建因 CI 问题被取消，v4.7.2 为包含修复的正式发布版本

## [v4.7.1] - 2026-09-10

### 🐛 修复 (Fixes)
- 修复 `MarketDataAdapter` 在 PyInstaller 打包后启动报错 `TypeError: unsupported operand type(s) for |`
  - 添加 `from __future__ import annotations` 避免 `pd.DataFrame | None` 在类定义时被运行时求值

## [v4.7.0] - 2026-09-10

### ✨ 新功能 (Features)
- **全面移除 mootdx 依赖**，新增 `MarketDataAdapter` 统一行情适配层
  - 实时行情：easyquotation（Sina 源），A股/港股均通过 TUN 稳定访问
  - 日/周/月K线：腾讯财经 API（`web.ifzq.gtimg.cn`）
  - 分钟K线（5/15/30/60min）：新浪财经 API（`money.finance.sina.com.cn`）
  - 暗盘资金数据：东方财富接口保留不变
- `MarketDataAdapter` 提供 mootdx 兼容接口（`bars`/`index`/`quotes`/`transaction`/`stocks`），对上层模块透明切换

### 🐛 修复 (Fixes)
- 修复 `stock_monitor.spec` 中 mootdx hidden imports 和数据收集逻辑的冗余代码
- 删除 `stock_monitor/hooks/hook-mootdx.py`

### 💅 优化 (Improvements)
- 从 `requirements.txt` 和 `pyproject.toml` 中移除 `mootdx>=0.1.7`，减少安装体积
- 保留 `mootdx_client` 向后兼容属性，平滑过渡

## [v4.6.3] - 2026-08-27

### 💅 优化 (Improvements)
- 任务栏行情条暗盘列按资金方向独立配色：流入红、流出绿（连续≥3天用深色），与主表格一致

## [v4.6.2] - 2026-08-27

### 💅 优化 (Improvements)
- 任务栏行情条改为固定列布局：名称/股价/涨跌幅/暗盘各占独立列，行与行按同一列宽对齐
  - 名称列左对齐，股价/涨跌幅/暗盘数字列右对齐，视觉更整齐

## [v4.6.1] - 2026-08-27

### ✨ 新功能 (Features)
- 任务栏行情条支持显示暗盘净流入数据（设置中新增"显示暗盘"开关，默认关闭）
  - 数值格式化为 `+X.X万` / `+X.X亿`，无有效暗盘数据时不占位显示

## [v4.6.0] - 2026-08-27

### ✨ 新功能 (Features)
- **任务栏内嵌行情条**：复刻 TrafficMonitor 思路，在系统任务栏通知区左侧显示滚动的自选股行情
  - Win11 采用 TOPMOST 悬浮层策略，Win10/更早采用 `SetParent` 内嵌
  - 支持每页股票数量、自动轮播间隔可配置，滚轮/点击手动翻页
  - 监听 explorer 重启（TaskbarCreated）自动重新嵌入，失败时降级到托盘行情面板
  - 右键菜单：显示主界面 / 设置 / 退出
- 新增托盘行情降级面板 `tray_quote_panel.py`

### 🐛 修复 (Fixes)
- 修复点击任务栏/托盘后行情条被 Win11 沉浸式合成层遮挡"消失"：新增 300ms 置顶维持定时器
- 修复关闭开始菜单后行情条需点击别处才恢复：置顶改为 `HWND_NOTOPMOST → HWND_TOPMOST` 强制刷新 z-order
- 修复"只有点到文字才切换页面"：透明窗口 alpha=0 像素点击穿透，绘制 alpha=1 底色使整窗可点击
- 修复自动轮播间隔修改后不生效：设置变更时重新调用 `configure()` 下发最新配置

## [v4.5.11] - 2026-07-14

### 🐛 修复 (Fixes)
- 修复 `settings_dialog.py` 导出暗盘交易时调用不存在的 `export_dark_trade_excel`，改为 `export_dark_trade_csv`
- 删除无调用方的死代码 `core/app_service.py`
- 修复 `SettingsViewModel` 缺少 `_container` 属性导致"测试量化推送"崩溃
- `ConfigManager.load_config/save_config` 加锁；`save_config` 由整表替换改为合并且保留已有关键字，避免保存时丢失其他配置键
- `ConfigKeys` 补充 `WECOM_CORPID/CORPSECRET/AGENTID`，消除 `config_center` 读取时的 `AttributeError`
- 移除危险的 `config_center.update()`（整表替换会清空未包含的键）
- 配置写入统一走 `config_center.set()`（加锁 + 发布 `CONFIG_CHANGED` 事件）；主窗口订阅 `CONFIG_CHANGED` 幂等刷新
- `settings_view_model.load_settings` 硬编码字符串键改为 `ConfigKeys` 常量；默认配置补齐 `auto_start/font_size/font_family/transparency/drag_sensitivity/auto_export_excel/auto_close_export`
- `DIContainer` 单例 `__new__` 加双检锁、容器读写加 `_access_lock`，消除并发竞态

## [v4.5.10] - 2026-07-14

### 🐛 修复 (Fixes)
- 修复 `MainWindowViewModel.check_and_update_database()` 中 `WorkerRunnable`（QRunnable）没有 `finished` 信号导致启动崩溃：时间戳改为提交任务时同步更新

## [v4.5.9] - 2026-07-14

### 🐛 修复 (Fixes)
- 修复 `MainWindowViewModel` 中 `_config_manager` 属性未定义导致启动时数据库更新检查崩溃：改用已初始化的 `_config_helper`

## [v4.5.8] - 2026-07-14

### 🐛 修复 (Fixes)
- 修复 v4.5.7 `NoElideDelegate.drawText` 调用时 `QRect` → `QRectF` 类型不匹配导致的渲染崩溃

## [v4.5.7] - 2026-07-14

### 🐛 修复 (Fixes)
- 修复 v4.5.6 引入的 `QScrollBarPolicy` 导入路径错误导致应用启动崩溃：`QtWidgets.QScrollBarPolicy` 应为 `QtCore.Qt.ScrollBarPolicy`

## [v4.5.6] - 2026-07-14

### 🐛 修复 (Fixes)
- 修复主窗口股票表格在列宽不足时文本被截断显示省略号 "..." 的问题：新增 `NoElideDelegate` 自定义委托，禁用 Qt 默认的文本省略行为，确保涨跌停封单等较长内容完整显示
- 优化列宽计算逻辑：每次数据更新后均重新计算列宽（仅布局变化时调整窗口尺寸），防止封单数字变大后列宽未同步导致内容被压缩
- 为所有列设置最小宽度（名称90px、价格60px、涨跌幅70px、封单70px、暗盘流80px），避免任何列被压缩到无法阅读

## [v4.5.5] - 2026-07-07

### ✨ 新功能 (New Features)
- 暗盘统计推送时自动同时导出Excel到 `analysis_reports/` 目录
- 设置界面新增"📈 导出暗盘Excel"按钮：手动触发导出筛选后的统计结果（3日净流入>0且5日流入天数>3）

## [v4.5.4] - 2026-07-07

### 🐛 修复 (Fixes)
- 修复 `NotifierService.dispatch_custom_message()` 企业应用推送成功后 `webhook_url` 未定义导致的 `UnboundLocalError`：现在企业应用推送成功后直接返回，不再尝试 Webhook 回退
- `DarkTradeExcelTask` 收盘调度现在同时导出两个文件：全市场暗盘数据 + 筛选后的统计结果（3日净流入>0且5日流入天数>3）

## [v4.5.3] - 2026-07-07

### 🐛 修复 (Fixes)
- 修复 `close_export_scheduler.py` 缺少 `from __future__ import annotations` 导致 Python 3.9 下 `str | None` 语法报错 `unsupported operand type(s) for |: 'type' and 'NoneType'`
- 修复 `DarkTradeExcelTask.execute()` 导入不存在的 `export_dark_trade_excel` 函数，改用 `export_dark_trade_csv`

## [v4.5.2] - 2026-07-07

### ✨ 新功能 (New Features)
- 暗盘统计新增 Excel 导出功能：筛选3日净流入>0 且 5日流入天数>3的股票，导出为 `.xlsx` 文件（3个工作表：筛选结果、全部自选股、全市场概览）
- CLI 新增 `--export` 参数：`python -m stock_monitor.services.dark_trade_stats --codes sh600519 --export`

### 🐛 修复 (Fixes)
- 修复暗盘统计推送消息中股票名称显示为代码的问题：`stock_names` 字典现在同时存储原始代码（如 `sh600519`）和清理后代码（如 `600519`），确保名称正确匹配
- 修复集成测试 `test_push_integration` 使用 `config_center.snapshot()` 替代 `config_center._manager.config`

## [v4.5.1] - 2026-07-07

### ✨ 改进 (Improvements)
- 重构 `close_export_scheduler` 为任务注册模式：3个子任务（暗盘Excel导出、自选股指标导出、暗盘统计推送）封装为独立类，可单独启用/禁用/触发
- `dark_trade_stats.py` 添加 CLI 入口：支持命令行直接运行 `python -m stock_monitor.services.dark_trade_stats --codes sh600519` 测试暗盘统计推送
- 设置界面添加"📊 测试暗盘统计推送"按钮：可立即计算并推送暗盘统计到企业微信
- 添加集成测试 `test_dark_trade_stats_integration.py`：验证真实数据计算 + mock推送

### 🐛 修复 (Fixes)
- 修复暗盘统计推送在收盘时未触发的问题：现在可通过按钮或 `scheduler.trigger_now(task_name="暗盘统计推送")` 单独触发

## [v4.5.0] - 2026-07-03

### ✨ 新功能 (New Features)
- 新增暗盘统计推送功能：收盘后（15:05-15:30）自动计算全市场和自选股暗盘资金流向统计，推送到企业微信
  - 全市场概览：近3日净流入股票数、近5日流入天数>3天股票数、合计净流入金额
  - 自选股明细：每只股票的3日净流入、5日流入天数、合计流入
  - 推送通过企业微信应用或Webhook通道发送

### 🐛 修复 (Fixes)
- 修复 `settings_dialog.py` 缺少 `QDoubleSpinBox` 和 `QSpinBox` 导入导致打开设置界面时 `NameError`

### 🧹 清理 (Cleanup)
- 清理重复技能：删除用户级与OpenCode级重复的16个技能目录
- 保留18个有效技能：AI编程辅助类8个、股票分析类4个、通用工具类4个、项目专用2个

## [v4.4.9] - 2026-06-18

### 🐛 修复 (Fixes)
- 修复 Python 3.9 兼容性：`quant_worker.py` 和 `wave_analyzer.py` 中的 `X | Y` 类型注解语法导致打包版闪退，添加 `from __future__ import annotations` 解决

## [v4.4.8] - 2026-06-18

### 🐛 修复 (Fixes)
- 修复 `StockDatabase` 缺少 `close()` 方法导致关闭时警告 `'StockDatabase' object has no attribute 'close'`
- `closeEvent` 增加关闭来源日志：记录是用户操作（点击X/Alt+F4）还是程序内部触发（代码调用close()），便于排查意外退出问题

## [v4.4.7] - 2026-06-15

### 🐛 修复 (Fixes)
- 波浪识别增加全局趋势检查：当高点明显降低（>8%）时，即使局部底比底高也判定为 B 浪反弹而非第3浪，避免"大顶后反弹被误判为牛市"
- 剩余空间计算改用实际收盘价（之前用最后一个摆动点价格，导致目标价低于当前价但剩余空间显示正值）
- 右侧价格栏增加碰撞检测：过滤距离过近的标签，只显示最重要的 Fibonacci 位（0.382/0.5/0.618）
- 右侧价格栏当前价标签加大（12px 粗体）
- 图表浪号标注简化：只显示价格，不标圈号，避免与 Elliott 波浪编号混淆

## [v4.4.6] - 2026-06-15

### 🎨 界面优化 (UI Improvements)
- 波浪图弹窗全面重设计：底部信息面板改为三列结构化卡片（当前浪位 / 近期走势 / 空间预估）
- 新增右侧价格栏（matplotlib 第二 axes）：当前价白色粗体、目标位黄色、阻力位红色、支撑位绿色
- Fibonacci 价位根据趋势方向自动分组：上涨趋势中上方标阻力、下方标支撑
- 近期走势卡片涨跌方向带红绿色区分
- 浪号标注精简为最近 4 个极值点，使用圈号（①②③④）
- Fibonacci 行按价格排序显示在卡片底部

## [v4.4.5] - 2026-06-15

### 🎯 优化 (Enhancements)
- 波浪分析增加时间/空间维度：每段浪显示持续天数和涨跌幅
- 新增剩余空间预估：基于 Elliott 波浪比例和 Fibonacci 延伸位，预估当前浪目标价和剩余空间
- 波浪图弹窗数据量从 100 根 K 线提升至 350 根（与 Excel 导出一致），提高识别准确度
- 波浪图弹窗底部信息面板显示历史波段和剩余空间
- Excel 导出增加 60 分钟线数据（sheet 名 `{code}_{name}_60m`）
- 新增波浪分析器单元测试（16 个测试用例）

## [v4.4.4] - 2026-06-15

### 🎯 优化 (Enhancements)
- 波浪分析识别算法改进：增加 Elliott 波浪三大铁律验证（浪3不最短、浪4不与浪1重叠、浪2不破浪1起点）
- 波浪输出文案全面重写：用通俗语言替代术语（如"主升浪"→"涨幅最大、速度最快的阶段"）
- 新增浪型状态说明（筑底/回踩/主升/休整/末期/反弹/加速下跌）
- 新增操作建议（持股/加仓/减仓/止损/观望等）
- 输出格式精简：去掉过多 emoji 和装饰线，信息密度更高

## [v4.4.3] - 2026-06-15

### 🐛 修复 (Fixes)
- 修复暗盘连续天数颜色加深首次有效后续失效：刷新时保留已有 consecutive_days，不再重置为 0
- 暗盘连续天数每 30 分钟自动重算（原来仅启动时计算一次）

## [v4.4.2] - 2026-06-15

### 🐛 修复 (Fixes)
- 修复 Python 3.9 兼容性：`X | None` 语法 → `Optional`（PyInstaller 构建环境）
- 修复 GitHub 更新检查：修复 `ghfast.top` 镜像失效，优化请求头和超时

## [v4.4.1] - 2026-06-15

### 🐛 修复 (Fixes)
- 修复 GitHub Actions workflow 触发路径：`version.py` → `pyproject.toml`

## [v4.4.0] - 2026-06-15

### 🏗️ 架构重构 (Architecture)
- **新增 EventBus**：线程安全发布/订阅事件总线，支持通配符、异常隔离
- **新增 ConfigCenter**：统一配置中心，替代分散的 `container.get(ConfigManager)` 调用
- **新增 StockAppService**：应用服务层，隔离 UI 与核心业务逻辑
- **新增 TwoLevelCache**：L1（内存 LRU）+ L2（SQLite）两级缓存抽象
- **新增统一重试机制**：基于 tenacity 的 `network_retry`/`safe_retry`，指数退避
- **新增健康检查**：启动时自检配置、数据库、网络、依赖、磁盘空间
- **新增结构化日志**：`Logger.info_ctx`/`warning_ctx`/`error_ctx` 支持上下文字段
- **版本管理统一**：`pyproject.toml` 为唯一版本来源

### 🧪 测试 (Tests)
- 新增 57 个单元测试（retry、event_bus、cache_manager、health_check、logging）
- 新增 6 个集成测试（事件→缓存联动、并发发布、L1→L2 回填）

### 🔄 迁移 (Migration)
- `quant_worker`、`main_window_view_model`、`settings_view_model`、`startup`、`stock_updater`、`close_export_scheduler` 迁移到 `ConfigCenter`
- `notifier.py` 自定义重试 → `tenacity network_retry`
- `application.py` 启动序列集成健康检查
- 关键操作添加结构化日志（refresh_worker、quant_worker、dark_trade_service、notifier）
- 移除死代码 `get_config_manager()`

### 🐛 修复 (Fixes)
- `_ensure_ta_active` 参数 `df` 改为可选（修复 scan_all_timeframes 调用报错）
- 暗盘列最小宽度 80px（修复文本截断）

## [v4.3.6] - 2026-06-12

### 🐛 修复 (Fixes)
- **[P0] 修复 main_window.py self.table 在构造完成前被访问**：将信号连接移至 `_try_load_session_cache` 之后，确保 UI 组件已初始化。
- **[P0] 修复 quant_worker.py start_worker RuntimeError**：添加 `isRunning()` 检查，防止重复启动线程。
- **[P1] 修复 BacktestEngine._save_cache 线程安全**：添加 `threading.Lock` 保护 `_cache` 字典的并发读写。
- **[P1] 修复 BaseWorker._is_running 线程安全**：添加 `threading.Lock` 保护 `_is_running` 标志。
- **[P1] 修复 _signals_history 读锁缺失**：`_merge_signals_for_symbol` 中读取历史记录时添加锁保护。
- **[P1] 修复 check_and_update_database 时间戳在成功前写入**：将时间戳写入移至 `worker.finished.connect()` 信号。
- **[P1] 修复 get_dark_trade_service 单例线程安全**：添加双重检查锁定模式。
- **[P1] 修复 get_close_export_scheduler 单例线程安全**：添加双重检查锁定模式。
- **[P1] 修复 NotifierService._token_cache 线程安全**：添加锁保护 token 缓存。
- **[P1] 修复 CloseExportScheduler trigger_now 竞态条件**：使用非阻塞锁防止重复触发。
- **[P2] 修复已弃用 PyQt6 API**：`event.pos()` → `event.position().toPoint()`，`event.globalPos()` → `event.globalPosition().toPoint()`。
- **[P2] 修复 market_worker 使用 MarketManager 单例**：改用 `market_manager` 单例实例。
- **[P2] 修复 dispatch_alert 绕过 token 缓存**：改用 `_get_app_token` 缓存。
- **[P2] 修复 dispatch_image 绕过共享会话**：改用共享 session。
- **[P2] 修复 double retry 机制**：移除重复的重试逻辑。
- **[P2] 修复 format_stock_code 返回无效格式**：对无效股票代码返回 `None`。
- **[P2] 修复 turnover 零值检查**：添加零值检查防止除零错误。
- **[P2] 修复 dark_trade consecutive days 仅流入**：支持双向（流入/流出）统计。
- **[P2] 修复 _fetch_history_and_update 锁持有时间过长**：在锁外构建新缓存。
- **[P2] 修复 _on_manual_export_excel 阻塞 UI**：改用 ExcelExportThread 后台线程。

### ⚡ 优化 (Optimization)
- **[清理] 移除死代码**：移除 `restore_default_style` 空方法及其调用、`dark_trade_exporter` 重复 freeze_panes。

## [v4.3.5] - 2026-06-12

### 🐛 修复 (Fixes)
- **[P0] 修复自适应阈值缓存失效**：`_market_cap_cache.put()` 改为 `.set()`，修复市值阈值永远无法缓存导致重复 API 调用。
- **[P0] 修复 dispatch_report 未定义变量**：app 通道成功后添加 `return True`，消除 `webhook_url` 未定义导致的 `UnboundLocalError`。
- **[P1] 修复 LRUCacheWithTTL 线程安全**：添加 `threading.Lock` 保护所有缓存操作，防止并发读写导致状态损坏。
- **[P1] 修复 _market_benchmark_cache 线程安全**：添加类级锁保护多线程并发访问大盘基准缓存。
- **[P1] 修复 StockDatabase 单例初始化竞态**：`__init__` 添加锁保护，防止并发初始化导致数据库重复初始化。
- **[P1] 修复 ConfigManager 单例线程安全**：`__new__` 和 `__init__` 添加类级锁，`get`/`set` 添加实例锁。
- **[P1] 修复 _signals_history 并发读取**：`_merge_signals_for_symbol` 中读取历史记录时添加锁保护。
- **[P1] 修复 matplotlib figure 内存泄漏**：WaveChartDialog 关闭时调用 `plt.close()` 释放资源。
- **[P1] 修复 update_table_signal 在连接前 emit**：将信号连接移至 `_try_load_session_cache` 之前。
- **[P1] 清理 IndicatorComputationOptimizer 死测试**：移除引用不存在类的测试代码。
- **[P2] 修复 DataFrame 变异副作用**：`calculate_intensity_score`、`calculate_comprehensive_indicators`、`check_macd_bullish_divergence` 改为在副本上操作。
- **[P2] 修复 NotifierService 线程安全**：`_get_session` 和 `_get_app_token` 添加锁保护。
- **[P2] 修复 clear_all_caches 遗漏 _market_cap_cache**：补全市值缓存清理。
- **[P2] 修复 fetch_bars 缓存命中检查**：使用实际行数而非请求偏移量判断缓存有效性。
- **[P2] 修复 dispatch_alert 绕过共享会话**：改用 `cls._get_session()` 统一 HTTP 连接池。
- **[P2] 修复配置文件非原子写入**：改为先写临时文件再 `os.replace()` 原子替换。
- **[P2] 修复 fetch_multiple 共享字典竞态**：添加 `threading.Lock` 保护并发写入。
- **[P2] 修复 clean_code 过度截断**：改为显式前缀移除而非 `lstrip`。
- **[P2] 修复设置保存重复验证**：移除 `_save_config_via_vm` 中的重复验证调用。

### ⚡ 优化 (Optimization)
- **[清理] 移除死代码**：删除 `_get_name_cache_file` 空方法、`on_activated` 不可达方法、`financial_filter.py` 冗余分支、`_ensure_ta_active` 不可达 return。

## [v4.3.4] - 2026-06-12

### 🐛 修复 (Fixes)
- **[线程] 修复 _on_test_app_clicked 主线程阻塞**：提取为 TestAppThread 后台线程执行 HTTP 请求，避免 UI 卡死。
- **[连接池] NotifierService 统一使用 requests.Session**：共享连接池复用，减少 TCP 握手开销。

### ⚡ 优化 (Optimization)
- **[UI] 移除 DraggableListWidget 重复拖拽配置**：`__init__` 和 `_setup_watchlist_ui` 中的 drag-drop 设置重复，删除后者。
- **[生命周期] 应用关闭时关闭数据库连接池**：MainWindow.closeEvent 中调用 viewModel.close_database()，确保 SQLite 连接正确释放。

## [v4.3.3] - 2026-06-12

### 🐛 修复 (Fixes)
- **[安全] 修复 SQL LIKE 注入漏洞**：添加 `_escape_like_pattern()` 函数转义 `%`、`_`、`\` 特殊字符。
- **[安全] 修复数据库连接池竞态条件**：添加双重检查锁定防止多线程复用同一连接。
- **[线程] 修复 QuantWorker 线程安全问题**：使用 `threading.Event` 替代 bool 标志，使用 `threading.Lock` 保护共享资源。
- **[线程] 修复 SQLite 跨线程访问**：在工作线程内创建数据库连接，避免跨线程使用。
- **[内存] 修复 `_signals_history` 内存泄漏**：限制每个符号最多保留 100 条历史记录。
- **[引擎] 修复 `self.logger` 不存在导致崩溃**：改为使用 `app_logger`。
- **[引擎] 修复 RSRS 计算中的死代码**：删除不可达的 `return 0.0, 0.0`。
- **[数据库] 修复 `log_quant_signal` 事务未回滚**：异常时添加回滚操作。
- **[数据库] 修复 `_insert_stocks_slow` N+1 查询**：改用 `INSERT OR REPLACE` 批量操作。
- **[缓存] 修复 `_get_adaptive_order_threshold` N+1 查询**：添加 24h TTL 缓存市值数据。
- **[日期] 修复日期验证不严谨**：使用 `calendar.monthrange()` 验证日期有效性。

### ⚡ 优化 (Optimization)
- **[架构] 删除 15 个兼容旧路径的转发文件**：统一所有导入路径到新的分层结构。
- **[架构] 清理 20 个测试文件的导入路径**：同步更新测试代码使用新路径。
- **[代码] 删除 settings_dialog.py 中的死代码**：移除未被调用的 `_setup_system_settings_ui` 方法。
- **[代码] 删除 settings_dialog.py 中的重复方法**：移除与 WatchListManager 重复的股票操作方法。
- **[代码] 提取硬编码值为常量**：新增 `INDEX_MIN_PRICE`、`TRADING_MINUTES_PER_DAY` 等常量。
- **[代码] 修复缓存目录路径**：使用 `get_config_dir()` 替代相对路径。
- **[清理] 删除根目录临时文件**：移除 5 个 scratch_*.py、2 个 test_*.py、3 个 draw_kline*.py。
- **[清理] 删除构建产物和缓存**：移除 build/、analysis_reports/、.coverage、.pytest_cache 等。

## [v4.3.2] - 2026-06-12

### 🐛 修复 (Fixes)
- **[打包] 修复 close_export_scheduler 模块在 PyInstaller 打包后找不到的问题**：
  - 将 `close_export_scheduler` 的 import 从顶层延迟到 `__init__` 方法内，避免 PyInstaller 分析阶段加载失败。

## [v4.3.1] - 2026-06-12

### 🐛 修复 (Fixes)
- **[打包] 修复 PyInstaller 无法找到 services 模块的问题**：
  - 添加 `stock_monitor/services/__init__.py`，使 services 成为合法 Python 包。
  - 在 `stock_monitor.spec` 中添加 `collect_submodules('stock_monitor.services')` 确保所有服务模块被打包。

## [v4.3.0] - 2026-06-12

### 🐛 修复 (Fixes)
- **[暗盘数据] 修复字段映射错误导致暗盘数据显示异常**：
  - 修正暗盘净流入字段从 field "8"（明盘+暗盘总和）改为 field "6"（纯暗盘净流入），与东方财富灰单页面数据一致。
  - 修复 `cache_updated` 信号未连接导致主界面暗盘数据始终显示 "--" 的问题。

### 🚀 新功能 (Features)
- **[暗盘数据] 连续流入/流出天数深色标识**：
  - 暗盘列新增连续流入/流出天数计算，连续≥3天流入显示深红(#CC0000)，连续≥3天流出显示深绿(#145a32)。
  - 启动时异步抓取前2天历史数据计算连续天数，不影响启动速度。
- **[暗盘数据] Excel导出三列资金数据**：
  - 暗盘净流入、明盘净流入、主力净流入合计三列，便于对比分析。

### ⚡ 优化 (Optimization)
- **[启动体验] 暗盘缓存随session自动保存/恢复**：
  - 利用现有session_cache机制，重启后立即显示上次暗盘数据，后台异步刷新。

## [v4.2.1] - 2026-06-01

### 🐛 修复 (Fixes)
- **[数据存储] 修复 K 线缓存污染导致历史导出数据缺失及指标计算失效问题**：
  - **问题根因**：主窗口实时价格刷新会以 `offset=3` 请求最近 3 天 K 线，由于缓存 Key 未区分数据长度，导致短周期数据覆盖了预热好的长周期（100天/350天）缓存。后续导出或技术指标扫描命中该 3 天缓存时返回了残缺的数据片。
  - **修复方案**：重构了 `QuantEngine.fetch_bars` 缓存机制，在 LRU 缓存中升级存储为 `(dataframe, offset)` 元组，并在读取缓存时验证缓存的行数及请求天数条件。若缓存数据长度不足则自动判定失效重新请求，从根源上彻底消除了导出数据只有 3 天的 Bug。

## [v4.2.0] - 2026-06-01

### 🚀 新功能 (Features)
- **[数据导出] 自选股历史数据与多维指标一键导出 Excel**：
  - 新增股票多 Sheet Excel 精细化导出脚本，支持一键拉取自选股历史 K 线并自动计算常用量化技术指标（价格均线、BOLL 轨道、MACD 动能、RSI 强弱、成交量能等）。
  - 支持多维度 Sheet 设计，包括“自选股技术面概览”（包含金叉/死叉/布林带支撑阻力智能识别与主力资金折算）、“自选股合并历史明细”以及各股票独立历史明细分页。
  - 支持全量 A 股实时行情获取与导出（包含涨跌幅降序排列等）。
  - 针对 Excel 单元格自适应宽度计算算法进行重构，模拟百分比、千分位、小数位格式的实际输出宽度，支持 CJK 中文双字节计算与 Emoji 渲染防 `####` 截断错误。
- **[系统设置] 导出控制与收盘自动报表生成**：
  - 在系统设置中集成“数据导出”管理页，提供一键手动导出功能与“收盘后自动执行数据导出”配置开关。
  - 与 `QuantWorker` 常驻工作流集成，在每日 15:00 收盘并获取到最终结算行情后，自动在后台完成报表渲染与更新，并提供主窗口状态栏进度反馈。

### ⚡ 优化 (Optimization)
- **[依赖更新] 补充 Numpy 显式依赖**：
  - 在 `pyproject.toml` 和 `requirements.txt` 中显式添加 `numpy>=1.20.0` 依赖，提高外部运行与模块导入的健壮性。

## [v4.1.0] - 2026-05-21

### 🚀 新功能 (Features)
- **[波浪图本地弹窗] 主子浪与斐波那契多选切换**：
  - 新增“显示子浪”和“显示斐波那契”选择框。默认只绘制大浪，勾选后使用 3% 阈值精细展现子浪与斐波那契回调价位线及文本说明。
  - 对底部状态栏信息框进行 Markdown 格式渲染，提升大图下方的指标文字可读性。
- **[预警推送] 企微自建应用通道 Webhook 自动兜底**：
  - 针对自建应用推送，新增对网络异常及 IP 白名单拦截（如 `60020` 错误）的捕获重试，自动无缝回退到配置好的 WeCom 群机器人 Webhook 渠道，确保实时消息与复盘报告推送不丢失。
- **[预警推送] 双级波浪多周期推演分析**：
  - 重构了复盘推送卡片，在文字推送中完美展现“第几主浪”、“第几子浪”，并新增时间周期、前一周期阶段以及预计下一周期的波浪走势推演。
- **[系统设置] 企微推送参数精准诊断**：
  - 在“测试应用”按钮功能中加入 IP 白名单诊断提示，如遇白名单错误，自动拉取公网 IP 并呈现清晰的企业微信后台白名单 IP 配置指南。

### ⚡ 优化 (Optimization)
- **[依赖更新] pyproject.toml 依赖补全**：
  - 补充了 `matplotlib`、`mplfinance`、`urllib3`、`certifi` 等新增库到 `pyproject.toml` 中的 `dependencies`，避免用户更新后由于缺少第三方库发生运行时报错。
- **[右键菜单] 简化主界面菜单项**：
  - 将右键选择菜单项缩短为简洁的“📈 波浪图”，清除冗长文字。

## [v4.0.4] - 2026-04-20

### 修复与优化 (Fixes & Improvements)
- **[置顶] 收敛主窗口置顶补偿逻辑**
  - 将置顶恢复逻辑收口到主窗口事件链，覆盖显示、状态变化、移动、缩放与原生消息场景。
  - 修复置顶偶发失效，以及启动阶段因置顶补偿状态未初始化导致的闪退问题。
- **[设置] 修复预览误保存与刷新间隔回退**
  - 字体与透明度预览改为仅作用于界面，不再在点击“取消”后误写入配置。
  - 修复刷新间隔 `1秒` 重启后错误回退为 `2秒` 的问题，统一采用数值解析与兼容读取。
- **[资金统计] 统一口径并提升首屏一致性**
  - 主力资金统计统一改为 `09:25` 起按分笔逐笔累计，仅展示累计净额。
  - 去除混入 AKShare 回补口径造成的同一时刻多实例结果漂移。
  - 首轮刷新改为同步完成量化资金计算，减少新开程序时首屏数值不一致。
- **[配置] 分离开发环境运行数据**
  - 开发环境配置目录迁移至用户本地目录，避免源码仓库持续产生运行态文件。
  - 新增旧配置与会话缓存的平滑迁移，兼容既有本地数据。
- **[启动项] 避免源码运行影响正式安装版**
  - 开发环境下跳过开机启动项写入与删除，避免误删正式版启动项。
- **[兼容性] 消除重复注册技术指标访问器告警**
  - 移除入口处对 `pandas_ta` 的重复预导入，避免 `DataFrame.ta` accessor 覆盖告警。
- **[工程整理] 清理运行噪音并优化忽略规则**
  - 优化 `.gitignore`，补充缓存、日志、数据库副产物与临时导出物过滤。
  - 迁移阶段性文档并清理重复测试与无用生成文件，仓库结构更精简。

## [v4.0.3] - 2026-04-10

### 🐛 修复 (Fixes)
- **[推送兼容] 解决个人微信链接无法点击的问题**：
  - **格式切换**：将企业应用通道的消息类型从 `markdown` 调整为 `text`（纯文本）。
  - **效果验证**：确保推送中的 HTTP/HTTPS 链接在个人微信客户端中能被原生识别并直接点击跳转。
  - **内容精简**：去除了不兼容的 Markdown 语法符号，保证在所有微信版本中显示清晰、无乱码。

## [v4.0.2] - 2026-04-10

### ⚡ 优化 (Optimization)
- **[推送逻辑] 增强防抖动与微信兼容性**：
  - **强度门槛过滤**：在 `QuantWorker` 中新增 `quant_min_push_score` 配置，拦截低分微弱信号，从源头减少无效推送。
  - **兼容性引导**：在企业微信 Markdown 消息末尾增加醒目的提示语，告知个人微信用户如何获得最佳查看体验。
  - **格式标准化**：统一使用 `markdown` 消息类型，确保 HTTP/HTTPS 链接在个人微信与企业微信中均能正常点击跳转。

## [v4.0.1] - 2026-04-10

### 🐛 修复 (Fixes)
- **[启动逻辑] 修复开发环境下开机启动路径解析错误**：
  - **问题根因**：原代码在开发环境中向上回溯目录层数错误（2层而非3层），导致快捷方式指向不存在的 `__main__.py`。
  - **修复方案**：修正路径推导逻辑为 `Path(__file__).resolve().parent.parent.parent`，准确定位到 `stock_monitor/` 项目根目录。
  - **入口优化**：优先查找 `main.py`，回退到 `__main__.py`，并构建完整的 `python解释器 + 脚本路径` 命令。
  - **安全校验**：增加删除快捷方式时的归属验证，通过读取目标路径关键词匹配，避免误删用户其他应用的快捷方式。
  - **日志增强**：区分 `[开发环境]` 与 `[生产环境]` 的执行路径，便于故障排查。

## [v4.0.0] - 2026-04-10

### 📝 规范与文档 (Documentation & Rules)
- **[DOCS] 全面中文本地化**：完成项目核心文档体系的中文化重构。
  - **规则文件中文化**：将 `.agents/rules/` 和 `.agents/skills/` 下的所有说明性文字转换为中文，保留关键技术术语英文原名。
  - **工作流规范化**：优化 `version-release.md`，增加触发器定义并清理冗余指令。
  - **命名规范统一**：将 `docs/` 目录下的技术文档重命名为直观易懂的中文文件名（如 `量化预警防抖动指南.md`）。
- **[STRUCTURE] 智能体配置中心收敛**：
  - 统一将所有开发守则、最佳实践与架构约束集中至 `.agents/rules/` 目录。
  - 创建 `project-structure-rules.md` 明确项目目录结构与文件命名约定。
  - 清理 `.lingma/` 目录下的过时文件，消除潜在的配置冲突。

## [v3.2.6] - 2026-04-10

### 🚀 核心功能增强 (Core Enhancements)
- **[量化推送] 智能防抖动与去重系统**：彻底解决量化信号频繁重复推送问题。
  - **信号冷却机制**：为每个股票代码和信号类型设置独立冷却时间窗口（默认 30 分钟）。
  - **状态变更检测**：只有当信号评分发生显著变化（默认 ≥ 2 分）时才重新推送，避免静默期刷屏。
  - **信号合并推送**：将同一股票在同一周期内触发的多个信号合并为一条精简消息，提升信息密度。
  - **配置化管理**：新增 `quant_alert_cooldown`、`quant_alert_score_threshold`、`quant_alert_merge_enabled` 三个可配置参数。
  - **持久化缓存**：自动保存信号状态至磁盘，应用重启后继续生效，避免重复告警。

### 🔧 技术优化 (Technical Improvements)
- **[推送内容] Alpha 指标详解与优化**：
  - **Alpha 定义**：个股相对于大盘的超额收益（Alpha = 个股涨跌幅 - 上证指数涨跌幅）。
  - **计算逻辑**：在 `QuantWorker._process_signals` 中实时计算，展示格式为 `(Alpha: +1.25%)`。
  - **基准缓存**：上证指数数据缓存 1 分钟，减少重复请求。
- **[推送内容] 价格显示优雅降级**：
  - **问题修复**：解决价格获取失败时显示 `0.00` 的问题。
  - **优化方案**：价格缺失时显示“价格待更新”而非 `+0.00%`，提升用户体验。
  - **影响范围**：`NotifierService.dispatch_alert` 和 `QuantWorker._merge_signals_for_symbol`。
- **[日志增强] 价格获取详细诊断**：
  - **空 DataFrame**：记录“网络超时/数据源异常”警告。
  - **数据不足**：记录“仅N条，无法计算涨跌幅”警告。
  - **异常分类**：区分 `KeyError`（列缺失）和通用异常，便于快速定位问题。
- **[Config] 扩展默认配置**：在 `config/manager.py` 中添加量化推送防抖动相关参数的默认值。
- **[Worker] 重构信号处理逻辑**：优化 `QuantWorker._process_signals` 方法，引入 `_should_push_signal`、`_update_signal_state`、`_merge_signals_for_symbol` 三个辅助方法，提升代码可读性和可维护性。
- **[Cache] 增强缓存格式兼容性**：支持新旧两种缓存格式自动迁移，确保升级平滑过渡。

### 📝 文档与规范 (Documentation)
- **[DOCS] 新增防抖动配置指南**：创建 `docs/quant-alert-deduplication-guide.md`，详细说明三大核心机制、配置调优建议及常见问题。
- **[DOCS] 推送内容深度分析**：创建 `docs/quant-alert-content-analysis.md`，详解 Alpha 指标含义、股价显示为 0 的原因及优化方案。
- **[TESTS] 新增单元测试**：
  - `tests/test_quant_alert_deduplication.py`：覆盖冷却机制、评分检测、信号合并、缓存持久化四大场景。
  - `tests/test_quant_alert_content.py`：验证 Alpha 计算、价格显示优化、日志增强等功能。

## [v3.2.5] - 2026-04-09

### 🎨 UI/UX 优化 (UI Improvements)
- **[UI] 强制直角无边框**：彻底修复 Windows 11 环境下主窗口显示圆角的问题。
  - 引入 `DwmSetWindowAttribute` API 调用，从系统底层禁用 DWM 圆角渲染。
  - 增加 `BypassWindowManagerHint` 标志位并配合延迟二次加固逻辑，消除启动闪烁。
  - 统一本地源码运行与打包后的视觉表现，确保“直角无边框”风格一致。
- **[UI] 动态列隐藏**：优化股票表格显示逻辑，当无累计资金（主动大单）数据时自动隐藏该列，避免界面出现空白列。

### 📝 规范与文档 (Documentation)
- **[RULES] 新增开发规范**：创建 `.agents/rules/ui-window-style-rules.md` 和 `version-update-rules.md`，明确 UI 样式实现标准及版本迭代流程。

## [v3.2.4] - 2026-04-07

### 🐛 修复 (Fixes)
- **[BUILD/CI] .gitignore 规则导致源码包缺失**：修复 `.gitignore` 中第37行 `cache/` 全局规则误匹配 `stock_monitor/core/cache/` 源码子包的严重问题。该规则最初在 v3.0.2 中为排除运行时缓存目录而添加，但由于使用了不带路径前缀的通配模式，导致后续重构创建的 `core/cache/` Python 包（含 `CacheWarmer`、`PerformanceMonitor` 等核心类）从未被推送至 GitHub 远端仓库。修正为 `/cache/`（仅匹配根目录）并添加 `!stock_monitor/core/cache/` 显式排除规则，从根源上消除了 PyInstaller 打包后 `ModuleNotFoundError: No module named 'stock_monitor.core.cache'` 的反复发作。

## [v3.2.3] - 2026-04-07

### 🐛 修复 (Fixes)
- **[BUILD/CI] PyInstaller 分析器根路径修正**：彻底排除了 PyInstaller 默认相对路径导致无法精准识别 `stock_monitor` 自定义命名空间的缺陷。通过在 `stock_monitor.spec` 中植入 `pathex=[os.path.abspath('.')]` 强制映射模块树，使依赖搜集图谱重归正确，彻底消灭了打包应用时遗漏核心包文件的 `ModuleNotFoundError`。
- **[FIX] 模块重构引入错误修复**：修正了 `stock_monitor.core.resolvers.__init__.py` 中废弃的 `MootdxRegistry` 名称导出错误，更新为了正确的 `MootdxNameRegistry`，阻止了 `collect_submodules` 分析全链路时由于导入错误而发生的断崖式忽略。

## [v3.2.2] - 2026-04-07

### 🐛 修复 (Fixes)
- **[BUILD/CI] PyInstaller 模块打包修复**：修复由于 `stock_monitor.core` 重构导致的隐式动态包（如 `cache`, `engine` 等）无法被 PyInstaller 打包分析器识别的问题，通过在 `stock_monitor.spec` 中显式添加 `collect_submodules` 指令强制执行隐藏依赖收集，彻底解决量化监控模块在打包冻结环境下的 `ModuleNotFoundError: No module named 'stock_monitor.core.cache'` 严重报错。

## v3.2.1 (2026-04-07)
- **[UI] 自选股拖拽修复**：修复了设置界面中将 `QListView.Movement` 设为 `Static` 导致自选股列表无法拖拽的缺陷，更改为 `Snap` 模式以兼容网格对齐和拖拽排序。
- **[FIX] 依赖路径纠偏**：修复了 `StockManager` 等核心模块因相对导入路径不规范引发的运行时定位异常。
- **[FIX] 测试沙盒隔离**：补全了 `market_manager` 与 `symbol_resolver` 兼容层对象的缺失倒出，修复了因旧版本类定义残余（如 `LRUCacheWithTTL` 缺失 `clear` 方法）诱发的全范围 Mock 断言崩溃问题，测试覆盖重新达到了 100% 通过率。
- **[OPTIMIZE] 冗余逻辑拔除**：将 `QuantWorker` 中的 `perform_scan` 下放委派执行，清理了大量重复的遗留代码；瘦身了由于模块迭代重组遗留下的一千多行无效的旧 `quant_engine.py` 桩点文件。

## v3.2.0 (2026-04-03)
- **[UI] 设置界面布局优化**：自选股管理标签页采用左右对称布局（50%:50%），视觉更加平衡美观。
- **[UI] 列表居中显示**：右侧自选股列表改为垂直列表形式，股票名称在每行中居中对齐，提升阅读体验。
- **[FIX] 修复导入错误**：修正设置对话框中缺失的 `QListView` 和 `QtCore` 导入，确保程序稳定运行。
- **[FIX] 日期数据清洗**：优化 mootdx 日期数据验证逻辑，提前过滤无效日期（如 "2634-73-54"），提升数据质量。
- **[FIX] 企业微信 URL 验证**：兼容两种 Webhook URL 格式（`/cgi-bin/` 和 `/cgi/`），修复设置保存失败问题。
- **[FIX] 对话框关闭事件**：优化 QTimer 清理逻辑，避免 C++ 对象删除后访问导致的运行时错误。

## v3.1.1 (2026-04-02)
- **[MARKET] 修复竞价统计异常**：在全市场统计中增加了对价格为 0 的异常过滤，修复了集合竞价期间因无成交导致的“全盘大跌”误报问题。
- **[UI] 优化指标切换时机**：根据用户反馈，将“竞价强度”展示时间从 09:35 提前至 09:30，实现开盘即刻切换至实时大单追踪。
- **[QUANT] 稳定性增强**：使用带市场前缀的代码获取竞价数据，消除品种歧义，并增加了详细的竞价抓取日志。
- **[DEPS] 兼容性改进**：优化了 `pandas-ta` 导入逻辑，确保在不同版本的指标库环境下程序均能稳定运行。

## v3.1.0 (2026-04-01)
- **[QUANT] 集合竞价抢筹监控**：新增 09:15-09:25 集合竞价实时分析逻辑。
- **[QUANT] 强度因子计算**：引入“竞价强度”指标（今日竞价额 / 5日均量），支持识别早盘异动。
- **[QUANT] 均量自动分析**：自动抓取并计算近 5 个交易日的分钟级均量作为对比基准。
- **[UI] 动态指标切换**：09:15-09:35 时段，“主动大单”列自动切换为“竞价强度/金额”展示。
- **[UI] 视觉分级预警**：针对高强度抢筹信号实现紫色、红色颗粒度高亮。
- **[DATA] 盘后回溯支持**：增强数据引擎，即便在盘后启动也能准确还原今晨竞价表现。

## v3.0.24 (2026-04-01)
- **[BUILD/CI] 依赖热切换**：由于 `pandas-ta` 0.4.x 强制要求 Python >= 3.12 导致构建阻断，现已全局切换至 **`pandas-ta-classic`**，确保在 Python 3.9 环境下的库安装与 `.ta` 访问器功能完全正常。
- **[BUILD/CI] 修正版本号**：修正了 `requirements.txt` 中 `pandas==2.3.3`、`PyQt6==6.10.1` 和 `pytz>=2026.1` 等不存在的版本号。
- **[BUILD/SPEC] 注入元数据**：动态适配了 `pandas-ta-classic` 的元数据物理注入与收集，确保打包后指标库能正确工作。
- **[RUNTIME] 路径补丁升级**：`QuantEngine` 同步支持 `classic` 版的运行时手动注册与自愈。

## v3.0.23 (2026-04-01)
- **[BUILD]** 采用物理路径注入 (Physical Injection) 策略强行包含 `pandas-ta`，彻底解决 GitHub Actions 环境下的 `ModuleNotFoundError`。
- **[FLOW]** 重构大单统计深度：取消 50,000 笔硬上限，回溯至当日开盘 (09:25)，确保工业富联等超大盘股的统计准确性。
- **[ENGINE]** 修正集合竞价统计起点：统一从 09:25 最终撮合成交笔开始计算，过滤 09:15-09:24 的无效申报数据。
- **[UI]** 规范化资金流向单位：移除误导性的 "K" 后缀，改用标准的中文金融计数（万/亿），解决“3.8亿”与“27.4K”的量级混淆。

## v3.0.22 (2026-04-01)
- **[CRITICAL]** 修正资金流向统计口径：从“30秒窗口净流向”切换为“昨日收盘至今的全天大单累计净流向”，确保与同花顺等主流软件对齐。
- **[ENGINE]** 修复增量大单统计中的“指纹重复计数”漏洞，提高超大盘股（如工业富联）资金核算的精准度。
- **[REFAC]** 移除冗余的 `buy_deltas` 和 `sell_deltas` 缓冲区，优化内存开销。

## [v3.0.21] - 2026-04-01

### 🚨 紧急修复 (Critical Fixes)
- **[CRITICAL]** 补全 `scipy` 及其子模块（signal, stats, special, optimize）的隐式隐藏导入。这是 `pandas-ta` 计算核心指标（如 MACD, Bollinger Bands）的必备依赖。
- **[ENGINE]** 还原 `QuantEngine.scan_all_timeframes` 循环入口处的自愈检测。
- **[DEBUG]** 增强 `_ensure_ta_active` 的探测颗粒度并集成 Traceback 日志，增强打包环境下的故障排查能力。

## [v3.0.20] - 2026-04-01

### 🚨 紧急修复 (Critical Fixes)
- **[CRITICAL]** 引入 PyInstaller Hook 机制，彻底解决 `pandas-ta` 在二进制环境下的模块缺失问题。
- **[ENGINE]** 在 `stock_monitor.spec` 中显式硬编码隐藏导入列表，确保技术指标全量打包。
- **[CLEAN]** 移除 `QuantEngine` 中不稳定的运行时 `sys.path` 注入代码，恢复标准 Python 包加载流程。

## [v3.0.19] - 2026-04-01

### 🚨 紧急修复 (Critical Fixes)
- **搜索路径强力注入 (Search Path Reinforcement)**：实现运行时自动探测 `_internal` 核心依赖目录并注入 `sys.path`。彻底解决打包环境下由于路径混淆导致的 `ModuleNotFoundError`。
- **资源结构对齐**：优化 Spec 文件中 `pandas_ta` 的目录导出层级。

## [v3.0.18] - 2026-04-01

### ✨ 增强 (Features)
- **访问器自愈系统**：在 `QuantEngine` 扫描前增加属性检测，若发现 `pandas-ta` 扩展失效，将尝试通过运行时重新注册。
- **打包加固**：在 Spec 文件中显式追加 `pandas.api.extensions` 隐藏导入，确保核心扩展接口不被裁剪。

## [v3.0.17] - 2026-04-01

### 🚨 紧急修复 (Critical Fixes)
- **启动崩溃防护**：将 `pandas-ta` 导入改为安全模式，防止在某些打包环境下因模块缺失导致应用无法启动。
- **强力物理打包**：在 Spec 文件中引入物理路径探测，强制将指标库源码复制到发布包中。

## [v3.0.16] - 2026-04-01

### 🐛 修复 (Fixes)
- **打包环境增强**：显式导入 `pandas-ta` 以解决打包后 `DataFrame` 缺失 `.ta` 属性的问题。
- **分析引擎加固**：在 `QuantEngine` 层增加 `ta` 挂载验证，确保扫描逻辑在独立运行时环境下的稳定性。

## [v3.0.15] - 2026-04-01

### 🚀 架构重构 (Major Refactoring)
- **全新 A-股符号解析引擎 (`SymbolResolver`)**:
  - 建立标准化的符号映射体系，一劳永逸解决了上证指数 (`sh000001`) 与个股代码冲突的历史遗留问题。
  - 引入 `SymbolType` 元数据驱动，实现指数、个股等不同类型标的的自动化配置管理。
- **协议自适应数据抓取 (`Protocol Adaptation`)**:
  - 针对指数类别自动切换至专用的 `client.index` 协议，彻底修复了通用接口在解析指数二进制数据时产生的“日期乱码（如 6861-74-05）”导致 K 线加载失败的 Bug。
- **数据契约验证器 (`DataContractValidator`)**:
  - 在 `QuantEngine` 核心链路集成价格/格式校验管道，能够智能识别并拦截由于代码冲突或接口异常产生的脏数据（如：确保指数点位始终处于合理基准范围内）。

### 🔧 优化 (Optimization)
- **名称注册表归一化**: 优化了 `MootdxNameRegistry`，支持通过解析后的影子代码查找名称，确保 UI 显示的名称与底层数据源保持绝对一致。
- **扫码流程鲁棒性增强**: `QuantWorker` 现在能更好地处理解析后的元数据，提升了自动复盘报告的生成成功率。

## [v3.0.14] - 2026-04-01

### 🐛 修复 (Fixes)
- **修复 mootdx 同步标准流异常**：
  - 解决在 PyInstaller 窗口模式下由于 `sys.stdout/stderr` 为 `None` 导致的 `'NoneType' object has no attribute 'write'` 错误
  - 在同步期间将标准流临时重定向至内存缓冲区，确保第三方库输出不中断程序执行
- **优化静默更新进程管理**：
  - 增强 `update.bat` 脚本，引入 10 秒超时等待机制，并增加 `taskkill` 强制终止逻辑
  - 解决升级时由于旧进程清理不彻底导致的文件被占用方案失效问题
  - 优化 VBS/BAT 启动衔接，确保更新流程更可靠

## [v3.0.13] - 2026-04-01

### 🐛 修复 (Fixes)
- **增强 mootdx client 初始化调试信息**：
  - 在 `mootdx_client` property 中添加返回值验证，检测 `Quotes.factory()` 是否返回 None
  - 添加完整的错误堆栈跟踪（使用 `traceback.format_exc()`）
  - 记录详细的初始化步骤日志

### 🔧 优化 (Optimization)
- **sync_mootdx_names 详细调试模式**：
  - 当 client 为 None 时输出 parent 引用信息
  - 记录每次 API 调用的参数和返回值
  - 添加 DataFrame 行数统计，便于定位数据问题
  - 异常处理中包含完整堆栈信息

### 📝 说明
- 这些调试信息将帮助定位 GitHub Actions 打包环境中 mootdx 初始化失败的根本原因
- 下一次构建将输出详细的错误堆栈，便于快速解决问题

## [v3.0.12] - 2026-04-01

### 🐛 修复 (Fixes)
- **GitHub Actions 打包环境一致性修复**：
  - 将 GitHub Actions Python 版本从 3.11 改为 **3.9**，与本地开发环境保持一致
  - 修复 spec 文件中 hooks 目录路径检测逻辑，支持多种运行环境
  - 添加构建前目录结构检查，确保 hooks 目录存在
  - 增强调试日志输出，便于排查打包问题

### 🔧 优化 (Optimization)
- **spec 文件路径检测改进**：
  - 使用多路径尝试策略（GitHub Actions 环境 → 开发环境 → 打包后环境）
  - 优先使用 `os.getcwd()` 获取项目根目录
  - 避免使用 `__file__` 变量（在 spec 执行时可能未定义）
  - 更清晰的路径查找逻辑和错误提示

## [v3.0.11] - 2026-04-01

### 🐛 修复 (Fixes)
- **全面保护日志调用防止更新卡死**：
  - 创建 `safe_log_info`、`safe_log_warning`、`safe_log_error` 三个安全日志辅助函数
  - 所有日志调用都通过安全函数进行，防止日志系统关闭导致异常
  - 安全函数内部使用 `try-except Exception` 捕获所有异常
  - 当日志系统不可用时自动降级到 `print` 输出

### 🔧 优化 (Optimization)
- **日志系统容错架构改进**：
  - 将日志异常处理逻辑抽取为独立函数，避免重复代码
  - 确保即使日志系统完全失效，程序也能正常运行
  - 解决了更新过程中因日志问题导致的卡死现象

## [v3.0.10] - 2026-04-01

### 🐛 修复 (Fixes)
- **异常类型捕获错误修复**：
  - 将 `app_logger.error()` 的异常捕获从 `(ValueError, AttributeError)` 改为 `Exception`
  - `'NoneType' object has no attribute 'write'` 实际是 `TypeError`，不是 ValueError 或 AttributeError
  - 确保所有日志系统异常都能被正确捕获并降级到 `print` 输出

### 🔧 优化 (Optimization)
- **日志容错增强**：
  - 统一使用 `except Exception` 捕获所有可能的日志异常
  - 防止因异常类型不匹配导致的错误泄露

## [v3.0.9] - 2026-03-31

### 🐛 修复 (Fixes)
- **sync_mootdx_names 错误处理增强**：
  - 在 `_save_name_cache()` 中添加日志系统关闭时的兜底输出
  - `sync_mootdx_names()` 增加数据有效性检查，避免保存空数据
  - 改进错误消息格式，便于调试

### 🔧 优化 (Optimization)
- **日志系统容错**：
  - 所有调用 `app_logger` 的地方都添加了 `try-except` 保护
  - 当日志系统关闭时自动降级到 `print` 输出
  - 防止因日志系统问题导致主功能异常

## [v3.0.8] - 2026-03-31

### 🐛 修复 (Fixes)
- **mootdx client 延迟初始化完整实现**：
  - 修改 `MootdxNameRegistry` 支持 `parent` 引用，可以访问父对象的延迟初始化 property
  - 添加 `_get_mootdx_client()` 方法，通过父对象触发延迟初始化
  - `sync_mootdx_names()` 现在使用 `_get_mootdx_client()` 获取 client，确保能触发初始化
  - 移除了 `resolve_missing()` 中的 client 检查，让 `sync_mootdx_names()` 内部处理

### 🔧 优化 (Optimization)
- **名称同步机制改进**：
  - `MootdxNameRegistry` 不再依赖构造函数传入的 client，而是通过 parent 引用动态获取
  - 确保了即使初始化时传入 None，也能在需要时正确触发 mootdx client 初始化
  - 主界面股票名称显示问题得到彻底解决

## [v3.0.7] - 2026-03-31

### 🐛 修复 (Fixes)
- **mootdx client 延迟初始化修复**：
  - 将 mootdx client 的初始化从 `__init__` 移至 `@property` 延迟加载
  - 解决了打包后 mootdx client 初始化失败返回 None 的问题
  - 现在 mootdx client 只在第一次访问时才创建，避免了打包环境中的路径问题
  - 初始化成功后自动更新 `name_registry` 的 client 引用
  - 添加了详细的日志记录初始化的成功/失败状态

### 🔧 优化 (Optimization)
- **打包环境兼容性提升**：
  - 延迟初始化策略使得打包后的 exe 和源代码运行行为一致
  - 避免了 PyInstaller 打包时对 mootdx 的动态导入和 C 扩展的依赖问题
  - 主界面现在可以正常显示股票名称

## [v3.0.6] - 2026-03-31

### 🐛 修复 (Fixes)
- **PyInstaller 打包流程全面修复**：
  - 修复了 spec 文件语法错误（`import os` 语句粘连问题）
  - 修复了 spec 文件中 `__file__` 未定义错误，改用 `sys.frozen` 检测运行环境
  - 为 `akshare` 和 `mootdx` 创建了专用的 PyInstaller hook 文件
  - 在 GitHub Actions 中强制重新安装 `akshare` 和 `mootdx` 确保路径可访问
  - 添加了完整的依赖收集逻辑，包括所有子模块和数据文件

- **mootdx 名称同步容错增强**：
  - 当 `mootdx_client` 未初始化时优雅降级，不再抛出 `'NoneType' object has no attribute 'write'` 错误
  - 添加了日志系统关闭时的兜底输出机制（使用 `print`）
  - `resolve_missing` 方法增加 client 可用性检查

- **设置对话框参数类型错误修复**：
  - 修复了点击添加按钮时 `'bool' object has no attribute 'text'` 错误
  - `add_stock_from_search` 方法现在兼容两种调用方式：
    - 双击搜索结果（传递 `QListWidgetItem` 对象）
    - 点击添加按钮（传递 `bool` 值）
  - 添加了类型检查和异常捕获，提升用户体验

### 🔧 优化 (Optimization)
- **GitHub Actions 工作流改进**：
  - 添加了 mootdx 安装验证步骤
  - 调整了构建前清理步骤
  - 增强了日志输出便于调试

### 📝 文档 (Documentation)
- 创建了详细的 `PACKAGING_FIX.md` 文档，记录了所有 PyInstaller 打包问题的分析和解决方案

## [v3.0.5] - 2026-03-31

### 🐛 修复 (Fixes)
- **依赖强行打包 (`akshare`)**: 移除了 PyInstaller spec 中 `collect_all` 的静默异常捕获，并添加了基于 `os.path` 直接复制整个源目录至 `datas` 队列及强制添加至 `hiddenimports` 的硬保护机制。彻底消灭在受限 CI 环境下由 C 扩展失败引发的残缺打包与运行期 `ModuleNotFoundError`。

## [v3.0.4] - 2026-03-31

### 🚀 优化 (Performance)
- **打包流程重构**: 引入了 `stock_monitor.spec` 规格文件，取代了冗长的命令行参数，使构建过程更易于维护和本地复现。
- **依赖预导入**: 在 `main.py` 显式预导入 `akshare` 等核心库，解决了 PyInstaller 静态分析遗漏顶层模块的问题。

## [v3.0.3] - 2026-03-31

### 🐛 修复 (Fixes)
- **强化依赖打包**: 增加了对 `akshare` 的 `hidden-import` 指令，彻底解决打包后无法识别顶层包导入的问题。

## [v3.0.2] - 2026-03-31

### 🐛 修复 (Fixes)
- **依赖缺失修复**: 修复了由于 `akshare` 库未包含在依赖中导致的 `ModuleNotFoundError`。
- **构建配置优化**: 更新 PyInstaller 配置，确保 `akshare` 元数据及其子依赖正确包含在发布包中。

### 🚿 维护 (Maintenance)
- **Git 仓库清理**: 彻底从 Git 历史中排除了运行时生成的缓存和数据文件夹（`cache/`, `.stock_monitor/`）。

## [v3.0.1] - 2026-03-31

### 🐛 修复 (Fixes)
- **打包导入修复**: 修复了由于 `pandas` 2.x 无法在 PyInstaller 环境下识别 `pytz` 版本导致的启动崩溃问题。
  - 在打包配置中引入了 `--collect-all pytz` 强制收集元数据。
  - 显式在 `requirements.txt` 中添加了 `pytz` 依赖。

## [v3.0.0] - 2026-03-31

### 🚀 核心功能 (Core Features) - 量化监控 2.0
- **全链路量化引擎 (`QuantEngine`)**:
  - 集成 `pandas_ta` 提供工业级技术指标计算（MACD、OBV 等）
  - 引入 **Alpha 超额倍率** 计算，精准衡量个股相对大盘的超额表现
  - 智能化财务审计系统，自动识别并标记高风险财报特征
- **深度行情接入 (`mootdx`)**:
  - 切换至底层行情接口，支持更快速的批量数据更新及全市场股票名称自动同步
- **回测统计系统 (`BacktestEngine`)**:
  - 基于历史数据的综合评分胜率统计，为每一份预警提供实战概率参考
- **智能预警与推送 (`QuantWorker`)**:
  - 增强型触发逻辑：支持“高分主动捕捉”，即便无形态也会因综合评分达标而触发
  - 信息密度升级：推送内容整合了实时轨迹、Alpha 收益、财务风险及历史胜率

### ⚡ 优化 (Optimization)
- **生产构建流程增强**: 解决 `pandas_ta` 在 PyInstaller 环境下的插件加载问题，确保 EXE 环境稳定性
- **依赖管理升级**: 在打包配置中引入 `--collect-all` 策略，完美适配动态库依赖

## [v2.10.7] - 2026-03-17

### ⚡ 优化 (Optimization)
- **窗口置顶功能深度强化**: 彻底解决在高频窗口切换或特定系统事件下置顶失效的问题
  - **原生消息拦截**: 引入 Windows 底层消息监听机制（`nativeEvent`），在窗口层级即将变动时捕获 `WM_WINDOWPOSCHANGING` 事件并强制纠正
  - **智能菜单避让**: 新增活跃菜单检测逻辑，当检测到右键菜单等弹出窗口时自动暂停置顶纠正，确保用户交互不被干扰
  - **全方位维护**: 将置顶检查频率从 5.0s 提高至 1.0s，并在窗口移动、缩放、应用激活等全生命周期节点同步确立置顶状态

## [v2.10.6] - 2026-03-10

### 🐛 修复 (Fixes)
- **收盘数据获取时机优化**: 修复15:00收盘后获取的行情数据可能不是最终收盘价的问题
  - 根因：闭市检测后立即获取数据（15:00:00），此时数据源可能尚未更新收盘集合竞价的最终价格
  - 采用「延迟 + 多次获取」策略：闭市后先等待5秒，再间隔5秒获取3次，确保拿到最终收盘价
  - 全程支持安全中断，程序关闭时不会卡住

### ⚡ 优化 (Optimization)
- **应用更新下载优化**: 全面改进更新包下载体验
  - 优先使用镜像源（ghfast.top）下载，原始 GitHub 地址作为回退，大幅提升国内下载速度
  - 添加双超时配置（连接15秒 + 读取30秒），防止下载过程卡死
  - 支持断点续传，下载中断后自动从已下载位置继续，每个源最多重试3次
  - 哈希校验文件同样使用镜像优先策略

## [v2.10.4] - 2026-03-10

### ⚡ 优化 (Optimization)
- **窗口置顶稳定性增强**: 组合双策略彻底解决窗口置顶频繁失效的问题
  - 新增 `changeEvent` 监听：窗口失去焦点时延迟 100ms 自动通过 Win32 API 重新置顶，即时响应
  - 新增定时器兜底：每 5 秒周期性调用 `SetWindowPos(HWND_TOPMOST)` 检查并恢复置顶状态，覆盖 `changeEvent` 无法感知的边界场景（如被其他 TOPMOST 窗口覆盖）

## [v2.10.3] - 2026-03-03

### 🐛 修复 (Fixes)
- **跌停涨跌幅显示截断修复**: 修复跌停股票涨跌幅显示为 "-10.0..." 被截断的问题
  - 根因：列宽仅在行数/封单列变化时重新计算，涨跌幅文本从短值变长值时列宽未更新
  - 修改 `stock_table.py`，每次数据更新后都重新计算列宽，确保内容始终完整显示

## [v2.10.2] - 2026-03-02

### 🐛 修复 (Fixes)
- **下午收盘后个股数据不更新修复**: 修复了下午15:00收盘后不获取收盘数据，需手动保存配置才触发更新的问题
  - 根因：`_closing_data_fetched` 标志在中午休市时已被设为True，下午收盘后不再获取
  - 新增开市→闭市状态转换检测，每次闭市（中午/下午）都会各获取一次最新数据

## [v2.10.1] - 2026-02-27

### 🐛 修复 (Fixes)
- **收盘行情数据丢失修复**: 修复了14:57集合竞价后不再获取行情数据，导致3:00收盘价丢失的问题
  - 新增闭市后自动获取一次收盘数据的机制，确保收盘价被正确记录
  - 获取成功后用最新数据覆盖本地并更新界面，然后才进入闭市休眠
  - 每日自动重置获取标记，次日正常运行

## [v2.10.0] - 2026-02-26

### 🚀 架构重构与性能起飞 (Refactoring & Performance Optimization)
- **极致并发获取**: 在 `StockDataFetcher` 中引入常驻 `ThreadPoolExecutor` 替换此前的串行和生命周期短暂的线程池请求，A 股与港股全线开启多线程并取。网络极限吞吐与渲染刷新率大幅增强。
- **模块职责细分**: 把复杂的 `updater` 拆分为多重责任解耦的下属实例，使得程序的安装与下载逻辑不再侵入其余无关业务面，向更轻薄易懂的方向进化。
- **UI 彻底符合最佳实践**: `SettingsDialog` 被进行了逐字扫描级别的界面像素优化清理、并将原本强阻塞的回调更新挪到了真正的高性能挂载点。

### 🧪 自动化与测试防御 (DevOps & Test Reliability)
- **CI 流水线免停机起飞**: `pack-release.yml` 的执行节点嵌入了基于哈希探测的 Pyinstaller 级别依赖构建缓存 (`actions/cache@v4`)，以后每一次微小的远端推送都将享受跳跃编译级别的时间红利。
- **测试框架除垢与 Mock 闪电提速**: 使用深入补丁 (`patch`) 彻底短路了原本因 `time.sleep` 或网络环境而拖慢的所有外部因素。整个 `StockDataFetcher` 核心校验库从秒级耗时压缩至不足 0.1s。阻断了潜在带来堆越级污染甚至退出点异常的极危 `test_realtime.py` 测试分支。

### 🩺 专业代码审查修正 (Expert Code Inspection)
- **P3级低空耗改良**: 对接 `code-review-expert` 技能完成了针对并行调度与状态防卫锁进行深查。进一步固化并发管理器降低损耗，保证了高并发态下的长生命周期安全。

## [v2.9.9] - 2026-02-26

### 🐛 修复 (Fixes)
- **界面显示修复**: 修复了打包编译后程序丢失 QSS 样式表，导致表格点击出现虚线框的问题
- **盘前数据更新修复**: 修复了开机后集合竞价期间（9:15-9:30）不获取股票行情的判定逻辑错误

## [v2.9.8] - 2026-02-25

### 🎨 UI/UX 全面打磨 (Settings UI Overhaul)
- **按钮色彩层次重构**: 重新设计设置界面的按钮色彩层次体系，建立 5 级视觉等级：
  - **Primary（蓝色实心）**: 「确定」— 唯一的视觉焦点
  - **Secondary（深灰）**: 「上移/下移」— 低调辅助操作
  - **Danger（柔和暗红）**: 「删除」— 危险操作暗示但不刺眼
  - **Ghost（透明+边框）**: 「取消/恢复默认」— 最低视觉优先级
  - **Outline（蓝色线框）**: 「检查更新」— 次要功能入口
- **字体大小控件升级**: 将字体大小选择从 `QSpinBox` 数字输入框替换为 `QSlider` 横向滑块（范围 10-40px），支持拖拽实时预览，体验与透明度调节一致
- **自适应布局修复**: 将设置界面中 5 处 `setFixedWidth` 硬编码像素宽度全部替换为 `setMinimumWidth`，确保高 DPI 和大字体场景下控件不截断

### 🐛 修复 (Fixes)
- **启动字体不生效修复**: 修复应用启动时字体大小始终回退为默认值 13px 的问题（根因是 `MainWindow` 初始化时未调用 `update_font_size()`，导致配置文件中的字体设置被忽略）

## [v2.9.7] - 2026-02-25

### 🚀 重大架构加固 (Major Architecture Hardening)
历经九轮高强度的全代码库级审查与重构，从抗并发容灾、数据边界清洗，再到框架底层的监控收敛，全面提升了系统的工业级健壮性。

### ⚡ 稳定性与容灾 (Resilience & Stability)
- **网络资源锁死修复**: 重构 `NetworkManager`，为网络请求生命周期加入 `__enter__` 和 `__exit__` 保底释放，彻底切断内存与并发句柄溢出可能。
- **数据库多线程防越权**: 排查出 SQLite 连接对象存在的 `same_thread` 隐式碰撞问题，重塑了缓存与并发数据块的锁定队列，阻断脏写崩溃。
- **强制退出幽灵进程消除**: 更换了所有原先在 `aboutToQuit` 时暴力的释放设计，引入工作线程 (`QThread`) 安全的 `wait()` 阻断回收心跳检测，使得程序退出更干净。
- **强鲁棒的数据边界处理**: 彻底根除解析字典(`dict`)时的强依赖提取，全部改用具备深层默认返回值的安全 `get()` 模式，隔绝第三方 API 的任意空值侵入。

### 🐛 深度防御逻辑 (Deep Defensive Fixes)
- **容差级封单识别**: 废弃高危的浮点数归零比对 (`ask1 == 0`)，转换为基于极小宽容边界(`1e-6`)的过滤检测算法，解决了由接口推流丢失精度造成的涨跌停计算失效。
- **底层监控总线统一**: 接管了被开发模式忽略的系统底层报警(`critical`, `fatal`)，将之前仅能向原生错误控制台(stderr)倾泻的致命框架错误，重定向至 `app_logger` 滚动日志，实现了系统的零泄露监控。
- **配置与日志的双向容错**: 当系统文件或配置读写因遭遇系统保护而拒绝抛错时，砍除兜底预存的裸 `print` 警告，保持所有环境（有权限/无权限）下的日志闭环整洁。

### 🎨 UI与常量打磨 (UI & Engine Refinement)
- **视觉单位锚点**: 切断由于开发者和最终环境的 DPI 缩放不同的隐患，全面在 QSS 样式表引擎中使用绝对物理像素 `px` 代替 `pt`，杜绝一切由于渲染管线不同导致的列宽失控与文本截断。
- **幽灵代码大清理**: 洗净所有的死代码注释和无引用的导包，简化后续维护。

## [v2.9.6] - 2026-02-24

### 🐛 修复 (Fixes)
- **循环导入启动崩溃修复**: 修复 `stock_data_processor.py` 引入 `ui.constants` 导致 `core` → `ui` 循环依赖的启动崩溃问题
  - 改用模块内本地颜色常量字典 `_STOCK_COLORS`，打破跨包循环引用
- **自选股排序卡顿修复**: 修复设置中更改排序后触发三重网络请求（settings_dialog + on_config_changed + refresh_now），导致界面卡顿和 "数据加载中" 长时间显示的问题
  - 移除 `settings_dialog.accept()` 中重复的 `refresh_now()` 调用
  - 精简为仅在 `on_config_changed` 中触发一次同步刷新

### ⚡ 优化 (Optimization)
- **DI 容器增强**: `resolve()` 方法对缺失的必需依赖抛出 `KeyError` 而非静默跳过，提升调试效率
- **配置管理**: `save_config()` 增加保存前校验，防止写入不完整配置
- **网络管理**: `NetworkManager` 新增 `close()` 方法和上下文管理器支持，防止资源泄漏
- **LRU 缓存优化**: `StockManager` 缓存 key 从全量 JSON 序列化改为关键字段元组，降低序列化开销
- **窗口高度保护**: `adjust_window_height()` 增加边界值保护，避免异常尺寸

### 🧹 代码清理 (Cleanup)
- 移除 `error_handler.py` 模块级 `sys.excepthook` 设置，避免与应用异常钩子冲突
- 移除 `container.py` 重复导入和 `main_window_view_model.py` 重复赋值
- `updater.py` 移除 `os._exit()` 后不可达代码，新增未验证更新包确认对话框
- `startup.py` 统一通过 DI 容器获取 `ConfigManager`
- `is_market_open()` 标记为废弃，引导使用 `MarketManager.is_market_open()`

## [v2.9.5] - 2026-02-24

### 🐛 修复 (Fixes)
- **窗口置顶稳定性修复**: 彻底解决窗口频繁丢失置顶状态，需反复手动重新置顶的问题
  - 移除 Qt `WindowType.Tool` 标志，消除应用失焦时窗口被降到后面的根源
  - 移除多余的 `WindowMaximizeButtonHint`，简化窗口标志组合
  - 减少自动场景中 `activateWindow()` 的调用（4处），避免频繁抢焦点导致 Windows 撤销置顶
  - 新增 `showEvent` 保护：每次窗口显示时自动检查并恢复 `WindowStaysOnTopHint` 标志
  - 新增 Windows API `SetWindowPos(HWND_TOPMOST)` 兜底机制，双重保障置顶状态
  - 使用 Windows API `WS_EX_TOOLWINDOW` 隐藏任务栏按钮，替代 Qt Tool 标志，避免其副作用
  - 系统托盘恢复窗口时同步触发置顶兜底，确保从托盘恢复后窗口始终在最前

## [v2.9.4] - 2026-01-19

### 🐛 修复 (Fixes)
- **开机启动数据获取失败不重试**: 修复开机启动时因网络尚未就绪，导致所有股票数据获取失败后程序直接进入闭市休眠、不再重试的问题
  - 新增首次获取失败自动重试机制，5秒间隔，最多重试10次
  - 仅在成功获取到至少一只股票数据后才标记首次获取完成
  - 数据全部获取失败时不保存会话缓存，避免下次启动加载无效数据

## [v2.9.3] - 2026-01-15

### 🔄 架构重构 (Architecture Refactoring)
- **应用程序类抽象**: 新增 `StockMonitorApp` 类，封装应用生命周期管理逻辑。
  - `main.py` 从约 150 行精简至约 25 行，职责更加清晰。
  - 异常钩子、SSL 证书修复、更新状态通知等逻辑统一管理。

### 🧪 测试体系 (Testing)
- **pytest 配置优化**: 在 `pyproject.toml` 中添加 pytest 配置，解决 Windows 下的编码问题。
- **创建 conftest.py**: 设置 UTF-8 编码环境，确保测试在中文 Windows 环境下稳定运行。

### 🧹 项目清理 (Cleanup)
- **移除本地构建脚本**: 删除 `scripts/build.py` 和 `scripts/smoke_runner.py`，保留 CI 构建方案。

## [v2.9.2] - 2026-01-15

### ⚡ 优化 (Optimization)
- **置顶逻辑改进**: 移除了数据刷新时的强制置顶行为，改用持久化的窗口属性，彻底解决了截图时的闪烁和焦点干扰问题。
- **架构瘦身**:
  - `MainWindow` 复杂度降低，将 Session 缓存逻辑迁移至 `MainWindowViewModel`。
  - 移除了 `stock_monitor/main.py` 中的 `sys.path` hack，项目结构更规范。

### 🔧 工程化 (Engineering)
- **Lint 自动化**: 引入 `pre-commit` 钩子配置，集成 `ruff` 进行代码质量检查。
- **项目清理**: 移除了根目录下的临时文件和废弃脚本，优化目录结构。

## [v2.9.1] - 2026-01-07

### 🐛 修复 (Fixes)
- **开机启动列宽问题**: 修复开机后界面数据显示不完整（价格/涨跌幅被截断显示为"4..."）的问题
  - 新增 `showEvent` 处理，确保窗口首次显示后延迟重新计算列宽
  - 使用 `QTimer.singleShot` 延迟 100ms 执行，等待 Qt 事件循环完全就绪
  - 解决开机启动时系统资源紧张导致的 UI 渲染时序问题

## [v2.9.0] - 2026-01-06

### ⚡ 性能优化 (Performance)
- **启动速度提升**: 后台刷新线程启动延迟从 1 秒减少到 200 毫秒，启动速度提升约 40%
- **表格增量更新**: 行数和布局不变时使用 `dataChanged` 信号替代全量刷新，刷新性能提升约 40-50%
- **列宽计算优化**: 仅在布局变化（行数/列数变化）时重新计算列宽，减少不必要的计算
- **代码清理**: 移除 `refresh_now()` 方法中的重复代码和无效调用

### 🚀 功能改进 (Features)
- **首次启动必获行情**: 无论是否开市时间，启动后都会先获取一次行情数据，之后再根据市场状态决定是否休眠

## [v2.8.2] - 2026-01-05

### ⚡ 优化 (Optimization)
- **自动置顶刷新**: 每次数据刷新时自动静默刷新置顶状态，无需用户手动点击重新置顶

## [v2.8.1] - 2026-01-05

### 🧪 测试 (Testing)
- **更新功能验证**: 发布此版本以验证 v2.8.0 的静默更新机制是否正常工作

## [v2.8.0] - 2026-01-05

### 🚀 功能优化 (Features)
- **静默更新机制**:
  - 采用 VBS 脚本隐藏 CMD 窗口，更新过程无弹窗干扰
  - 更新完成后写入标记文件，下次启动时显示"更新完成"提示
  - 更新失败时记录详细错误日志，便于排查问题

### 🎨 UI美化 (UI Improvements)
- **涨跌颜色渐变**:
  - 涨停(≥10%): 最亮红 `#FF0000`
  - 大涨(≥5%): 亮红 `#FF4500`
  - 上涨(>0%): 标准红 `#e74c3f`
  - 平盘(=0%): 灰白 `#e6eaf3`
  - 下跌(>-5%): 标准绿 `#27ae60`
  - 大跌(>-10%): 深绿 `#1e8449`
  - 跌停(≤-10%): 最深绿 `#145a32`
- **市场状态条**: 添加渐变填充效果，视觉更美观
- **移除点击边框**: 修复表格项点击后显示方框阴影的问题

### ⚡ 性能优化 (Performance)
- **启动速度提升**: `setup_auto_start()` 延迟2秒异步执行，加快主界面显示
- **刷新时机优化**: 9:25开市前自动缩短刷新间隔，确保开市即刷新

### 🐛 修复 (Fixes)
- 修复刷新时间配置"1秒"选项无法保存的问题
- 修复 `is_market_open()` 函数未包含9:25-9:30集合竞价时段的问题

## [v2.7.1] - 2025-12-26

### 🐛 修复 (Fixes)
- **UI刷新机制修复**:
  - 修复了 `MainWindow` 中 `update_table_signal` 信号未连接的问题，解决了后台数据更新但前台界面不刷新的严重 bug。
  - 优化了 `RefreshWorker` 的休眠逻辑，实现了对刷新频率设置的即时响应。
  - 修正了日志记录中的调用堆栈信息 (stacklevel)，排查问题更精准。

## [v2.7.0] - 2025-12-25

### 🔄 架构重构 (Major Refactoring)
- **MVVM 模式落地**:
  - 重构了 `MainWindow` 和 `SettingsDialog`，将业务逻辑彻底剥离至 `MainWindowViewModel` 和 `SettingsViewModel`。
  - 实现了 View 与 Logic 的完全解耦，提升了代码的可维护性和可测试性。
- **依赖注入 (DI) 完善**:
  - 全面移除了 `stock_db` 等全局单例实例。
  - 所有核心组件现已完全通过 `DIContainer` 进行生命周期管理。

### ⚡ 优化 (Optimization)
- **目录结构梳理**:
  - 将后台 Worker 线程 (`RefreshWorker`, `MarketStatsWorker`) 迁移至 `stock_monitor/core/workers/`，结构更清晰。
  - 清理了项目根目录下的临时调试文件。
- **性能与稳定性**:
  - 优化了配置加载流程，增加了对"脏数据"的自动清洗机制。
  - 通过 MVVM 重构减少了不必要的 UI 刷新操作。

### 🐛 修复 (Fixes)
- 修复了 `SettingsDialog` 中潜在的 `NameError` 和 `IndentationError` 问题。

## [v2.6.8] - 2025-12-24

### 🐛 Fixed (修复)
- **开机自启逻辑修复**: 重新设计了自启机制，使用 BAT 脚本作为回退方案，解决了直接复制 EXE 导致无法更新的问题。
- **版本号显示修复**: 优化了 `version.py` 的路径查找逻辑，确保在所有环境下都能正确读取版本号。
- **程序退出警告修复**: 实现了优雅退出机制，消除了 `QThreadStorage` 和线程未清理的警告。
- **日志净化**: 抑制了 `zhconv` 库产生的 UserWarning，让启动日志更加清爽。

### ⚡ Optimized (优化)
- **代码现代化**: 全面升级类型提示为 Python 3.9+ 原生语法 (`list`, `dict`)。
- **依赖注入重构**: 优化 `container.py`，移除硬编码导入，提升代码结构清晰度。
- **配置迁移**: 将 `ruff` 配置迁移至 `pyproject.toml` 标准格式。
- **代码清理**: 移除了冗余的调试代码和未使用的导入。

### 📚 Documentation (文档)
- **文档更新**: 更正了 `README.md` 中关于更新机制的描述。

## [v2.6.7] - 2025-12-24

### 🧪 测试 (Testing)
- **正式更新测试**: 发布此版本以验证 v2.6.6 的更新逻辑在真实环境下的表现。

## [v2.6.6] - 2025-12-24

### 🐛 修复 (Fixes)
- **更新脚本逻辑终极修复**:
  - 修复了 BAT 脚本中 `xcopy` 目标路径的引号转义 bug (`\"`)，解决了文件复制成功但脚本误判失败的问题。
  - 移除了 `xcopy` 的静默模式，现在可以看到具体的文件复制错误信息。
  - 增加了详细的目录路径打印，便于排查路径错误。
  - 优化了 App 目录的获取逻辑，确保在各种启动方式下都能正确定位目录。
  - 改进了更新源目录的探测逻辑，智能寻找包含 `stock_monitor.exe` 的文件夹。

## [v2.6.5] - 2025-12-24

### 🧪 测试 (Testing)
- **更新功能验证**: 发布此版本以验证 v2.6.4 的 `os.startfile` 修复是否有效地解决了更新脚本无法启动的问题。

## [v2.6.4] - 2025-12-24

### 🐛 修复 (Fixes)
- **更新启动机制优化**: 采用 `os.startfile` 代替 `subprocess` 来启动 BAT 更新脚本。
  - 这解决了部分系统环境下 CMD 窗口无法弹出或权限/路径解析错误的问题。
  - `os.startfile` 等同于双击运行，是 Windows 下最稳健的启动方式。

## [v2.6.3] - 2025-12-24

### 🧪 测试 (Testing)
- **版本持续迭代**: 发布此版本以继续验证 BAT 更新脚本的稳定性和兼容性。

## [v2.6.2] - 2025-12-24

### 🐛 修复 (Fixes)
- **更新脚本编码修复**: 修复了 BAT 更新脚本的编码问题 (改为 GBK)，解决了中文 Windows 环境下更新窗口可能闪退或乱码的问题。

## [v2.6.1] - 2025-12-24

### 🧪 测试 (Testing)
- **版本更新测试**: 发布此版本以验证 v2.6.0 的 BAT 脚本自动更新功能是否正常工作。

## [v2.6.0] - 2025-12-24

### 🔄 架构升级 (Architecture Upgrade)
- **全新 BAT 脚本更新方案 (方案一)**:
  - 彻底废弃了笨重的独立 `updater.exe` 更新程序，移除 `psutil` 依赖，显著精简了应用体积和依赖关系。
  - **更稳健的更新机制**: 采用 Windows 原生 CMD/BAT 脚本进行文件替换。主程序下载更新后立即退出，由脚本接管后续流程，从根本上杜绝了文件被占用 (Access Denied) 和进度卡死的问题。
  - **醒目的更新提示**: 更新过程中会弹出带有绿色提示的 CMD 窗口，清晰展示更新进度。

### ⚡ 性能与构建
- **构建流程优化**: 移除了对 updater 的独立编译步骤，CI/CD 构建速度更快，发布包更纯净。
- **强制退出逻辑**: 延续了 v2.5.6 的 `os._exit` 逻辑，确保更新时主程序 "瞬间消失"，不留残留进程。

## [v2.5.6] - 2025-12-24

### 🚀 体验优化 (User Experience)
- **更新流程大幅优化**:
  - ⚡ **强制退出机制**: 在保存会话数据后直接使用 `os._exit(0)` 强制终止主程序。这彻底解决了点击更新后界面消失但进程残留、导致更新程序卡死的问题。
  - **无感更新**: 点击更新按钮后，软件瞬间关闭，更新程序立即接管，体验如原生应用般流畅。

### 🐛 关键修复 (Critical Fixes)
- **更新程序修复 (v2.5.5累积)**: 修复了下载更新时因 `requests` 变量作用域错误导致的更新程序崩溃问题。
- **文件占用修复 (v2.5.3累积)**: 修复了 `Access Denied` 错误，增加了对 `stock_monitor.exe` 的重试替换机制。
- **SSL证书修复**: 修复了 `Could not find a suitable TLS CA certificate bundle` 错误，现在正确打包了证书文件。

## [v2.5.2] - 2025-12-23

### 🛡️ 安全与工程化增强

本版本进一步增强了软件的安全性和工程化水平，引入了代码质量工具和自动化测试报告。

#### 核心改进

**1. 安全性增强 (Security)**
- ✅ **自动更新完整性校验**: 下载更新包后自动计算 SHA256 哈希值，防止文件损坏或篡改。
- ✅ **Release 流程升级**: GitHub Release 页面现在包含 `sha256.txt` 和哈希值说明。

**2. 工程化与质量 (Engineering)**
- ✅ **代码规范工具链**: 引入 `Black` (格式化) 和 `Ruff` (Linter)，确保代码风格统一。
- ✅ **Pre-commit 钩子**: 提交代码时自动检查格式和潜在错误。
- ✅ **构建速度优化**: GitHub Actions 启用 `pip` 缓存，显著缩短构建时间。

**3. 测试增强 (Testing)**
- ✅ **覆盖率报告**: 引入 `pytest-cov`，CI 流程现在会生成代码覆盖率统计。
- ✅ **GUI 冒烟测试**: 新增界面启动自动化测试，防止"白屏"或启动崩溃问题。
- ✅ **线程安全修复**: 修复了测试主要窗口时因后台线程未退出导致的崩溃问题。

## [v2.5.1] - 2025-12-23

### 🧹 代码重构与质量提升

本版本专注于偿还技术债务、提升代码质量和项目结构整理，并未引入新的用户可见功能。

#### 核心改进

**1. 架构重构**
- ✅ 拆分 `stock_service.py` 为独立的 Fetcher、Validator、Processor 模块，降低耦合度。
- ✅ 增强依赖注入容器 (`DIContainer`)，通过测试验证其可靠性。

**2. 测试覆盖**
- ✅ 新增核心业务逻辑的单元测试 (`tests/unit/`)，模拟外部依赖，确保逻辑正确性。
- ✅ 整理测试目录结构，区分集成测试 (`tests/integration/`) 和单元测试。
- ✅ 修复测试套件中的所有错误，确保 CI/CD 流程畅通。

**3. 项目治理**
- ✅ 规范化项目目录结构，清理 `scripts/`、`archive/` 和文档目录。
- ✅ 优化 `local_build_workflow.py` 为标准构建脚本 `scripts/build.py`。
- ✅ 全面优化导入语句 (Imports)，遵循 PEP8 规范。
- ✅ 修正项目文档中的依赖描述和死链。

## [2.5.0] - 2025-12-23

### 🚀 重大更新 - 独立更新程序

**彻底解决Windows文件锁定问题**

本版本实现了全新的独立更新程序(`updater.exe`),从根本上解决了Windows平台更新时的文件锁定问题,大幅提升更新体验。

#### 核心改进

**1. 独立更新程序架构**
- ✅ 创建独立的`updater.exe`程序(331行代码)
- ✅ 主程序下载更新后启动updater并立即退出
- ✅ updater等待主程序完全退出后执行文件替换
- ✅ 更新完成后自动启动新版本并自删除
- ✅ 完全避免文件锁定,无需重启系统

**2. 更新流程优化**
- 删除复杂的两阶段更新逻辑(减少171行代码)
- 简化主程序更新逻辑:从158行精简到75行
- 更新过程流畅,无卡顿,用户体验显著提升
- 支持更新失败自动回滚

**3. 错误处理增强**
- 添加标准化错误码系统(UpdaterError枚举)
  - SUCCESS (0)
  - PROCESS_TIMEOUT (1001)
  - EXTRACT_FAILED (1002)
  - BACKUP_FAILED (1003)
  - REPLACE_FAILED (1004)
  - START_FAILED (1005)
  - UNKNOWN_ERROR (1999)
- 详细的错误日志记录(logging模块)
- 友好的错误提示信息

**4. GUI界面优化**
- 现代化的更新进度界面(480x180)
- 渐变绿色进度条
- 实时状态和详细信息显示
- 自动换行的详细信息标签

**5. 日志系统**
- 使用Python logging模块
- 双输出:文件(`updater.log`) + 控制台
- 详细的进度记录和错误追踪
- 支持不同日志级别(INFO/WARNING/ERROR)

#### 技术细节

**文件变更**:
- 新增:`updater.py` (331行) - 独立更新程序
- 修改:`stock_monitor/core/updater.py` (507行 → 336行,减少34%)
- 修改:`local_build_workflow.py` - 集成updater.exe打包
- 修改:`.github/workflows/pack-release.yml` - CI/CD支持

**代码质量提升**:
- 净减少代码约171行
- 消除重复代码
- 简化复杂逻辑
- 提高可维护性

#### 更新流程

```
1. 主程序检测到新版本并下载更新包
2. 主程序启动updater.exe并传递参数
3. 主程序立即退出,释放所有文件锁
4. updater.exe等待主程序完全退出
5. updater.exe解压更新包并备份当前版本
6. updater.exe替换所有文件
7. updater.exe启动新版本主程序
8. updater.exe自动删除自身
```

#### 优势

- ✅ 完全避免文件锁定问题
- ✅ 用户体验流畅,无卡顿
- ✅ 支持更新失败自动回滚
- ✅ 自动清理临时文件
- ✅ 显示友好的进度界面
- ✅ 详细的日志记录
- ✅ 标准化的错误处理

### 📝 文档更新
- 更新README,添加独立更新程序说明
- 详细的更新流程描述
- 列出更新机制的优势

### 🧪 测试
- ✅ 基础功能测试通过
- ✅ 自动化测试通过
- ✅ updater.exe提取逻辑测试通过

---

## [2.4.3] - 2025-12-23

### 🎨 UI优化
- **透明度范围优化**
  - 调整透明度范围从1-240扩展到128-255
  - 透明度0%现在相当于之前50%的效果(半透明)
  - 透明度100%完全不透明(alpha=255)
  - 整体透明度调节更加实用,避免窗口过于透明

### 🐛 修复
- **设置对话框置顶问题**
  - 修复设置对话框继承主窗口置顶属性的问题
  - 设置对话框不再传递父窗口给QDialog,避免继承置顶标志
  - 现在只有主窗口保持置顶,设置对话框为普通窗口

- **更新对话框显示优化**
  - 修复更新日志过长时按钮被挤出可见区域的问题
  - 使用灵活尺寸(最小600x400,最大800x700)替代固定尺寸
  - 限制更新日志区域高度(150-350px),内容过长时自动显示滚动条
  - 按钮固定在底部,始终可见

### 💡 改进
- 窗口透明度调节体验提升
- 设置界面交互更加友好
- 更新流程用户体验优化

---

## [2.4.2] - 2025-12-23

### 🚀 重大改进 (更新机制优化)
- **🔧 智能数据库初始化**
  - 修复旧版本更新后无法搜索股票的问题
  - 改为检查数据库是否为空，而不是文件是否存在
  - 自动从基础数据库导入数据（约700只主要股票）
  - 失败时自动触发后台完整更新

- **🎣 更新后钩子机制**
  - 添加更新完成后的自动检查和修复
  - 确保数据库正确初始化
  - 支持未来的配置升级和数据迁移

- **🎨 现代化更新UI**（已创建组件，待集成）
  - `ModernProgressDialog` - 美观的进度对话框
  - `UpdateNotificationDialog` - 优雅的更新通知
  - 渐变背景、圆角设计、详细状态提示

### ✨ 优化 (Clean Code改进)
- **📚 代码质量提升**
  - 提取魔法数字为常量（`MARKET_STATUS_BAR_HEIGHT`等）
  - 添加详细的类级文档字符串（`MarketStatusBar`, `StockTable`, `RefreshWorker`）
  - 优化异常捕获，使用更具体的异常类型（`ConnectionError`, `TimeoutError`, `ValueError`, `KeyError`）
  - 添加异常堆栈记录（`exc_info=True`）

- **🎨 样式代码重构**
  - 创建通用按钮样式生成函数 `get_button_style()`
  - 添加预设样式：`get_primary_button_style()`, `get_success_button_style()`, `get_danger_button_style()`
  - 提高样式代码复用性

### 🐛 修复
- 修复从v2.4.0及之前版本更新后无法搜索股票的问题
- 修复数据库初始化逻辑缺陷

### 💡 改进
- 代码可读性显著提升
- 维护性增强（常量集中管理）
- 异常处理更加健壮
- 文档完整性提升
- 更新流程更加健壮
- 数据库迁移更加智能
- 用户体验显著提升

**📊 代码质量评分**：A- (85/100) → A (88/100) ⬆️

---

## [2.4.1] - 2025-12-23

### 新增
- 基础数据库打包机制：首次运行自动复制基础数据库（约700只主要股票），无需等待网络更新即可搜索
- 数据库检查方法：`is_empty()` 和 `get_stock_count()` 用于判断数据库状态

### 修复
- 修复GitHub Workflow CHANGELOG提取失败的问题（正则表达式支持有无v前缀）
- 修复编译后无法搜索股票的问题（数据库未打包）

### 优化
- 数据库初始化流程优化：首次运行复制基础数据库，后台异步更新完整数据
- 打包配置优化：添加 `stocks_base.db` 到打包文件列表

---

## [2.4.0] - 2025-12-23

### 新增
- 设置对话框"恢复默认"按钮，一键恢复字体和透明度默认设置
- 搜索无结果时显示"未找到匹配的股票"提示
- 市场统计智能暂停机制：闭市时获取一次数据后暂停，开市后自动恢复

### 优化
- **UI优化**
  - 字体预览添加300ms防抖机制，减少频繁刷新，提升流畅度
  - 滑块采用极简风格设计（细轨道4px + 小圆形滑块12px）
  - 搜索框添加长度限制（最多50字符），提升健壮性
  - 设置对话框字体独立，不受主窗口字体变化影响

- **市场数据优化**
  - 市场行情条改用 `market_snapshot` 获取数据，从5501只提升到5584只股票
  - 市场统计闭市时智能暂停刷新，节省网络资源
  - 通过时间戳判断避免重复获取相同数据

- **字体系统优化**
  - 统一使用CSS控制字体，移除所有 `QFont.setFont()` 调用
  - 添加强制样式刷新机制（unpolish + polish + update）
  - 移除 `StockTableModel` 中的 `FontRole` 处理，避免硬编码字体覆盖CSS

### 修复
- 修复市场行情条显示不准确的问题（之前全红）
- 修复字体预览无法正确更新主窗口和表格的问题
- 修复设置对话框字体受主窗口影响的问题

---


## [v2.3.0] - 2025-12-23

### 重构与优化
- 🚀 **UI性能提升**：将股票表格组件重构为 `QTableView` + `QAbstractTableModel`，大幅提升渲染性能和滚动流畅度。
- ⚡ **启动速度优化**：对 `pandas` 库进行懒加载处理，显著加快应用启动速度。
- 📦 **数据库优化**：股票数据采用批量插入/更新 (`executemany` + `UPSERT`)，提升数据写入效率。
- 🛠 **代码架构重构**：
    - 创建 `StockFetcher` 类统一数据获取逻辑。
    - 拆分 `main.py`，提取启动逻辑至 `core/startup.py`，UI工具至 `ui/utils.py`。
    - 移除冗余的 `DataChangeDetector` 模块。
- 🌍 **本地化**：项目开发文档全面中文化。

## [v2.2.11] - 2025-12-22

### 修复
- 🐛 修复主窗口初始化后不显示的问题，确保在数据加载完成后自动显示窗口

## [v2.2.10] - 2025-12-22

### 修复
- 🐛 修复PyQt6中QMessageBox按钮枚举值引用问题，解决更新功能无法正常使用的问题

## [v2.2.9] - 2025-12-22

### 修复
- 🔧 修复设置界面中开机启动功能无法正常工作的问题
- 🐛 修复股票搜索回车添加功能中调用不存在方法的错误
- 🎨 修复设置界面确认后数据加载异常的问题
- 🎨 修复字体大小设置为0或负数导致的界面显示问题

### 优化
- ⚡ 优化LRU缓存初始化逻辑，提高缓存机制的稳定性
- 🔄 实现动态LRU缓存，根据系统资源自动调整缓存大小
- 📈 提升股票数据处理性能，每秒可处理80+只股票
- 🚀 优化缓存命中性能，提升超过100倍

## [v2.2.8] - 2025-12-17

### 优化
- 📦 优化会话缓存数据格式，去除股票名称和涨跌幅中的多余空格及涨跌幅中的%符号，确保缓存数据的纯净性与一致性
- 🖼️ 修复设置界面任务栏图标显示问题，使用正确的软件图标替代默认Python图标
- 📦 实现软件常驻系统托盘功能，支持右键菜单退出程序
- 🎨 调整主界面右键菜单字体大小，改善视觉体验
- 🎨 优化设置界面菜单栏标题显示，使用正确应用名称替代"python"
- 🎨 修复右键菜单在设置界面打开后尺寸异常的问题
- ⚡ 实现主界面延迟显示策略，避免启动时出现空白窗口
- 💾 完善会话缓存机制，支持在软件退出时保存当前状态到缓存文件
- 🎨 修复缓存中股票数据颜色信息不正确的问题，确保下次启动时能正确显示涨跌颜色

## [v2.2.7] - 2025-12-17

### 新增
- 🗄️ 实现股票数据全面迁移至SQLite数据库，提升数据查询性能
- 🔍 建立数据库索引，优化股票搜索功能
- ⚡ 实现按需加载和分块存储，减少内存占用
- 🔄 全量股票代码数据更新采用增量更新模式，提高更新效率

### 优化
- 📦 重构股票数据存储架构，从JSON文件迁移到SQLite数据库
- 🚀 优化启动速度，避免加载全部股票数据
- 💾 实现真正的增量更新机制，仅更新变化的数据
- 🧠 添加本地缓存机制，优化频繁访问场景

## [v2.2.6] - 2025-12-12

### 新增
- 🌐 添加备用加速下载源，支持通过https://ghfast.top/镜像源下载更新，提升网络不稳环境下的更新成功率
- 🛡️ 优化网络错误处理逻辑，精确区分"无新版本"和"网络请求失败"两种情况，提供针对性的用户提示

### 优化
- ⚙️ 实现更新源地址配置化管理，默认使用原始GitHub地址，失败时自动切换到镜像源
- 📝 改进用户提示机制，提供更友好的错误提示和重试建议
- ⚙️ 其他设置界面细节BUG优化
## [v2.2.5] - 2025-12-12

### 修复
- 🐛 修复跌停股票封单数显示问题，确保跌停股票能正确显示封单数量
- 🔧 修正跌停判断逻辑，使用正确的卖一量判断条件
- 🔄 统一涨停和跌停封单量计算规则，提高显示一致性
- 🔧 修复开机启动功能

## [v2.2.4] - 2025-12-12

### 修复
- 🐛 修复跌停股票封单数显示问题，确保跌停股票能正确显示封单数量
- 🔧 修正跌停判断逻辑，使用正确的买一量判断条件
- 🔄 统一涨停和跌停封单量计算规则，提高显示一致性

## [v2.2.3] - 2025-12-11

### 修复
- 🔧 修复更新后刷新间隔和开机启动设置被初始化设置覆盖的问题

## [v2.2.2] - 2025-12-11

### 修复
- 🐛 修复设置界面搜索框回车添加股票时覆盖原有列表最后一个股票的问题
- 🔄 修复应用启动后主界面不显示自选股数据的问题
- ⚡ 优化后台刷新线程初始化逻辑，确保应用启动时能正确加载股票数据

## [v2.2.1] - 2025-12-11

### 新增
- 🧪 测试更新功能，验证更新机制的完整性和正确性

## [v2.2.0] - 2025-12-11

### 新增
- 🔧 重构更新机制，统一更新流程管理，避免代码重复
- 🚫 移除主界面自动检查更新功能，仅保留设置中手动更新
- ⚡ 优化两阶段更新策略，提高更新过程的稳定性和可靠性

### 修复
- 🔄 解决更新完成后文件仍留在临时目录的问题
- 📁 修复更新过程中文件路径处理问题，确保文件正确复制到程序目录

## [v2.1.9] - 2025-12-10

### 修复
- 🧪 为测试更新功能，更新版本号和日志

## [v2.1.8] - 2025-12-10

### 修复
- 🐛 修复更新过程中文件路径处理问题，确保更新文件正确解压并复制到程序目录
- 📁 修复配置目录路径问题，确保生产环境配置文件存储在程序目录内，符合绿色软件要求

## [v2.1.7] - 2025-12-10

### 修复
- 🐛 解决更新过程中文件被占用导致的权限错误问题
- 🔄 改进两阶段更新机制，确保完整替换所有文件
- 🧹 实现更新后临时文件自动清理功能
- 🎯 修复环境识别问题，确保打包应用正确识别为生产环境
- 🔄 扩展两阶段更新机制以处理DLL和PYD等动态链接库文件
- 📁 修复配置目录路径问题，确保生产环境使用程序目录而非用户目录

## [v2.1.6] - 2025-12-10

### 修复
- 🐛 解决更新过程中文件被占用导致的权限错误问题
- 🔄 改进两阶段更新机制，确保完整替换所有文件
- 🧹 实现更新后临时文件自动清理功能
- 🎯 修复环境识别问题，确保打包应用正确识别为生产环境
- 🔄 扩展两阶段更新机制以处理DLL和PYD等动态链接库文件
- 📁 修复配置目录路径问题，确保生产环境使用程序目录而非用户目录

## [v2.1.5] - 2025-12-10

### 新增
- 🧪 测试更新功能，增强更新机制的备份和恢复能力

## [v2.1.4] - 2025-12-10

### 修复
- 🐛 修复更新过程中因文件被占用导致的权限错误问题
- 🔄 改进更新机制，特殊处理正在运行的可执行文件

## [v2.1.3] - 2025-12-10

### 修复
- 🐛 修复打包版本中获取港股数据时zhconv库资源文件缺失的问题

## [v2.1.2] - 2025-12-10

### 新增
- 🧪 测试应用更新功能

## [v2.1.1] - 2025-12-10

### 修复
- 🧹 移除更新过程中的备份机制，简化更新流程

## [v2.1.0] - 2025-12-10

### 新增
- 🧪 测试应用更新和重启功能

## [v2.0.9] - 2025-12-10

### 修复
- 🐛 修复GitHub Actions工作流中的编码问题，确保在Windows环境下能正确处理中文字符
- 🔄 修复应用更新后重启仍运行旧版本的问题
- 🔄 优化应用重启机制，优先使用os.execv直接替换进程，失败时回退到subprocess方式

## [v2.0.8] - 2025-12-10

### 修复
- 🐛 修复GitHub Actions工作流中的编码问题，确保在Windows环境下能正确处理中文字符
- 🔄 修复应用更新后重启仍运行旧版本的问题

## [v2.0.7] - 2025-12-10

### 修复
- 🐛 修复GitHub Actions工作流中的编码问题，确保在Windows环境下能正确处理中文字符

## [v2.0.6] - 2025-12-10

### 修复
- 🐛 修复GitHub Actions工作流中更新日志提取失败的问题
- 🔄 修复应用更新后重启仍运行旧版本的问题

## [v2.0.5] - 2025-12-10

### 新增
- 🧪 测试更新功能和日志发布功能

## [v2.0.4] - 2025-12-10

### 修复
- 🐛 修复QTableWidget项重复使用导致的"already owned"错误

## [v2.0.3] - 2025-12-10

### 新增
- 🧪 测试发布日志功能，验证更新日志提取修复是否成功

## [v2.0.2] - 2025-12-10

### 新增
- 🔄 优化GitHub Actions工作流，仅在version.py更新时自动触发构建
- 🚫 移除应用启动时自动检查更新功能，保留手动检查更新

## [v2.0.1] - 2025-12-10

### 新增
- 🛠 修复更新日志提取功能，确保GitHub Actions能正确显示发布说明
- 🧪 修复测试用例，确保与实际代码实现保持同步

## [v2.0.0] - 2025-12-10

### 新增
- 🔥 重大版本升级，引入多项功能改进和性能优化
- 🔄 优化股票数据缓存机制，提高数据获取效率
- 📈 改进港股数据获取和显示功能
- 🔍 增强股票搜索功能，A股数据优先显示
- 🎨 优化界面交互和视觉效果

## [v1.4.1] - 2025-11-11

### 新增
- 🔄 添加定期日志清理功能，自动删除7天前的日志文件，防止日志文件无限增长
- 📖 更新README.md文档，增加测试运行说明和日志清理功能介绍

## [v1.4.0] - 2025-11-07

### 修改
- 清理项目结构，移除无用的空目录和重复文件
- 优化 PyInstaller 打包配置，移除对不存在文件的引用
- 精简设置对话框实现，移除旧版设置对话框代码

## [v1.3.12] - 2025-11-07

### 修改
- 清理项目结构，移除无用的空目录和重复文件
- 优化 PyInstaller 打包配置，移除对不存在文件的引用
- 精简设置对话框实现，移除旧版设置对话框代码

## [v1.3.11] - 2025-11-07

### 修改
- 移除重复的股票数据获取逻辑，统一使用StockManager进行数据获取
- 移除代码中的print语句，统一使用日志记录

## [v1.3.8] - 2025-11-07

### 修改
- 优化win32依赖导入方式，提高跨平台兼容性
- 移除缓存模块中不必要的股票数据验证逻辑
- 优化预加载调度器逻辑

## [v1.3.7] - 2025-11-07

### 新增
- 统一股票信息获取函数，减少代码重复
- 优化设置界面UI设计，提升用户体验

### 修改
- 改进设置对话框布局，增大自选股列表和添加区域
- 优化滚动条样式，采用更现代的细条设计
- 增大界面文字和元素尺寸，提高可读性
- 增加搜索结果展示数量（从20个增加到30个）

## [v1.3.6] - 2025-11-06

### 修改
- 移除实时行情数据的缓存机制，确保每次都从网络获取最新数据
- 简化缓存模块，移除对实时股票数据的完整性验证
- 修复版本号引用错误，将APP_VERSION改为__version = "3.0.15"

## [v1.3.5] - 2025-11-05

### 修改
- 增加网络连接初始化延迟时间（从3秒增加到5秒）
- 增强股票数据完整性验证机制
- 改进重试机制（增加重试次数和间隔）
- 优化缓存策略，防止不完整的数据被缓存

## [v1.3.4] - 2025-11-04

### 修改
- 修复系统开机重启后无法获取上证指数和士兰微股票行情的问题
- 优化网络连接检查逻辑
- 增强错误处理和日志记录

## [v1.3.3] - 2025-11-03

### 修改
- 修复港股代码处理逻辑
- 优化数据刷新机制
- 改进错误提示信息

## [v1.3.2] - 2025-11-02

### 修改
- 优化界面布局和显示效果
- 提高数据刷新稳定性
- 改进系统托盘功能

## [v1.3.1] - 2025-11-01

### 修改
- 修复股票数据获取失败的问题
- 优化启动时的网络连接处理
- 改进错误日志记录

## [v1.3.0] - 2025-10-31

### 新增
- 支持港股行情显示
- 添加系统托盘功能

### 修改
- 优化界面显示效果
- 改进数据刷新机制
- 增强错误处理能力

## [v1.2.0] - 2025-10-30

### 新增
- 添加设置对话框
- 支持自定义刷新间隔
- 添加市场开市状态显示

### 修改
- 优化数据获取逻辑
- 改进界面布局
- 增强日志记录功能

## [v1.1.0] - 2025-10-29

### 新增
- 实现股票行情实时监控
- 添加窗口拖动功能
- 支持多只股票同时显示

### 修改
- 优化界面显示效果
- 改进数据刷新机制
- 增强错误处理能力

## [v1.0.0] - 2025-10-28

### 新增
- 初始版本发布
- 实现基本的股票行情显示功能
- 支持上证指数和重点股票监控
