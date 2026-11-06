# easyquotation → easyquotation-rs 端点契约（阶段 0 产出）

方向：以 Python 版 [shidenggui/easyquotation](https://github.com/shidenggui/easyquotation)
（MIT）为唯一真源，逐文件还原。本文件记录**端点、字段、批量策略、编码、已知坑**，
是 Rust 移植与后续对拍测试的验收依据。

## 一、总览

| Python 模块 | Rust 模块 | 通道 | 用途 | stock 项目使用度 |
|---|---|---|---|---|
| `sina.py` | `sina.rs` | 新浪 | A 股实时/快照 | ★ 主力源 |
| `tencent.py` | `tencent.rs` | 腾讯 | A 股/指数实时备用 | ★ 指数备用 |
| `hkquote.py` | `hkquote.rs` | 腾讯 | 港股实时 | ★ 港股源 |
| `daykline.py` | `daykline.rs` | 腾讯 | 港股日 K 线 | — |
| `jsl.py` | `jsl.rs` | 集思录 | ETF/QDII/可转债 | — |
| `boc.py` | `boc.rs` | 中行 | 美元汇率 | — |
| `helpers.py` | `helpers.rs` | — | 代码表/市场判定 | — |

## 二、共享规约（basequotation）

- **批量策略**：每请求上限 `max_num`；超过时按上限分批，**批间并发**（Python 用
  `multiprocessing.pool.ThreadPool` 等价于 futures 并发；每批一次性 GET）
- **代码前缀规则**（`helpers.get_stock_type`）：
  - 显式前缀 `sh/sz/zz/bj` 直接采用
  - `43/83/87/92` 开头 → `bj`
  - `5/6/7/9/110/113/118/132/204` 开头 → `sh`
  - 其余 → `sz`
  - 请求键 = `市场前缀 + code[-6:]`
- **并发失败语义**：Python `ThreadPool.map` 会让任一批次的异常中止整次调用；
  Rust 版使用 `try_join_all`，行为一致（任一批失败 → 整体 Err）
- **UA**：Chrome/54（X11 Linux）——保持一致以免被针对性风控

## 三、新浪（sina.rs）

- **端点**：`http://hq.sinajs.cn/rn={epoch_ms}&list={...}`
- **请求头**：标准 UA + `Accept-Encoding: gzip, deflate, sdch` +
  **`Referer: http://finance.sina.com.cn/`**（2021 反爬，缺了直接 RST）
- **编码**：GBK（环境里必须显式解码，`reqwest` 文本默认按 UTF-8）
- **响应行**：`var hq_str_{code}="{名称},开盘,昨收,现价,最高,最低,买一,卖一,成交量(手),成交额,买一量,买一,...买五,买五价,卖一量,卖一,...,日期,时间[,附加]"`
- **字段序**（split(',') 下标：0 名称；1 开盘；2 昨收；3 现价；4 最高；5 最低；
  6 买一；7 卖一；8 成交量（Python 键名 turnover, 手）；9 成交额（Python 键名
  volume, 元）；10..19 买一~买五 (量,价) 交替；20..29 卖一~卖五 (量,价) 交替；
  30 日期 `YYYY-MM-DD`；31 时间 `HH:MM:SS`；32+ 为附加字段可忽略）
- **分批大小**：800
- **已知坑**：
  - 停牌/新股空记录 `hq_str_XXXXXX=""` → 跳过（Python 正则剔除同义）
  - Python 版对整体文本 `replace(' ', '')`——名称内部空格也会被吃掉；
    Rust 版只在名称字段去空格（记录在案的有意偏差）
  - 上证指数（sh000001）在新浪通道与深市个股代码冲突，stock 项目改用腾讯源
    取指数——移植时注意别用新浪源丢指数

## 四、腾讯 A 股（tencent.rs）

- **端点**：`http://qt.gtimg.cn/q={...}`
- **编码**：GBK；**分隔符 `~`**，`；`分段
- **字段数**：≥50 才有意义（`len <= 49` 直接丢弃，Python 同义）；可到 54
- **字段序**（0=通道前缀后的 `v_sh600000="1`，1=名称，2=代码；3 现价；4 昨收；
  5 今开；6 成交量 ×100；7 外盘/买盘量 ×100；8 卖盘量 ×100；9..18 买一~买五
  (价,量) ×100；19..28 卖一~卖五 (价,量) ×100；29 逐笔成交；30 时间戳
  `YYYYMMDDHHMMSS`；31 涨跌；32 涨跌%；33 最高；34 最低；35 价格/成交量/成交额
  拼接串；36 成交量（手）×100；37 成交额（万）×10000（即元）；38 换手率；
  39 PE；40 unknown；41/42 high_2/low_2（意义不明）；43 振幅；44 流通市值；
  45 总市值；46 PB；47 涨停价；48 跌停价；49 量比；50 委差；51 均价；
  52 市盈(动)；53 市盈(静)）
- **分批大小**：60
- **已知坑（Rust 改进）**：Python 对 `float()` 失败字段会直接抛异常中断整次；
  Rust 版核心字段失败跳过该股票。
  只有 Python 真源用 `_safe_float` / `_safe_acquire_float` 的 **9 个字段**
  （38/39/44/45/49/50/51/52/53）才允许返回 `None`；
  索引 41/42/43/46（`high_2`/`low_2`/`振幅`/`PB`）与 47/48（涨跌停价）
  在真源里是**无条件 `float()`**，Rust 侧必须是 `f64`，否则桥会产出
  Python `None` 而真源恒为 `float`，破坏 `verify_bridge.py` 的类型契约

## 五、港股（hkquote.rs）

- **端点**：`http://sqt.gtimg.cn/utf8/q=r_hk{code}`（注意 `/utf8/` 路径 =
  UTF-8 编码，与 A 股通道编码不同）
- **关键字段**：`v_r_hk00700="每手~名称~00700~现价~昨收~今开~成交量~...~均价"`
  （索引 0..=73，详表见 model.rs 注释；73=均价 MA）
- **分批大小**：沿用基类默认 800（Python 未覆写）
- **已知坑**：
  - Python 版 `format_response_data(self, rep_data, **kwargs)` **完全忽略 `prefix`**，
    键恒取 `quotation[2]`（纯代码，如 `00700`）。端点里的 `r_hk{code}` 只用于
    请求参数，不是返回字典的键。2026-11-05 修正：Rust 侧早期误按本文件旧描述
    在 `prefix=True` 时返回 `r_hk{code}`，已改为恒纯代码并补回归测试
  - Python 版 `market_snapshot()` 走的是内置 A 股代码表（conf 只有一个
    `stock` 键）→ 对港股是无意义调用，Rust 版不提供该方法，仅保留 `real()`
  - 名称包含 GBK 特殊行文时的对拍差异不做特殊处理（本通道为 UTF-8）

## 六、日 K 线（daykline.rs）

- **端点**：
  `http://web.ifzq.gtimg.cn/appstock/app/hkfqkline/get?_var=kline_dayqfq&param=hk{code},day,,,{days},qfq`
- **每次一只**（max_num = 1！不可与实时源的批量策略混用）
- **`days`**：默认 1500
- **取数**：`qfqday`（前复权）优先，缺失回落 `day`；行 = `[日期,开,收,高,低,量(手),...]`
- **返回键**：`hk00700` → `00700`
- **已知坑**：响应有 `_var=kline_dayqfq=` 前缀与可能的多余尾缀；
  Rust 定位首个 `{` 到最后的 `}` 再 JSON 解析（比 Python `re.search` 更稳）

## 七、集思录（jsl.rs）

- **端点**（`{ctime}` = epoch 秒）：
  - ETF 指数 `https://www.jisilu.cn/data/etf/etf_list/?___jsl=LST___t={ctime}&rp=25&page=1`
  - QDII `https://www.jisilu.cn/data/qdii/qdii_list/?___t={ctime}`
  - 可转债 `https://www.jisilu.cn/data/cbnew/cb_list/?___t={ctime}`（部分数据需登录）
- **响应**：jqGrid 风格 `{rows:[{id, cell:{...}}]}`；ETF 键取 `cell.fund_id`，
  其余取 `row.id`；cell 内多为字符串数字（解析器需兼容 "12.3" / "12.3%"）
- **过滤**：ETF `volume >= min_volume`；QDII/可转债 `volume > min_volume`
  （Python 的一致偏差）；QDII 剔除 `notes == "估值有问题"`
- **浏览器 UA**：IE 形态（Windows NT 6.1 WoW64 Trident）——保持一致；
  可转债需要登录 Cookie（`set_cookie`），行为与 Python 版一致
- **已知坑**：黄金/货币 ETF 端点 Python 版同样是留坑，不做

## 八、中行汇率（boc.rs）

- **端点**：`http://www.boc.cn/sourcedb/whpj/`
- **解析**：`<td>(.*?)</td>` 全文顺序取第 len-13 / len-15 项 = 卖出价/买入价
- 其它币种（非 "usa"）返回空（Python 同义）

## 九、内置代码表

- 数据：`assets/stock_codes.conf`（原样副本，5610 只，`{"stock": [...]}`）
- 更新端点：`https://shidenggui.com/easy/stock_codes.json`（`fetch_stock_codes_remote`）；
  **该域名可能失传**，失败时调用方退回内置表即可——两端行为一致
- conf 没有 `hk_stock` 键（上面港股坑的根源）

## 十、东财暗盘资金（eastmoney.rs，扩展源）

> 非 easyquotation 原生能力；来自 stock_monitor `services/dark_trade/service.py`。

- **端点**：`https://quotederivates.eastmoney.com/datacenter/darktrade`
- **请求头**：`Referer: https://emrnweb.eastmoney.com/`、Windows Chrome UA
- **查询参数**：`version=100&cver=100&date=YYYYMMDD&StartPage={1 起}&NumPerPage=100
  &sortflag=6&desc=1&market=&datetype=`（`sortflag=6`=按主力流入排序）
- **分页终止**：`data` 数组为空或不足 100 条时停止；上限 60 页
- **当日数据时序**：交易时段前请求当天日期会得到
  `{"errid":-2,"errmsg":"找不到code"}`（`data` 缺失 → 空列表），与 Python 版
  行为一致；实测 `20261028` 等已有交易日.date 可正常返回（errid=0，全市场
  约 5375 条记录）
- **记录结构**：字符串键 JSON；键 `"4"`=代码、键 `"6"`=主力净流入原始值
  （`/10000`=万元，Python 版 `build_net_flow_index` 同义）；其余键保留于 `extra`
- **本地日期**：请求缺省 date 时按 UTC+8 算当天（现墙内用户场景近似，
  需要精确时传显式日期——Python 版本地 `datetime.now()` 等价）

## 十一、A 股 K 线（kline.rs，扩展源）

> 非 easyquotation 原生能力；来自 stock_monitor `core/data/market_data_adapter.py`。

| 用途 | URL | 参数 |
|---|---|---|
| 复权 K 线 | `https://proxy.finance.qq.com/ifzqgtimg/appstock/app/fqkline/get` | `param={sh600000},day,,,{count},qfq\|hfq` |
| 不复权 K 线 | `https://proxy.finance.qq.com/ifzqgtimg/appstock/app/kline/kline` | `param={sh600000},day,,,{count}` |
| 分钟 K 线 | `https://money.finance.sina.com.cn/quotes_service/api/json_v2.php/CN_MarketData.getKLineData` | `symbol=sh600000&scale=5&datalen=250` |

- **周期**：`day` / `week` / `month`；**复权**：`qfq`（前）/ `hfq`（后）/ 不复权
- **返回键名**：复权为 `{qfq|hfq}{period}`（如 `qfqday`），不复权为 `{period}`
- **行格式**：`[日期, 开, 收, 高, 低, 成交量(手), ...]`（是「开收高低」，
  不是「开高低收」；第 7 列起可能是 `{}` 对象，统一转字符串存 `extra`）
- **单位**：腾讯 `volume` = 手，`amount ≈ volume * close * 100`；
  新浪分钟 `volume` = 股，`amount ≈ volume * close`
- **新浪分钟需 `Referer: https://finance.sina.com.cn`**
- **分钟线 `scale`**：5 / 15 / 30 / 60

### ⚠️ 腾讯旧域名已失效（2026-10-29 实测）

旧域名 `https://web.ifzq.gtimg.cn/appstock/app/fqkline/get` 对 **A 股**请求
返回 `501` + WAF 挑战页，带任何 Referer/UA 都无效。新域名
`https://proxy.finance.qq.com/ifzqgtimg/...` 返回结构完全一致，本 crate 使用新域名。
（港股 `hkfqkline` 两个域名仍都可用，见第十节。）

## 十二、东财明盘行情（eastmoney.rs 扩展成员）

- **端点**：`https://push2.eastmoney.com/api/qt/clist/get`
- **请求头**：`Referer: https://quote.eastmoney.com/`
- **固定参数**：`ut=bd1d9ddb04089700cf9c27f6f7426281&po=1&np=1&fltt=2&invt=2&fid=f3`
- **市场分组**：沪 `m:1+t:2,m:1+t:23`；深 `m:0+t:6,m:0+t:80,m:0+t:81`
- **字段**：`f12`=代码 `f14`=名称 `f2`=最新价 `f3`=涨跌幅% `f5`=成交量(手) `f6`=成交额(元)
- **`data.total`**：沪约 2468、深约 3000+，合计 5400+ 只

### ⚠️ 两个坑（实测）

1. **`pz` 参数已失效**：传 `pz=1000` 仍只返回 **100 条**。必须按 100 翻页，
   直到该市场累计条数达到 `data.total`。stock_monitor 原实现用
   `if len(records) < pz: break` 判断终止，在当前行为下**每市场只能取到 100 只**
   （既有缺陷，本 crate 已修正）。
2. **连续翻页会触发 IP 级限流**：快速翻 15+ 页后出现 `RemoteDisconnected`，
   严重时连第 1 页也被拒。本 crate 加了重试（3 次，200/400ms 退避），
   但持续限流仍需等待恢复。冒烟测试对这种第三方限流会打印「跳过」而不是判失败。

## 十三、对拍计划（下一步）

1. `cargo test -- --ignored` 联网冒烟（sina/tencent/hk/daykline/eastmoney 五通道）
2. **确定性离线对拍**：`scripts/capture_raw.py` 抓一份原始响应，
   `scripts/parity_offline.py` 把同一份文本同时交给 Python 版与 Rust 版解析器，
   逐字段严格比对（容差 1e-9）——已实现，实测 sina/tencent 各 4/4、hk 2/2 一致
3. 在线对拍：`examples/dump` 导出 JSONL + `scripts/parity.py` 现抓比对
   （受两次抓取间的行情跳动影响，用于补充验证）
4. 对拍通过后，写 PyO3 桥 `pyeasyquotation`，替换 stock 项目的 StockFetcher
   数据底座，实盘运行观察

### 已知语义坑（对拍时注意）

- **指数代码撞车**：`sh000001`（上证指数）与 `000001`（平安银行）在**不带前缀**时
  都归一成 `000001`，Python 版同样如此。需要并存时请用 `prefix=true` 或
  分开两次调用。
- **PowerShell 参数折零**：命令行传 `000559` 会被 PowerShell 当作数字变成 `559`，
  脚本调用务必加引号。

---

## 十四、桌面层行为契约与有意偏差（阶段 2，2026-11-05 设计定稿）

> 本节记录 **stock-core / stock-app 桌面行为**与 Python `stock_monitor` 的关系，
> 不涉及行情端点。表中「有意偏差」为与真源不同的行为，须附离线单测证据；
> 标注「**对齐真源**」的条目是逐字一致但易被后续改动破坏的**关键口径备查**，
> 不属于偏差（第三轮 QA 复核订正了原先「凡对齐真源不写在此处」的自相矛盾声明）。
> 设计依据：`C:\Users\leo89\WorkBuddy\stock_rust\DESIGN_STAGE2.md` §10.2。

| # | 项 | Python 真源 | Rust 侧 | 备注 |
|---|---|---|---|---|
| 1 | **可插拔节假日源是新增能力** | `market_manager.py:9-11` 的 `_HOLIDAYS` 为**空集**，注释明写「项目内无第三方交易日历数据源」 | 默认空表（行为逐字一致：只跳周末）；用户可选 `%LOCALAPPDATA%\stock-app\holidays.json` 覆盖 | **无对拍基准**；严禁硬编码一份编造的「真实节假日表」。长期数据源维护方案待用户拍板 |
| 2 | `MarketSession::Lunch` 细分 | `is_market_open()` 午休直接返回 `False` | 单列 `Lunch` 变体，但 `is_open()` 布尔语义完全一致 | 仅为刷新降频提供信息，不改变开闭判定 |
| 3 | 时段判定边界（**对齐真源**，非偏差） | 闭区间 `9:15<=t<=11:30` / `13:00<=t<=15:00` | 逐字对齐：`11:30:00 → Morning`、`15:00:00 → Afternoon`；`Lunch` 只覆盖开区间 `(11:30:00, 13:00:00)` | 作为关键口径备查：`market_session_boundaries` 单测逐行锁定 13 个时间点，防止后续误改成开区间 |
| 4 | 时区口径 | `is_market_open()` 用 `datetime.now()` **本地时区** | 统一 chrono **UTC+8**，且时间参数注入、单测不读系统时钟 | 跨时区部署机上会与 Python 不一致 |
| 5 | **拼音数据源** | `stock_updater.py` 用 `pypinyin.lazy_pinyin` 运行时生成后写库 | **只读导入** Python 版已算好的 `stocks_base.db`（`SQLITE_OPEN_READ_ONLY`），不新增 crate、不写用户库 | 导入不到的新股走降级规则；文件缺失/无表/打不开 → 静默保持 `None`，主界面零影响 |
| 6 | 拼音降级规则 | `*ST`/`ST` 剥离 → 去空格 → 全拼 `.lower()` / `Style.FIRST_LETTER` | 含 CJK / 空名 → 保持 `None`（无汉字→拼音字典）；纯 ASCII → 生成小写别名、`abbr=None` | `abbr` 保守置 None：`Style.FIRST_LETTER` 对非汉字串的行为未静态确证，待实机对拍 |
| 7 | CJK 判定范围 | `pypinyin` 全 Unicode | 仅 CJK 基本区 `\u{4e00}..\u{9fff}` | 不引入 unicode crate，扩展区不处理 |
| 8 | `recent_trade_dates_now` | `dark_trade/utils.py` 走空集 `_HOLIDAYS` | 消费可插拔源 `as_set()` **全量集合**，不按 `today.year()` 过滤 | 1 月初回溯会跨到上一年 12 月，按年过滤会漏判（已有跨年专测） |
| 9 | `pre_market_sleep_secs` 节假日 | 真源未判节假日（因空集无此分支） | 显式返回 60 | 为真源逻辑在「非空集」下的自然外延 |
| 10 | UTC+8 实现收敛 | 三套并存：`eastmoney.rs` 固定 +8、`dark.rs` chrono、`app.rs::now_hhmm()` 手写 `+8*3600` | 新增逻辑统一用 `calendar::cn_offset()`（chrono）；**旧三套本轮不修** | 统一实现留阶段 5 |

**配置差异（非行为偏差，仅登记）**：Python 目录 `%LOCALAPPDATA%\stock_monitor`、
Rust `%LOCALAPPDATA%\stock-app`；键名 `refresh_interval` ↔ `refresh_secs`；
`transparency` Python 默认 80 / Rust 86。三者均**按裁决保持不变**，映射注释写在
`stock-app/src/config.rs` 文件头。

> 验收状态（2026-11-06 更新）：以上为设计定稿时的口径。第四轮环境限制已解除，
> 阶段 2 的 44 个离线单测已全部实跑通过（`cargo test --workspace --exclude pyeasyquotation`
> = 111 passed / 0 failed / 9 ignored；阶段 3 后为 193 passed）。GUI 实机项
> （托盘、窗口位置恢复、`RefreshState` 接刷新循环、拼音库端到端命中）仍未验，见 `VERIFY.md` §9。

---

## 十五、阶段 3 暗盘资金闭环：有意偏差 / 新增能力（2026-11-06）

> 本节记录阶段 3 产物 B（暗盘统计 3 Sheet xlsx）/ 产物 C（全市场 CSV）/
> 产物 A（日线技术面最小集）与收盘调度、统计推送相对 Python 真源的关系。
> 设计依据：`C:\Users\leo89\WorkBuddy\stock_rust\DESIGN_STAGE3.md` §1.4 / §11.1，
> 需求见 `PRD_STAGE3.md`。标注「新增能力」者**无可对拍基准**，不得写成「对齐真源」。

| # | 项 | Python 真源 | Rust 侧 | 分类 |
|---|---|---|---|---|
| 1 | 导出任务结果汇总（Q-E） | 只收 `str`/`list[str]`，推送任务返回 `bool` 不计入 → 只有推送成功时会误报「所有导出任务均失败」 | `TaskOutcome{FileProduced,ConstructedOnly,Failed}` + `summarize_outcomes()` 区分文件产出与推送构造，不复刻该缺陷 | 有意偏差，含单测 `push_only_does_not_misreport_all_failed` |
| 2 | 明盘分页（R2） | 按 `pz=1000` 判断终止，实测每市场只取 100 条 | 按 `data.total` 翻页取全量 | 有意偏差（修正真源缺陷） |
| 3 | K 线取数（R3） | SymbolResolver 回退 + LRU + >800 分片 | `KlineClient` 单次 `count` 请求 | 有意偏差，联网数值不做逐值对拍 |
| 4 | 收盘双触发（R5） | 两套独立触发：`close_export_scheduler.py`（UTC+8、失败重试）与 `service.py::_check_close_export`（本地时区、发信号、无重试） | 只移植前者一套 | 有意偏差 |
| 5 | `vol`/`volume` 列名（设计 §0.4） | `compute_indicators` 读 `df["volume"]`，但 `MarketDataAdapter` 产出列名为 `vol` 且全链路无重命名 → 直连时 `KeyError` 被 per-stock except 吞掉，**产物 A 不存在可靠可逐值对拍的基准** | `KlineBar.volume` 无二义性；MA 消费 `bar.volume`，成交额按 `amount = volume*close*100` 补列；产物 A 只对齐 `column_order`/`rename` 的中文列名与顺序 | 真源既有缺陷 + 有意偏差，不声称逐值一致 |
| 6 | 产物 A 范围（Q-B） | 个股 Sheet 22 列、概览 10 列、完整条件着色、60m Sheet | 个股 15 列、概览恒 7 列（去掉 RSI(14)/MACD信号/BOLL位置），缺席列名以 `MISSING_COLUMNS_NOTE` 显式提示、**不填假 0**；BOLL/MACD/RSI 与 60m Sheet 顺延阶段 4 | 新增能力，无可对拍基准 |
| 7 | 可插拔 `holidays` 参数（Q-C） | `_HOLIDAYS` 空集，只跳周末 | 默认 `HolidayCalendar::empty()`，行为逐字一致；非空集为可插拔能力 | 新增能力，无可对拍基准（默认态零偏差） |
| 8 | 配置位 | 仅 `wecom_*` / `push_mode` 可对齐键名 | 新增 `export_dir` / `close_export_enabled` / `push_enabled`；`push_enabled=false`、`close_export_enabled=false`、4 个 `wecom_*` 恒 `null`（`sanitize()` 收敛，凭据零接触） | Rust 新增，无可对拍基准 |
| 9 | 停牌字段类型化 | CSV 中原样写 `"-"` | `MarketQuote` 已类型化（`"−"` → `0.0`），CSV 停牌字段与真源有差异 | 数据源类型化差异（与 R2 同源） |
| 10 | `--push`（Q-F） | 真实外发（企业自建应用 / 群机器人 Webhook 双通道） | 保留参数名但只 dry-run，只打印消息/通道/payload 预览；零 HTTP、零凭据、不落盘 | 有意偏差 |

**对拍口径**：产物 B 用 `rust_xlsxwriter` 写、golden 用 `pandas`/`openpyxl` 生成，
两套库的 xlsx 二进制不可能一致，**不做哈希比对**；改为 Python `openpyxl` 读回 Rust 产物，
逐单元格比对值 / `number_format` / `fill` / `font` / 列宽 / Sheet 名与顺序。
产物 C 用 `utf-8-sig` 逐字节比对。产物 A 只校验结构（列名/顺序/Sheet 名/日期格式/排序、
最小样式），**不与真源逐值对拍**（理由见第 5 条）。
`py_round_str` 的 ties-to-even（如 2.675）与 ≥1e16 科学计数法表示可能有差异，
对拍固定样本已避开，登记为浮点表示差异，不声称全量等价。

> 状态：阶段 3 由软件团队按标准 SOP 交付，工程师自报 10 项门禁全绿
> （193 passed / 0 failed / 9 ignored、产物对拍 73 项全过）。QA 独立回归结论见
> `MIGRATION_STATUS.md` 与 `VERIFY.md` 的阶段 3 章节。
