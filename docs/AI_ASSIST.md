# 封单提醒与页面 AI 解读（阶段 6）

> 状态：已实现，等待发布。适用范围：`stock-app` 盘中封单预警，以及「指标观察 · 单股历史复盘」「波浪分析」两个弹窗。只做规则提醒或程序结果之后的解释，不改规则本身、不产生交易指令。

## 它做什么

1. 盘中封单预警（封单骤降或开板）照旧由规则引擎判断，原托盘通知照常先弹。
2. 规则提醒发出后，主窗把一条精简的盘面证据交给本机模型（默认 `http://127.0.0.1:47831/v1`，模型 `qwen4-35b-a3b-compact`），不携带账户资金、持仓、可用数量。
3. 模型返回固定 JSON：一句结论（≤40 字）、倾向（看多/中性/看空）、置信度、至多 3 条依据、至多 3 条风险、失效条件。
4. 模型返回后程序做结构校验与清洗，再以第二条托盘通知 `🤖 AI解读: 名称 (代码)` 展示，正文格式：`结论 / 倾向：…（置信 NN%）/ 依据 / 风险 / 失效：…`。
5. 任何失败（模型未启动、超时、返回空正文、JSON 不合法）只在 exe 同目录 `trace.log` 记 `ai interpret failed: …`，不弹通知、不影响原提醒。

## 触发条件与冷却

- 只有规则提醒真的被发出（通过 `alert_is_for_current_stock` 过滤）才会触发 AI 解读；休市、无提醒就不发起。
- 同股同类型（`SEAL_DECAY` / `OPEN_BOARD` 分开计）10 分钟（600 秒）内只解读一次，冷却在发起后台线程前就记上；冷却与线程都在主窗进程内。
- AI 解读在独立后台线程里做网络请求，不阻塞 UI 与提醒队列。

## 开关与配置

设置窗 → 提醒 → 「AI 解读」开关（`ai_interpret_enabled`，默认开启，自动保存并立即生效）。

`data/config.json`（与 exe 同目录）另有 3 个字段，其中只有端点/模型需要手工编辑（不上设置窗 UI）：

| 字段 | 默认 | 说明 |
|---|---|---|
| `ai_interpret_enabled` | `true` | 设置窗开关的落盘值 |
| `ai_endpoint` | `http://127.0.0.1:47831/v1` | 仅支持 `http://`；自动补 `/chat/completions`，默认端口 80 |
| `ai_model` | `qwen4-35b-a3b-compact` | 请求体里的 `model` |

请求上限取 `stock-core` 常量：`max_tokens=1200`，超时 90 秒（思考型模型的思考 token 计入 `max_tokens`，不要调太小）。`temperature=0.2`，请求带 `response_format` 的 strict `json_schema`（字段 `conclusion/bias/confidence/reasons/risks/invalidation`，全部 required）。

## 命令行自测

```
stock-app.exe --ai-test 600519
```

取该股当前行情（取不到就按空值），合成一条「封单骤减」事件（封单峰值 100 万、当前 40 万、衰减 60%），调用同一条 `ai::interpret_event` 链路并打印证据来源、端点、模型、耗时、通知标题和正文；**不弹托盘通知、不写提醒冷却**。缺省代码依次取 `--codes` 第一只、自选股第一只；都没有时报错 `缺少股票代码：请用 --ai-test 600519 指定`。退出码 0 表示链路走通，非 0 表示失败（错误打到 stderr）。

## 证据字段（发给模型的内容）

`AiEvidence`：`code`、`name`、`kind`（`SEAL_DECAY` / `OPEN_BOARD`）、`side`（涨停/跌停）、`seal_peak`、`seal_now`、`decay_ratio`、`net_outflow_amt`、`open_times`、`price`、`change_pct`（后两项缺失时为 `null`，不编造）。

## 模型输出约束

- 系统提示词要求：不引用账户资金、持仓或购买力；不给具体买卖数量或交易指令；结论 ≤40 字；依据、风险各 ≤3 条、每条 ≤30 字；写清失效条件；证据不足就如实说明。
- 程序侧清洗：`confidence` 限制在 0~1（非法值按 0.5）；空结论替换为「模型未给出结论」；依据/风险去空并截到 3 条；空失效条件写「未提供」；未知 `bias` 按中性。
- 解析失败或超时不会把半截内容当成结论。

## 边界与限制（封单提醒）

- 封单提醒只解读封单骤降/开板两类已发出的提醒；不改变规则触发阈值、不新增定时调用模型的分析。
- 模型只在有提醒时调用，冷却期内不重试；进程重启后冷却表清空。
- 解读只是把模型的话格式化展示，不是收益证明或投资建议；输出统一带置信度与失效条件，供用户自行判断。
- 端点/模型不经设置窗；修改 config.json 后主窗约 1 秒内热重载。

## 页面解读（指标观察 / 波浪分析）

两个弹窗各有一个「AI 解读」按钮（数据加载完成前显示「等待数据…」）。点击后把**弹窗当前显示结果的结构化快照**发给同一个本机模型，通常在 10~40 秒后，在弹窗内新增的「AI 解读（本机模型）」卡片里显示结果（卡片最高约 170px，内容多时可在卡片内滚动）。不改规则、不发通知、不触发任何交易动作。切换标的、规则、持有期、周期或子浪时，旧结果会被清掉，迟到的旧回复不会落到新页面。沿用设置窗「AI 解读」总开关（关掉后点击会报「AI 解读已在设置中关闭」）。

输出固定四段：`结论 / 依据（≤4 条） / 风险（≤3 条） / 失效·局限`。页面解读的请求与封单共用端点、模型、温度 0.2 和 strict `json_schema`，但单次 `max_tokens=2000`（思考 token 计入），schema 为 `conclusion / points / risks / invalidation` 四项全 required。

### 波浪分析传给模型的数据（`WaveAiEvidence`）

- 标的与周期：`code`、`name`、`period`（日线 / 60分钟）、`subwave`（是否勾选「显示子浪」）；
- 程序识别结果：`data_as_of`、`bar_count`、`latest_close`、`latest_change_pct`、`wave`（当前浪号）、`trend`、`confidence`、`description`、`rule_check`、`sub_wave`（子浪细分提示）；
- 关键价位：`fib_levels`（斐波那契各比例对应价）、`remaining_space`（目标价、剩余空间百分比、预计天数、依据）；
- 最近结构：`recent_swings`（最近 ≤8 个摆动点的日期/价格/类型）、`recent_segments`（最近 ≤6 段浪的起止日期、涨跌幅、方向、是否当前段）。

提示词要求：必须说明这是程序按规则机械识别的一种数法、不是唯一答案；浪号、方向、置信度要来自给定 JSON；失效条件优先引用斐波那契位或剩余空间价位；不给买卖操作指令。

### 指标观察传给模型的数据（`IndicatorAiEvidence`）

- 标的与读数：`code`、`name`、`data_as_of`、`bar_count`、`close`、`change_pct`、`rsi14`、`atr14`、`macd_hist`（最后一根 MACD 柱，缺失为 null）；
- 规则与状态：`rule_name`、`rule_note`、`rule_version`、`horizon_days`、`pending_divergence`（none / bottom / top，当前未确认的背离雏形）；
- 历史复盘统计 `review`：事件数、已结算/待观察数、盈利笔数、胜率、扣费后平均/中位收益、平均基准收益、平均超额、基准可对比笔数、最大不利/最大有利、是否样本不足（已结算 < 20 笔）及说明文字；
- 最近 ≤4 条事件 `recent_events`：背离类型、信号日、前后两个摆点的日期/价格/MACD 柱、间隔 K 线数、是否已结算及结算结果（进出场日期/价格、净收益、基准、超额、最大不利、最大有利；未结算时这些字段省缺）。

提示词要求：必须区分「背离雏形（未确认，不是信号）」「已确认并结算的事件」和「暂无确认事件」；已结算少于 20 笔必须说「样本不足」；历史统计只描述过去，不给买卖指令、仓位或目标价；缺失数据如实说缺失。

### 页面解读的边界

- 只发送上面列出的字段，不带账户资金、持仓、交易记录或自选股名单；模型只收到当前这一只股票的快照与规则提示。
- 不会自动触发：必须先在弹窗里点「AI 解读」；上一次请求还在进行时重复点击会被忽略，不并发请求。
- 解读是模型对程序结果的转述与风险提示，可能出错；它不会改动波浪计数、指标数值、规则版本或历史复盘统计。

## 相关代码与测试

- 纯逻辑：`stock-core/src/ai.rs`（封单：证据构造、提示词、请求体、schema、解析、清洗、格式化；页面：`AiNote` / `AI_NOTE_SCHEMA` / `parse_ai_note` / `format_ai_note`、`wave_ai_evidence` / `WAVE_AI_SYSTEM_PROMPT` / `wave_ai_request_body`、`indicator_ai_evidence` / `INDICATOR_AI_SYSTEM_PROMPT` / `indicator_ai_request_body`）。测试：`stock-core/tests/stage6_ai.rs` 12 条、`stock-core/tests/stage6_ai_pages.rs` 7 条。
- IO/调度：`stock-app/src/ai.rs`（端点解析、HTTP/1.1 客户端、响应解析、冷却、后台线程、通知；页面入口 `interpret_wave` / `interpret_indicator`），模块内 8 条单测。
- 触发点：`stock-app/src/app.rs` drain 告警循环 + `row_market`；页面按钮与结果卡在 `stock-app/src/gpui_dialogs.rs`（`WaveDialog::start_ai` / `CompareDialog::start_ai`，后台线程 + 100ms 轮询，token 丢弃过期回复）；设置：`stock-app/src/config.rs`、`stock-app/src/settings_gpui.rs`；CLI：`stock-app/src/main.rs` `--ai-test`。
- 校验：`scripts/check_desktop_settings.py` 已把 `ai_interpret_enabled` 纳入 14 个控件集合。
