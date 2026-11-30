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
> （托盘菜单与 Ctrl+Shift+S 热键已实装并由 ABI 单测锁定，运行时仍待实机观察；窗口位置恢复、`RefreshState` 接刷新循环、拼音库端到端命中）仍未验，见 `VERIFY.md` §9。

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

---

## 十六、阶段 4 量化预警最小闭环：有意偏差 / 新增能力 / 对拍口径（2026-11-06）

> 本节按 `DESIGN_STAGE4.md` §9.2 的 **18 条定稿文本**原样追加，**第十五节 10 条（`:245-276`）逐字零改动**（Q-F）。
> 本节只交付一条**固定日线**最小闭环：`tf="daily"` / `category=9`，链路为
> 「MACD 底/顶背离判定 → 放量脉冲指标快照 → 最小评分 → 防抖/合并/缓存解析/复盘触发 →
> dry-run Webhook payload 预览」，终点为确定性文本 / JSON；全链路**零 HTTP、零凭据、不启后台线程、
> 不写 Python 侧生产库**。每条的 `【证据】` `【对拍】` `【分类】` 锚点按定稿文本保留。
> `ROADMAP.md` / `VERIFY.md` / `MIGRATION_STATUS.md` 由 team-lead 同步（Q-F / Q-G），实现者不触碰。
---

**条款 16-01 · 本轮闭环范围与「四零」终点** 【分类：实现约定】

> 阶段 4 只交付一条**固定日线**最小闭环：输入固定 `tf="daily"` / `category=9`（`quant_engine_constants.py:59`），链路为「MACD 底/顶背离判定 → 放量脉冲指标快照 → 最小评分 → 防抖/合并/缓存解析/复盘触发 → dry-run Webhook payload 预览」，闭环终点为**确定性文本 / JSON**。全链路**零 HTTP、零凭据、不启后台线程、不写 Python 侧生产库**。全量指标（D1）、多周期（D2）、回测（D3）、完整评分因子（D4）、真实外发（D5）、复盘报告全文（D6）、后台常驻线程（D7）、自算 MACD 柱（D8）、产物 A 补列（D9）、阶段 1/2 遗留（D10）全部顺延。
> 【证据】`PRD_STAGE4.md:253-278`（需求池）、`:286-297`（D1–D10）、`:460-466`（不做什么）；`VERIFY.md:509-511`（零网络静态核对法）。
> 【对拍】T04 `dry_run_emitted_false_and_no_http`、T05 `no_http_no_credentials_static`；§10 门禁静态核对。

---

**条款 16-02 · `desc` 注入输入口径（Q-A）** 【分类：口径订正】

> 布林位置描述 `desc` 在本轮作为**注入输入**：Python 真源侧由 `gen_stage4_golden.py` monkeypatch `get_bbands_position_desc`（`quant_engine.py:662` 调用点）返回**固定串**，Rust 侧 `scan_daily(..., pos_desc: &str)` **透传同一串**、不做加工，逐字段比对信号 4 字段中的 `desc` 与透传结果。**禁止在 Rust 侧写死任何 emoji 字符串充当基准**；固定串只在真源侧定义一次并写入 `fixture.json` 供两侧共用。`get_bbands_position_desc` 的真实布林计算顺延 **D1**（`quant_indicators.py:115-317` 依赖 `df.ta.*`）。
> 【证据】`quant_engine.py:662`、`:348-354`（委托 `quant_indicators`）；`PRD_STAGE4.md:265`（S4-01 `pos_desc` 注入参数）；Q-A 拍板。
> 【对拍】golden `signal_records` 条目 `desc` 字段逐字符；T04 `pipeline_output_deterministic_json`。

---

**条款 16-03 · 零新增依赖与 MACD 柱序列注入（Q-B）** 【分类：实现约定】

> 阶段 4 **零新增第三方 crate、零新增 workspace member**，`Cargo.toml`（根 + 4 crate）与 `Cargo.lock` 全部零改动，workspace 仍 4 member（`Cargo.toml:1-3`）。MACD 判定层本轮以**注入柱序列**为输入（`macd_hist: &[f64]`，等价真源 `MACDh_12_26_9` 列），判定为纯 Rust 算术，不引入 `ta` / `pandas` 等价库。真源自身测试 `tests/test_quant_algorithms.py:40-47` 即采用「注入 `df["MACDh_12_26_9"]` 绕过 `df.ta.macd`」的路径，本轮沿用该已认可口径，非规避手段。
> 【证据】`quant_engine.py:661` `df.ta.macd(append=True)`；`test_quant_algorithms.py:40-47`；`stock-core/Cargo.toml` 既有依赖；Q-B 拍板。
> 【对拍】§6.2 精确 diff 核对；T05 `cargo_lock_and_toml_unchanged`。

---

**条款 16-04 · `vol` / `volume` 列名缺陷与 Rust 补列（F1）** 【分类：有意偏差】

> Python 真源 `market_data_adapter.py:236-247`（腾讯通道）、`:295-308`（新浪通道）产出的成交量列名是 **`vol`**，而 `quant_indicators.py:140-141` / `:367-368` 读取 `df["volume"]`，`KeyError` 被 `:145-147` / `:374-376` 的 `except Exception` **静默吞掉**。因此**放量脉冲在真源生产链路无产物、不存在可逐值对拍的基准**（第十五节第 5 条已就产物 A 登记同型缺陷，本条针对阶段 4 放量脉冲单独登记）。Rust 侧 `KlineBar.volume`（`easyquotation/src/kline.rs:286`）无二义性，直接补 `volume` 列；此属**修正真源缺陷的有意偏差**。parity 一律走「**注入 `volume` 列**」路径（`tests/test_quant_indicators.py:15-26` 的 `_make_ohlcv` 范式），不以真源生产链路输出为 golden。
> 【证据】`market_data_adapter.py:236-247` / `:295-308`；`quant_indicators.py:140-141` / `:145-147` / `:367-368` / `:374-376`；`kline.rs:280-288`（`KlineBar` 无 `amount` 字段）、`:37-41`（日线 volume 单位=手）。
> 【对拍】golden `vol_const` / `vol_pulse` / `vol_exact_2x` / `vol_avg_zero` 四条；T01 `volume_pulse_*` 5 个单测内显式注释 F1。

---

**条款 16-05 · `quant_alerts_log` 是空表，无写入方（F2）** 【分类：真源事实】

> `stock_db.py:303-321` 只有 `quant_alerts_log` 的 DDL（9 字段）与 2 个索引，全项目检索「`quant_alerts_log`」仅 DDL 命中，**无任何 INSERT / SELECT**，真源从未写入该表。Rust 侧 `stock-core/src/store.rs:82-94` 的 DDL 与之逐字一致。因此 `ROADMAP.md:149` 「基于已有 `quant_alerts_log` 表实现最小扫描器」的表述与事实不符，已订正。真源防抖状态的真实落点是 `signal_cache.json`（`signal_cache.py:75-91`），不是 SQLite。**对拍基准是信号序列，不是数据库表**。
> 【证据】`stock_db.py:303-321`；`store.rs:82-94`；`PRD_STAGE4.md:188`（全项目 Grep 结论）；`ROADMAP.md:149-155`（订正后）。
> 【对拍】不适用（事实登记）；落库验收见条款 16-11。

---

**条款 16-06 · 「放量脉冲」不是可扫描信号常量（F3）** 【分类：真源事实】

> `quant_engine_constants.py:78-89` 恰定义 **12 个** `SIGNAL_*` 常量，其中**无「放量脉冲」**；`scan_all_timeframes`（`quant_engine.py:650-787`）不产出该信号。放量脉冲只作为 `calculate_comprehensive_indicators`（`quant_indicators.py:366-371`）的**指标字段** `volume_ratio` / `pulse`，被 `build_push_snapshot`（`:379`）拼进文案。Rust 侧不得把它当可扫描 signal，`VolumePulse` 实现为「指标快照字段 + 布尔判定」，不进入 `SignalRecord` 序列、不参与 `SCORE_WEIGHTS` 评分。
> 【证据】`quant_engine_constants.py:78-89`；`quant_engine.py:650-787`；`quant_indicators.py:366-371` / `:379-394`；`PRD_STAGE4.md:212`。
> 【对拍】T01 `signal_names_all_12_locked`；golden `signal_names.json` 恰 12 项。

---

**条款 16-07 · 信号名空格事故与归一化（F4）** 【分类：有意偏差（修正真源缺陷）】

> `quant_engine_constants.py:75-77` 注释自承：「引擎产出 `"MACD底背离"`（无空格）而 `scan_rules` 比对 `"MACD 底背离"`（有空格），导致策略共振在生产环境从未触发」。真源 `quant_engine.py:410` 与 `scan_rules.py:30-32` 均以 `.replace(" ", "")` 归一化规避。Rust 侧 `[Q-07] normalize_signal_name` **同样归一化**，并在 `ALL_SIGNAL_NAMES`（12 项逐字转录）上**加单测锁定**：断言每项不含空格、`normalize_signal_name("MACD 底背离") == SIGNAL_MACD_BOTTOM`。不归一化即复现该缺陷。
> 【证据】`quant_engine_constants.py:75-89`；`quant_engine.py:410`；`scan_rules.py:30-32`；`test_quant_algorithms.py:301`（带空格名）。
> 【对拍】T01 `signal_names_all_12_locked` / `normalize_signal_name_spaces`；golden `intensity_score` 带空格名条目。

---

**条款 16-08 · MACD 柱依赖 `pandas_ta`，口径未定（F5）** 【分类：真源事实 / 顺延】

> `quant_engine.py:14-23` 显示真源 `try import pandas_ta_classic / pandas_ta`，异常时 `ta = None` 仅 warning；`:595-648` `_ensure_ta_active()` 还有打包环境运行时补丁；`:661` `df.ta.macd(append=True)` 生成柱序列。其 **EMA 初始化方式 / 柱体定义未经实读确认，口径未定**。本轮按 Q-B 注入柱序列，**不从 `close` 自算**（复刻 `df.ta.macd`）顺延 **D8**；`PRD_STAGE4.md:295` 要求「须先由架构师用真源生成 golden 逐值校准，不得臆断」。
> 【证据】`quant_engine.py:14-23` / `:595-648` / `:661`；`PRD_STAGE4.md:295`（D8）；Q-B。
> 【对拍】不适用（顺延登记）；注入口径见条款 16-03。

---

**条款 16-09 · 评分辅助段静默吞异常（F6）** 【分类：真源事实 / 范围收缩】

> `quant_engine.py:434-486` 的 RSI / EMA / RSRS 辅助评分段整段包在 `try ... except Exception: pass`（`:485-486`）中，**无日志**，其是否执行随 `pandas_ta` 是否可用而定，属「随环境而变」的行为。完整复刻无法得到稳定基准。本轮**明确不做**该辅助段，只做 `:412-432` 权重段与 `:489` `clamp[-5,5]`，并登记为**范围收缩**（另见条款 16-10）。
> 【证据】`quant_engine.py:434-486`（尤其 `:485-486`）、`:489`；离线验证：注入 `RSI_14=10.0` 时单条 `MACD底背离` 得分由 `3` 变 `4`，`RSI_14=90.0` 时变 `2`，证明辅助段确实执行。
> 【对拍】golden 每条评分条目带 `"excluded_section": "quant_engine.py:435-486"`。

---

**条款 16-10 · 评分范围收缩与 9 条权重逐条转录** 【分类：范围收缩】

> `calculate_intensity_score`（`quant_engine.py:393-489`）本轮实现范围为：`df.empty → 0`（`:399-400`）、`len(curr) < 20 → 0`（`:405-406`）、信号名 `.replace(" ","")` 归一化（`:410`）、**9 条**权重分支（实读 `:413-432`，正向 5 条 `MACD底背离 +3 / OBV碎步吸筹 +2 / 量价背离(底) +2 / KDJ金叉 +1 / 均线金叉 +1`，负向 4 条 `MACD顶背离 -3 / 量价背离(顶) -2 / KDJ死叉 -1 / 均线死叉 -1`）、`max(-5, min(5, score))`（`:489`）。**明确不含** `:434-486` 辅助段（F6）。上游 PRD/任务摘要称「10 条权重」，**实读源码为 9 条，以源码为准**（事实订正）。为使 Python golden 只代表权重段，`gen_stage4_golden.py` 须注入**中性 TA 列** `RSI_14=50.0` / `EMA_5=EMA_20=EMA_60=close` / RSRS `z=0.0`，使辅助段贡献恒为 0；验证：`score([])=0`、单条 `MACD底背离=3`。
> 【证据】`quant_engine.py:393-432` / `:489`；`quant_engine_constants.py:78-89`；离线验证数据见 §8.5。
> 【对拍】T01 `score_weights_9_branches_and_clamp`；golden `intensity_score`（9 条 + 组合 + clamp 上下界 + 带空格名）。

---

**条款 16-11 · `quant_alerts_log` 落库为「新增能力，无可对拍基准」（Q-C）** 【分类：新增能力】

> `quant_alerts_log` 落库**做但默认关闭**（S4-11 保留 P1）：仅 `--quant-log` CLI 显式触发；只写 Rust 侧 `%LOCALAPPDATA%\stock-app\stocks.db`（`config.rs:196-201` `data_dir()`）；经 `StockStore::connection()`（`store.rs:280-282`）INSERT 7 个显式列（`id` / `timestamp` 由 DB 生成，对齐 `SCHEMA :82-92` 共 9 列）；**`store.rs` 一行不改**。因 F2（真源从未写入），该功能属**新增能力，无可对拍基准**，不得写成「对齐真源」。验收只验 **9 字段 / 2 索引（`idx_qlog_symbol` / `idx_qlog_time`）/ 可回读 / 空表不报错**，**不验与真源一致**。
> 【证据】`stock_db.py:303-321`；`store.rs:82-94` / `:280-282`；`PRD_STAGE4.md:265`（S4-11）；Q-C 拍板。
> 【对拍】T04 `insert_quant_alert_9_columns` / `insert_quant_alert_2_indexes` / `insert_quant_alert_readback` / `quant_log_default_disabled`（内存库 `open_in_memory`，`store.rs:162-167`）。

---

**条款 16-12 · 24h 滑动过期（Q-D）** 【分类：口径订正】

> 信号缓存去重按真源实现为 **`SIGNAL_CACHE_EXPIRY_SECONDS = 86400` 的 24h 滑动过期**（`quant_worker.py:45`；`signal_cache.py:53-59`：`now - v > expiry_seconds` 才剔除，**严格大于**，等于不过期；非数值 / 非有限 `NaN` / `Inf` 一律剔除），**不是按自然日清零**。Rust `[Q-17] parse_cache_payload` 逐条复刻，含键格式 `"symbol::signal_name"`（`KEY_SEPARATOR = "::"`，`signal_cache.py:17`）、新旧格式兼容（`:43-49`）、坏键跳过（`:37-39`）。跨自然日但 `elapsed < 86400` 的条目仍保留。
> 【证据】`quant_worker.py:45` / `:130`；`signal_cache.py:17` / `:20-64`；`ROADMAP.md:144-170`（订正后原文）；Q-D 拍板。
> 【对拍】T02 `cache_expiry_strictly_greater` / `cache_24h_sliding_not_natural_day`；golden `cache_parse` 含「恰好 86400 / 86401」两条。

---

**条款 16-13 · 报告当日去重口径订正** 【分类：口径订正】

> 定时复盘的去重是**报告级当日去重**：`report_key = f"{today}_{report_type}"`（`quant_worker.py:262`，`report_type` 为 `morning` / `afternoon`），`_last_report_date == report_key` 则跳过（`:263-264`），命中后 `break`（`:270`）。`ROADMAP.md:144-170` 订正后已删除「按自然日清零」的错误表述。Rust `[Q-20]` 以 `ReportDecision.report_key` / `next_marker` 复刻，**不引入信号级自然日清零**；另有「未来日期 marker 视为脏状态全面停止触发」（`:237-241`）与周末跳过（`:233-235`）。
> 【证据】`quant_worker.py:220-272`（尤其 `:231-235` / `:237-241` / `:261-270`）；`:44`（`["11:35","15:05"]`）、`:243`（窗口 30min）；`ROADMAP.md:144-170`。
> 【对拍】T02 `report_1135_morning` / `report_1505_afternoon` / `report_1535_right_boundary` / `report_1536_outside_and_weekend` / `report_already_generated_dedup`；golden `report_triggers` 6 条。

---

**条款 16-14 · 复盘触发独立实现，不复用 `schedule.rs`（Q-E）** 【分类：实现约定】

> `schedule.rs` 的 `should_export` / `CloseExportState` 固定收盘窗口 `15:05–15:30`（`schedule.rs:29-31`），而定时复盘为 `11:35` / `15:05` + 30min 窗口（`quant_worker.py:44` / `:243`）：`11:35` 会被 `should_export` 判为 `OutsideWindow` 永不触发。因此**不复用、不修改 `schedule.rs`**，在 `quant.rs` 新建独立纯函数 `[Q-20] check_and_trigger_reports`，复用 `calendar::cn_offset()`（`calendar.rs:23`）/ `hms()`（`:28`）、闭区间构造与 `reset_if_new_day`（`schedule.rs:248`）的**日期防重结构思路**（以 `next_marker` 返回新状态，由调用方写回）。`calendar.rs` 两个函数为 `pub(crate)`，`quant.rs` 同属 `stock-core` crate 可直接调用，**无需改可见性**。
> 【证据】`schedule.rs:29-31` / `:37-60` / `:248`；`calendar.rs:22-30`；`quant_worker.py:44` / `:220-272`；Q-E 拍板。
> 【对拍】T02 复盘 5 个单测；§2.2 边界表 `schedule.rs` 行「零 diff · 不复用」。

---

**条款 16-15 · 时区差异与 `now` 一律注入** 【分类：口径订正】

> 真源防抖用 `time.time()`（epoch，`quant_worker.py:817`）、复盘用 `datetime.now()`（**本地时区**，`:230`）；Rust 侧 `calendar.rs:12-13` 注释明确「时区统一 chrono UTC+8；Python 用本地时区 `datetime.now()`」。为消除差异，本轮所有 `now` **一律由调用方注入**：防抖用 `f64` epoch、复盘用 `DateTime<FixedOffset>`（UTC+8，复用 `cn_offset()`），函数内**不读系统时钟**，golden 侧用 `patch('...quant_worker.time.time', return_value=1000.0)` 与 `patch('datetime.datetime', FakeDT)` 注入固定时刻。输入 `now_cn` 用 `"YYYY-MM-DD HH:MM:SS"` 字符串以避免 chrono 序列化差异。
> 【证据】`quant_worker.py:817` / `:230`；`calendar.rs:12-13` / `:23`；`signal_cache.py:28`（`now` 参数）；`PRD_STAGE4.md:264`（时区口径差异）。
> 【对拍】golden `push_decisions` / `report_triggers`；T02 防抖 7 + 复盘 5 单测。

---

**条款 16-16 · parity 容差、累加顺序差与假 golden 防线** 【分类：对拍口径】

> parity 逐字段比对：**纯算术容差 `1e-9`**；**文本 / 枚举 / int / 信号名逐字符零容差**；**不放宽容差**。`pandas DataFrame.rolling(20).mean()` 与 Rust `rolling_mean`（`indicators.rs:68-79` 朴素滑动累加）的累加顺序差单列登记，固定输入用常量序列使二者在 `1e-9` 内一致，个别超差样本单列说明而非放宽全局容差。`Python` 的 `f"{x:.0f}"` 与 Rust `format!("{:.0}", x)` 的 ties-to-even 差异同 `VERIFY.md:270-271` 登记，fixture 避开 `x.x5` 边界。另：`quant_engine.py:782-783` 与 `quant_indicators` 内部多处 `try...except` 会**静默吞异常并残留信号**（离线验证见 §8.6），故 golden 脚本**优先直接调纯函数**、不走 `scan_all_timeframes` 作为数值基准，并断言 `app_logger.warning` / `error` 零命中，防止「假 golden」。
> 【证据】`indicators.rs:63-81`；`quant_engine.py:782-783`；`quant_indicators.py:95-97` / `:374-376`；`VERIFY.md:270-271` / `:488-493`。
> 【对拍】§8.3 容差表；§8.6 防线三条；T05 删除实验（`--no-emit` → exit 1）。

---

**条款 16-17 · 事实差异订正登记（3 项）** 【分类：口径订正】

> 架构师独立实读后对上游描述作 3 项订正，实现者以**源码行号**为准：
> 1. `lib.rs` 当前为 **11 个 `pub mod`**（`:27-30` 4 个 + `:33-35` 3 个 + `:61-64` 4 个）与 **12 组 `pub use` 起始行**（`:37/:42/:46/:47/:52/:56/:57/:58/:66/:75/:80/:85`），非阶段 3 旧注释所称「6 mod / 5 组」或任务摘要「6 mod / 9 组」；阶段 4 **所有既有行零改动**，只追加 `pub mod quant;` 与 1 组 `pub use`。
> 2. 评分权重实读为 **9 条**（`quant_engine.py:413-432`），非「10 条」，逐条转录见条款 16-10 与 §3.1.2。
> 3. `AppConfig` 当前 **23 字段**（`config.rs:49-79`：15 + 8），`config::tests:571-572` 硬编码 `Some(23)`；追加 8 个 `quant_*` 字段后须改为 `Some(31)`。所有既有 `AppConfig { ... }` 字面量带 `..AppConfig::default()`，不编译缺字段。
> 【证据】`lib.rs:27-85`；`quant_engine.py:412-432`；`config.rs:49-80` / `:571-572`；§0.4 X1/X2/X3。
> 【对拍】T03 `field_count_some_31` / `serde_roundtrip_31_fields`；§6.3 `lib.rs` 精确 diff。

---

**条款 16-18 · dry-run payload 预览与第十五节零改动** 【分类：实现约定】

> dry-run 推送通道复用 `notify.rs` 且不修改该模块：`clean_dispatch_text`（`:160-174`）/ `build_webhook_payload`（`:178-185`）/ `select_channel`（`:243-246`）/ `build_payload`（`:250-261`）；`push_enabled=false`、`has_app_credentials=false`、`has_webhook=false` → `PushChannel::Disabled`，`emitted` 恒 `false`，只 `println!` 确定性 JSON。`notify.rs:8-12` 「绝不发 HTTP / 不读取落盘凭据」硬约束原样保留。`HELP_TEXT` 追加「零外发」。`docs/endpoint-contract.md` **第十五节 10 条（`:245-276`）零改动**，第十六节以新章节追加于其后；`ROADMAP.md` / `VERIFY.md` / `MIGRATION_STATUS.md` 由 team-lead 同步（Q-F / Q-G）。
> 【证据】`notify.rs:8-12` / `:160-261`；`main.rs:34-55`（`HELP_TEXT`）；`endpoint-contract.md:245-276`；Q-F / Q-G 拍板。
> 【对拍】T04 `dry_run_*` 4 个单测；T05 `no_http_no_credentials_static`；§9.1 第十五节零改动声明。

### 16.A 逐条对拍证据索引（T05/T06 实跑，2026-11-06）

> **【计数更新 · 2026-11-09 Round 2 收口】** 下表为 Round 1 前的历史实跑快照，保留不改。
> Round 2 收口后实测：**58 条 golden / 59 emit cases / 133 逐字段项 / 673 PASS / 0 SKIP / 0 FAIL**，
> 删除实验 **19 FAIL / exit 1**、`cargo test` **266 passed / 0 failed / 9 ignored**。
> Q-23 行为不等价与 history 非空覆盖缺口已收敛，详见 16.B / 16.C 与 `VERIFY.md` §11。
>
> 证据口径：golden 条目见 `out/stage4_golden/*.json`（12 类 / 52 条，每条 `source="python_truth"`）；
> Rust 产物见 `out/stage4_rust/stage4_signals.json`（`source="rust_emit"`，53 个固定 case）；
> 逐字段比对报告见 `out/stage4_parity_report.txt`。单测名对应
> `stock-core/src/quant.rs::tests`（50 个）、`stock-core/tests/stage4_signals.rs`（6 个）、
> `stock-app/src/config.rs` / `src/main.rs`（12 个）。门禁编号对应 `DESIGN_STAGE4.md` §10 G01～G17。

| 条款 | golden 条目 / Rust 产物 case | 单测名 | 门禁 / 实跑结论 |
|---|---|---|---|
| 16-01 | `signal_records` / `divergence_text` / `volume_pulse` / `intensity_score` 全类 | `dry_run_emitted_false_and_no_http`、`no_http_no_credentials_static`、`pipeline_output_deterministic_json` | G13/G14/G15：dry-run `emitted=false`；生产区 `reqwest`/`std::net`/`TcpStream`/`http(s)://` 零命中 |
| 16-02 | `signal_records_bottom.desc`（`pos_desc` 注入串逐字符） | `pipeline_output_deterministic_json`、`fixture_is_deterministic` | G07/G08：`fixture.json` 的 `pos_desc` 与 golden `desc` 一致；Rust 侧无写死 emoji |
| 16-03 | `macd_bottom` / `macd_top` / `macd_none`（注入 `MACDh_12_26_9`） | `macd_bottom_detail_six_fields`、`macd_top_detail_six_fields` | G16：`Cargo.toml`/`Cargo.lock` SHA-256 零改动；workspace 仍 4 member；T05 `cargo_lock_and_toml_unchanged` |
| 16-04 | `vol_const` / `vol_pulse` / `vol_exact_2x` / `vol_avg_zero` | `volume_pulse_ratio_1e9`、`volume_pulse_avg_zero`、`volume_pulse_exactly_2x_false`、`volume_pulse_text_exact`、`volume_pulse_short_sample` | G07/G08：4 条 `volume_ratio`/`is_pulse`/`pulse_text` 逐字段 `1e-9`/零容差全过 |
| 16-05 | 不适用（事实登记） | `quant_log_default_disabled`、`insert_quant_alert_readback` | G14：`--quant-log` 内存库 9 字段 / 2 索引 / 可回读；默认关闭 |
| 16-06 | `signal_names_12`（恰 12 项，无「放量脉冲」） | `signal_names_all_12_locked`、`signal_names_12_exact` | G08：`signal_names.json` 12 项逐字一致 |
| 16-07 | `intensity_score.score_spaced_name`（带空格名归一化） | `normalize_signal_name_spaces`、`signal_names_all_12_locked` | G08：带空格名得分 `3` 与无空格名一致 |
| 16-08 | 不适用（顺延 D8 登记） | `macd_len_less_than_2window_none`（注入柱序列路径） | G16：零新增 crate；柱序列由 `fixture.json` 注入 |
| 16-09 | `intensity_score` 15 条均带 `excluded_section="quant_engine.py:435-486"` | `score_weights_9_branches_and_clamp` | G08：parity 逐条校验 `neutral_ta=true` 与 `excluded_section`，辅助段不做 |
| 16-10 | `intensity_score` 15 条（9 权重 + `clamp` 上/下界 + 带空格名 + 组合） | `score_weights_9_branches_and_clamp` | G08：`score_empty=0` / `score_short=0` / `score_all_nine=2` / `score_clamp_up=5` / `score_clamp_down=-5` 全过 |
| 16-11 | 不适用（新增能力，无可对拍基准） | `insert_quant_alert_9_columns`、`insert_quant_alert_2_indexes`、`insert_quant_alert_readback`、`quant_log_default_disabled` | G14：`idx_qlog_symbol` / `idx_qlog_time` 存在；`store.rs` 零改动 |
| 16-12 | `cache_parse` 6 条（含恰好 86400 / 86401、跨自然日） | `cache_expiry_strictly_greater`、`cache_24h_sliding_not_natural_day`、`cache_parse_non_finite_removed`、`cache_parse_bad_key_skipped`、`cache_parse_legacy_timestamp` | G08：`expired_count` / `skipped_bad_keys` / `last_signal_time` / `signal_states` 逐字段零容差全过 |
| 16-13 | `report_triggers` 7 条（11:35 / 15:05 / 15:35 / 15:36 / 周末 / 已生成 / 未来 marker） | `report_1135_morning`、`report_1505_afternoon`、`report_1535_right_boundary`、`report_1536_outside_and_weekend`、`report_already_generated_dedup` | G08：`triggered` / `report_key` / `skip_reason` / `next_marker` 逐字符全过 |
| 16-14 | `report_triggers.report_1135_morning`（`should_export` 会判窗外） | T02 复盘 5 个单测、`check_and_trigger_reports` 注入 `DateTime<FixedOffset>` | G08；`schedule.rs` 零 diff、不调用；`calendar.rs` 两个 `pub(crate)` 函数同 crate 复用 |
| 16-15 | `push_decisions`（`now=1000.0` 注入）/ `report_triggers`（`now` 字符串注入） | T02 防抖 7 + 复盘 5 单测 | G08：5 类 `(allow, reason_text, placeholder)` 与 7 类复盘判定逐字符零容差全过 |
| 16-16 | 12 类 golden 全量（52 条 / 逐字段 127 项） | `emit_writes_stage4_signals_json`、`pipeline_matches_golden_in_memory` | G07（captured_warnings=0）/ G08（611 PASS / 0 SKIP / 0 FAIL）/ G09（删除实验 `exit 1`、13 FAIL、0 SKIP）/ G10（默认含 emit `exit 0`、产物重新生成） |
| 16-17 | `signal_names_12`；`config` 31 字段；`lib.rs` 11 mod / 12 组 `pub use` | `field_count_some_31`、`serde_roundtrip_31_fields`、`default_8_quant_fields`、`parse_cli_quant_log` | G02/G04/G06：`Some(31)` 生效；既有 9 个 `CliAction` 变体与 6 个 `parse_cli` 单测不回退 |
| 16-18 | `divergence_text` / `signal_records` / `merge_signals`（payload 结构） | `dry_run_clean_dispatch_text_exact`、`dry_run_webhook_payload_structure`、`dry_run_channel_disabled`、`dry_run_emitted_false_and_no_http` | G13/G15/G17：第十五节 `:245-276` 10 条逐字零改动；第十六节以 `## 十六、` 追加于其后 |

> 实跑结论：G07 12 类 golden / 52 条（`source="python_truth"`、`captured_warnings=0`）；
> G08 `通过 611 / 跳过 0 / 失败 0`（默认强制重新发射）；G09 `--no-emit` 删除实验
> `exit 1` / 13 FAIL / 0 SKIP（未把 `check(False)` 降级为 skip）；G10 默认含 emit `exit 0`、
> 产物重新生成 53 个 case。容差：纯算术 `1e-9`，文本 / 枚举 / int / 信号名 / bool 零容差，未放宽。

### 16.B 实现侧编译强制偏差（在 §9.2 定稿文本之外登记，均为真实编译事实）

| # | 设计标注 | 编译 / lint 根因 | 实际修正 | 影响 |
|---|---|---|---|---|
| 1 | `lib.rs` 直接重导出 `PriceInfo` | `E0252`：与 `calc::PriceInfo` 同名冲突 | 重导出层别名 `PriceInfo as QuantPriceInfo`（`quant.rs` 内类名不变）；`main.rs` 用 `stock_core::QuantPriceInfo` | 仅导出名变化，结构体与签名零改动 |
| 2 | `VolumePulse` derive `Copy` | `E0204`：字段 `pulse_text: Option<String>` 不实现 `Copy` | 去掉 `Copy` derive | 语义不变；`Clone` / `PartialEq` / `Serialize` 保留 |
| 3 | `sort_signals(signals: &mut Vec<SignalRecord>)` | G03 `clippy -D warnings` 的 `clippy::ptr_arg`（§3.4 设计签名） | 改为 `&mut [SignalRecord]`（按「定位根因、不加 `#[allow]` 掩盖 lint」） | 行为等价；全部调用点传 `&mut Vec` 自动解引用为切片，`sort_by_key` 稳定排序不变 |

> **Round 1 订正（2026-11-06）**：原「另登记 2 项真源实读差异」中的 ① **升级为
> 「确定性行为不等价 → 已修正」**，不再是单纯的文案标注差异（详见下表与 16.C）。
>
> | # | 项 | 修正前 | 修正后 | 证据 |
> |---|---|---|---|---|
> | Q-23 | `format_history_text` / `merge_signals_text` | `HistoryEntry { win_rate, avg_profit_pct }`；`format_history_text` 产出「历史复盘」；`merge_signals_text` 在 history 非空时把「历史复盘」追加进 `cycle_info` | `HistoryEntry { time, name }`；`format_history_text` 逐字对齐真源 `alert_text.py:14-20`「今日轨迹」（取最后 5 条、`" → "` 连接、空则 `""`）；新增 `format_backtest_stats` / `BacktestStats` 对齐 `:35-42`「历史复盘」（`total_signals >= 3` 门槛 + 三档 icon）；`merge_signals_text` 的 history 分支追加「今日轨迹」，与真源 `:104-115` 逐字符一致 | 新增 6 条真源 golden + 6 个 Rust emit case + 5 个 Rust 单测；见 16.C |
>
> ② `_truth_volume_pulse` 标注订正：**并非「逐行转录」**，而是按真源
> `quant_indicators.py:367-371` 4 行语义**等价重写 + 字段映射**（真源无独立纯函数；
> `volume_ratio` / `pulse` → golden 的 `volume_ratio` / `is_pulse` / `pulse_text`）；
> 额外 `pd.isna(vol_avg20)` 保护为**有意增强**（真源无该保护，避免 NaN 比较）；
> 刻意不调用 `calculate_comprehensive_indicators`（其内部 `try...except` 会静默吞异常
> 打 WARNING，§8.6 假 golden 陷阱）。等价性已由 QA 独立重算 4/4 MATCH 验证；
> 本轮函数体零改动，4 条 volume golden 的值与 `volume_pulse.json` SHA-256
> （`d3664415…`）保持不变，逻辑未动。
>
> ③ `gen_stage4_golden.py` 的 `STOCK_ROOT` / `sys.path.insert` **仅作辅助定位与打印**；
> 真源模块实际由 venv editable install finder
> （`__editable___stock_monitor_4_10_0_finder.py:9` 的 `MAPPING`）解析。import 逻辑与
> 「真源不可导入直接 `exit 1`、无 fallback」**零改动**（QA 的 CF1b 已证 `exit 1`）。

> 环境 `[WARN]` 登记：Windows 并发删除 incremental lock 时偶发
> `warning: error deleting lock file for incremental compilation session directory ... (os error 5)`；
> G03 用 `CARGO_INCREMENTAL=0` 后零 warning，`cargo check -p stock-core` 亦零 warning，
> 编译 / 测试 / parity 结论不受影响。

### 16.C Q-23 Round 1：新增对拍 case 与覆盖缺口补齐（2026-11-06）

> **覆盖缺口**：Round 1 前 `merge_signals` 的 2 条 golden 均传 `history_list=None`，
> 原 611 PASS **未覆盖** `merge_signals_text` 的 history 非空分支，因而没能发现
> Q-23 的确定性行为不等价。本节 6 条新增 case 全部为 **Python 真源函数真实调用**。
>
> | 新增 case（`merge_signals.json`） | 真源函数 / 行号 | 验证内容 |
> |---|---|---|
> | `today_track_nonempty` | `format_history_text` / `alert_text.py:14-20` | 6 条截断到后 5 条、`" → "` 连接、`"\n今日轨迹："` 前缀 |
> | `today_track_empty` | `format_history_text` / `:14-20` | 空列表返回 `""` |
> | `merge_with_history` | `merge_signals_text` / `:45-123`、`:104-115` | history 非空时 `cycle_info` 逐字符追加「今日轨迹」 |
> | `backtest_stats_icon_bolt` | `format_backtest_stats` / `:35-42` | `wr=50` → ⚡ 档 |
> | `backtest_stats_icon_warn` | `format_backtest_stats` / `:35-42` | `wr=30`、负均益 → ⚠️ 档 |
> | `backtest_stats_below_threshold` | `format_backtest_stats` / `:35-42` | `total_signals=2 < 3` → `""` |
>
> 原 `history_text_nonempty` 保留：golden 来自真源 `format_backtest_stats`，Rust 侧由
> 新增 `format_backtest_stats` 产出，逐字符一致（✅ 档 / `wr=62`）。6 条新 case 均带
> `source="python_truth"` / `truth_ref` / `no_swallowed_exception`；
> `parity_stage4_signals.py` 用 `Q23_REQUIRED_CASES` 显式锁定 6 个 case 的**存在性**与
> **逐字段比对完成**，并加「`cycle_info` 含『今日轨迹』且不含『历史复盘』」的语义反向守卫
> （防止「两侧都错但一致」的假对拍）；删除实验分支同样点名这 6 个 case 并 `check(False)`。
> `stock-core/tests/stage4_signals.rs` 同步新增 2 个 `#[test]`、`run_in_memory_assertions`
> 追加 2 条语义断言、emit 产物 case 数门槛 `52 → 58` 并锁定 6 个新 case 名。
> `lib.rs` 追加 `format_backtest_stats` / `BacktestStats` 重导出（既有 11 mod / 12 组
> `pub use` 起始行零删除）。
>
> 16.A 证据索引中的「52 条 / 611 PASS」为 **Round 1 前的历史实跑记录**，保留不改；
> Round 1 后的实测计数见 Round 2 回归报告。第十五节 10 条与 §9.2 的 18 条定稿文本
> 均逐字零改动。


## 17. 阶段 5 长尾增量契约（纯 LF 追加；§14 / §15 / §16 逐字零改动）

本节为 `stock_monitor → Rust` 迁移阶段 5（长尾）的增量约定。§14（10 条）、§15（10 条）、
§16（18 条 + 16.A/16.B/16.C）逐字零改动；本节全部内容以 LF 换行追加，文件整体 CRLF=0 / 裸 CR=0。
本节条款编号 17-01 ~ 17-20，共 20 条。

**条款 17-01 · 第十七节追加口径与既有章节冻结（Q27 已裁决批准追加）** 【分类：实现约定】
Q27 已由主理人裁决：批准本阶段追加第十七节，且必须追加、不顺延；R3 的「契约零改动 / 第十七节顺延」
默认建议作废。第十七节由 **team-lead 在阶段 5 收口、全量门禁跑绿后统一以纯 LF 追加**到文件末尾，
落笔即照抄本节 17-01 ~ 17-20 定稿文本，不得插入、改写、重编号 §14 / §15 / §16 的任何字符。
§14 / §15 / §16 **逐字零改动**，由 `git show HEAD:docs/endpoint-contract.md` 前缀逐字比对 +
字节级 `CRLF=0 / 裸 CR=0` 复核守护（G19）。追加前 52504 bytes 是开工/A31 交付时点快照、非永久不变量；
`.gitattributes` 单行 `docs/endpoint-contract.md text eol=lf` 已由 A31 交付，**正是追加时生效**，
永久固化 LF，禁止全仓 renormalize；`check_publish_ready.py` 不硬编码字节数，纯 LF 追加后仍 exit 0。
追加后契约文件合法进入 `git status` modified 列表（预期、非违规），`.gitattributes` 始终未修改。

**条款 17-02 · 本轮闭环范围、「四零」终点与 B/C 类口径** 【分类：实现约定】
阶段 5 的终点是确定性文本 / JSON / 内存 SQLite / GBK 字节，延续「零 HTTP、零凭据、
不写 Python 侧生产库、不启后台线程」四零红线。A 类 31 项（A01~A31）全部闭环：
其中 A31 已由发布准备侧实跑交付、本轮只做门禁复核。B 类 12 项保持显式开关且默认 false，
真实外发需用户拍板；C 类 16 项只登记不执行（含 PNG 绘制、Qt 弹窗、写 Python 生产库、
git push / Release / cargo publish 等物理不可完成项）。零新增 workspace member。

**条款 17-03 · L2 内部一致性验收边界（不进 Python golden）** 【分类：验收口径】
A25 / A26 / A27 属「Rust 内部一致性」层：两个 epoch 秒纯函数的结果由
`stock-core/tests/stage5_time_cn.rs` 用 chrono UTC+8 逐值对拍，不进入
`gen_stage5_golden.py` 的 Python 真源 golden，也不得声称「对齐 Python 真源」。
固定 epoch 样本覆盖 `57600`（16:00 UTC 次日起算）边界、`unwrap_or(0)` 退化与负 secs 取模语义。

**条款 17-04 · 统一时间源与 chrono 对拍基准（Q9 升级 / Q10 / 主理人裁决 1）** 【分类：架构约定】
`utc8_ymd_from_epoch_secs(secs: i64) -> String` 与 `hhmm_from_epoch_secs(secs: i64) -> String`
统一实现于 `easyquotation/src/time_cn.rs`（唯一底层 crate，零循环依赖），
`easyquotation` 无 chrono，故原样抽纯既有 `civil_from_days` + `57600` bump 算法并保留
`unwrap_or(0)` 退化。`eastmoney.rs::today_ymd_cn()` 与 `stock-app/src/app.rs::now_hhmm()`
改为薄包装调用，行为逐字符零变化；`calendar.rs::cn_offset()` 保持 `pub(crate)` 一行不改，
`jsl.rs:170-175` / `sina.rs:29-34` 缓存时间戳一行不改。
**Q10 明确：A27 的对拍基准是 chrono UTC+8，不是 Python 真源。**
负 `secs` 的取模/整除语义与 `u64` 实现不同，登记为契约边界，不进 golden。

**条款 17-05 · A13 `.replace("v","")` 全局替换真源缺陷** 【分类：真源缺陷登记】
`checker.py` 中 `tag_name.replace("stock_monitor_", "").replace("v", "")` 是**全局替换**，
会把版本号内部的字母 `v` 一并删除（如 `"1.0.dev1"` → `"1.0.de1"`）。
Rust 侧 `normalize_tag_name` / `compare_pep440_strings` 必须**逐字复刻该缺陷行为**用于 golden 对拍，
本轮**不修正真源**、不把「修正版」当作对齐结果；缺陷仅在此登记，留待后续版本由用户拍板。

**条款 17-06 · Q21 / A10 图表数据规格纯逻辑，不生成 PNG** 【分类：范围约定】
A10 只抽取 `wave_chart.py` 的图表数据规格纯逻辑：`MAX_PLOT_LEN=80` 的 `plot_len`、
`valid_swings` 过滤、`WAVE_LABELS` 标签序列、斐波那契颜色表与 `info_text` 的
**确定性文本 / JSON**。`build_chart_spec` 的产物是 `WaveChartSpec` 结构体，不含任何图像字节。
PNG 绘制、`matplotlib` / `mplfinance` 渲染、Qt 弹窗均归 C 类登记不执行，
本轮不为其设计实现步骤或 golden。

**条款 17-07 · Q21 / A11 零副作用纯逻辑抽取与 `store.rs` 末尾追加** 【分类：范围约定】
A11 只抽取 `wave_prediction_service.py:22-356` 的零副作用纯逻辑：8 条 SQL 文本常量、
`profit_loss_pct`、`success_rate`、`round(..., 2)`、14 列映射、空表统计全 0。
`wave_predictions` 表 DDL 已在 `store.rs:96-114`，新增 `wave_*` 访问函数
**只允许追加在 `store.rs` 物理末尾**；`SCHEMA` / `UPSERT_SQL` / `search()` 一行不改。
写 Python 侧生产库、UPSERT 到 `stock_codes.conf` 均归 C 类，本轮不执行。

**条款 17-08 · A11 SQL 文本、时钟注入与内存 SQLite 不写生产库（主理人裁决 8）** 【分类：验收口径】
`UNVERIFIED_SQL` 等 8 条 SQL 常量逐字符复刻真源，**保留 `datetime('now', ?)` 原样**，
不因可注入时钟而改写 SQL 文本；确定性由极端固定 `prediction_time` 样本
（`2000-01-01` / `2999-12-31`）保证。`verify_prediction` 的
`datetime.datetime.now().isoformat()` 由 `now_iso: &str` 参数注入，两侧
`verification_time` 逐字符一致。Rust 侧使用 `rusqlite::Connection::open_in_memory()`，
golden 侧使用 `sqlite3.connect(":memory:")`，**均不打开、不写入 Python 侧生产库**。

**条款 17-09 · A19 BAT/VBS GBK 编码口径与禁止自证循环（主理人裁决 4）** 【分类：防假对拍】
真源 BAT `installer.py:137` / VBS `:158` 均以 `encoding="gbk"` 写文件，`_bat_escape`（`:10-16`）
只把 `%` → `%%`。**BAT 模板（`:84-134`）命令正文为 ASCII，但 8 条 `::` 注释
（`:87/:102/:106/:109/:115/:118/:121/:127`）含汉字与全角标点 `（` `）` `：`，
共 69 个去重非 ASCII 字符 / 89 次出现，故中文注释按 GBK 落盘；VBS 模板字面（`:155`）为纯 ASCII，
其非 ASCII 仅来自注入的中文 `bat_path`。** 两处 `UnicodeEncodeError` 失败分支
（BAT `:139-141`、VBS `:160-162`）真源均捕获后 `return False`，不得推导出「无需 GBK / 无编码失败分支」；
Rust 侧以 `Stage5Error::GbkUnmappable(ch)` 对齐。
golden 侧从真源源码真实读取模板文本并 `str.encode("gbk")` 生成 `bat_gbk.bin` / `vbs_gbk.bin`；
Rust 侧用 UTF-8 模板常量 + **至少覆盖**「模板注释汉字 + 全角标点 + fixture 注入中文路径样本」的
静态 GBK 双字节映射表 `GBK_MAP` **自行编码**（`encode_gbk`）。
**禁止 Rust 侧 `include_bytes!` / `include_str!` / `fs::read` 读取 golden 字节后原样输出**（自证循环）。
映射表来源在 golden 侧 `gbk_map_source.json` 登记 **81 个去重非 ASCII 字符**（模板 69 /
注入路径 19 / 重叠 7），逐字符由真源 Python `codecs 'gbk'` 求值并带 `origin` 标注，
属常量数据而非答案本身。**81 是该登记数与 Rust 侧必须覆盖的最小字符集合，
不是 `GBK_MAP.len()` 的断言；Rust 侧允许超集，门禁只断言 81 个必需字符全部可查到。**
parity 逐字节比对并实跑删除实验 / 反事实
（改错映射表 1 字节必须 FAIL、改真源模板 1 字符 golden 必须变化）。

**条款 17-10 · 五重防假对拍与真源真实调用口径** 【分类：验收口径】
`gen_stage5_golden.py` 必须真实 import `D:\code\stock` 真源，禁止 `except ImportError` 后本地重算兜底、
禁止逐字转录真源函数体；模块不可导入即 `exit 1`。数值 golden 直调纯函数，绕开
`analyze_and_record` / `record_prediction` / `WaveChart.generate` / `_fetch_hk_stocks` 四个吞异常容器；
`captured_warnings` 必须为 0（默认无白名单）。`parity_stage5_longtail.py` 默认以
`STAGE5_EMIT=1` **强制重新发射** Rust 产物，产物顶层 `source = "rust_emit"`；
删除实验 `--no-emit` 在产物缺失时必须 `exit 1`。固定构造数据禁用 `np.random`、
禁用当前日期 / 网络 / 环境变量决定输入；逐字段容差为整数·字符串·枚举·字节零容差、
浮点 `abs(a-b) <= 1e-9`、字段集合必须完全相等。

**条款 17-11 · A28 文档告警口径（禁止 `#![warn(missing_docs)]`，主理人裁决 2）** 【分类：实现约定】
不得在任何 crate 根添加 `#![warn(missing_docs)]`：既有约 8304 行 pub 项会全量告警，
使 `CARGO_INCREMENTAL=0 cargo clippy --all-targets -- -D warnings` 必然失败。
替代口径：新增 M1~M11 模块每个 pub 项带 `///` 文档注释、补 crate 级 `//!`，
并以 `cargo doc --no-deps` 相对 HEAD 基线**新增警告数 = 0** 作为门禁（G07）。

**条款 17-12 · 新增能力无可对拍基准与 `documentation` 订正（裁决 3）** 【分类：验收口径】
A23（新股退市判定 / 代码表 diff）、A25~A30 属「新增能力或文档/发布能力无可对拍基准」层：
只验确定性输出、Rust 离线单测与静态检查，**不声称对齐 Python 真源**，不构造伪 golden。
`easyquotation/Cargo.toml:7` 的 `documentation` 原值错指上游 Python 项目
`https://github.com/shidenggui/easyquotation`，本轮**保留键并改值**为
`https://docs.rs/easyquotation`（与 `check_publish_ready.py` 既有断言自洽）；
`repository` / `homepage` 因仓库无 remote **不填、不编造**，在 `docs/VERSIONING.md`
列为「发布前待用户补 remote」。

**条款 17-13 · A30 `[BLOCKED-BY-USER]` 与 `easyquotation` 独立 package（裁决 5）** 【分类：发布阻塞】
仅 `easyquotation` 可单独 `cargo package`（A28 后 `--list` 为 25 项，含 `README.md`、不含 `LICENSE`）。
`stock-core` / `stock-app` / `pyeasyquotation` 因 4 处 path 依赖无 version
（`stock-core/Cargo.toml:10`、`stock-app/Cargo.toml:13-14`、`pyeasyquotation/Cargo.toml:13`）
本轮**不修不改**，只由 `scripts/check_publish_ready.py` 如实列出并标 `[BLOCKED-BY-USER]`，
**不计 FAIL、不阻塞 exit 0**。禁止为通过 package 而擅自给 path 依赖加 version
（会改动 `Cargo.lock` 与已验收行为）。

**条款 17-14 · 发布元数据、双时点打包基线、A31 字节级固化与版本不 bump** 【分类：实现约定】
4 份 `Cargo.toml` 的 `[package]` 段只把原有空行替换为 `readme = "README.md"`，**净增 0 行**，
因此 4 处 path 依赖行号（开工时点引用）仍精确有效；`easyquotation` 原有 `keywords` / `categories` 保留，
其余 3 个 crate 本轮**不补** `keywords` / `categories`。A28 范围按主理人白名单收敛为：
4 份 `readme` + per-crate README + 订正 `documentation`；`repository` / `homepage` 不填，
在 `docs/VERSIONING.md` 列为待用户补 remote 第 2 条。
**双时点打包基线**：`cargo package --list` 开工时点 **22 项**（不含 README/LICENSE）→
A28 落地后 **25 项**（含 `README.md`、仍不含 `LICENSE`），**A30 验收以 25 项为基线**；
`52504 bytes / 契约未修改 / 22 项 / status 12 项` 均为时点快照、非永久不变量。
`easyquotation/src/assets/stock_codes.conf`（5613 行）以 **`include_str!` 编入 crate 并随
`cargo package` 发布属预期行为**，不得当作误打包或零 diff 违规，本轮对该文件一行不改。
A31 `.gitattributes` 单行 `docs/endpoint-contract.md text eol=lf` 已交付，
`git ls-files --eol` 为 `i/lf w/lf attr/text eol=lf`；契约文件追加第十七节前为
52504 bytes / CRLF=0 / 裸 CR=0，追加后仍 CRLF=0 / 裸 CR=0。
4 份 `version = "0.1.0"` 保持不 bump（Q12），`env!("CARGO_PKG_VERSION")` 行为不变。
`check_publish_ready.py` 实跑 38 断言 / 0 FAIL / 4 `[BLOCKED-BY-USER]`。

**条款 17-15 · A21 `zhconv` 繁简有意偏差（golden 限已简体 / ASCII）** 【分类：验收口径】
`data/fetcher.py` 的 HKEX 名称经 `zhconv` 做繁简转换，Rust 侧 `strip_st_prefix` / `build_pinyin`
不做等价转换，二者存在**有意偏差**。本轮 golden 输入**限定已简体中文或纯 ASCII 名称**，
不构造繁体输入、不对拍繁体输出；该偏差在此登记，不视为 parity 失败。
「对齐哪一段（HKEX 下载解析 + UPSERT 已有可对拍）/ 新增哪一段（新股退市判定无可对拍）」
按 R2 §1.4 订正 11 执行。

**条款 17-16 · `stage5-` 命名空间与 13 个 `CliAction` 冻结（Q26）** 【分类：接口约定】
阶段 5 新增 CLI 动作统一使用 `stage5-` 命名空间，命名一次性定稿为
`--stage5-wave` / `--stage5-dry-run` / `--stage5-parity-emit` / `--stage5-publish-check`。
本轮按 PRD R2 §2.6「预留即不新增」执行：**只预留命名，不新增 `CliAction` 变体**。
`stock-app/src/main.rs` 既有 13 个 `CliAction`（`Gui` / `Once` / `Stats` / `ExportStats` /
`ExportCsv` / `ExportHistory` / `PushDryRun` / `TriggerExport` / `Help` / `QuantScan` /
`QuantDryRun` / `QuantParityEmit` / `QuantLog`）的**语义与分支顺序一行不改**，
`--help` 输出仍为 13 个动作（G24）。

**条款 17-17 · 静态零网络断言范围限定（裁决 7）** 【分类：实现约定】
静态零网络断言**只扫描 M1~M11 这 11 个新增 / 改造模块文件**，
`reqwest` / `std::net` / `TcpStream` 调用命中必须为 0；`OFFICIAL_HOSTS`、HKEX URL 等
`http(s)://` 字面量属解析输入的字符串常量，以「常量数据 + 零网络调用」判定合规。
**不扫描** `easyquotation` 既有数据层（`http.rs` / `sina.rs` / `eastmoney.rs` 的 `reqwest`
属阶段 0~4 已验收行为），避免误报（阶段 4 `VERIFY.md:598` 的 0 命中为「生产区推送模块」口径）。
B 类真实外发开关默认 false，零 HTTP / 零凭据。

**条款 17-18 · 真源真实 import、R22 关闭与既有 INFO 初始化日志** 【分类：验收口径】
固定 venv `D:\code\stock\.venv\Scripts\python.exe`（3.13.17）已实跑验证 11 个真源模块
（`wave_analyzer` / `wave_report` / `wave_prediction_service` / `version` /
`core.app_update.{checker,downloader,installer}` / `updater` / `log_cleaner` / `fetcher` /
`data.stock.stock_updater`）逐个真实 import 全 OK，pandas 3.0.2 / numpy 2.2.6 /
packaging 26.0 / openpyxl 3.1.5 / zhconv / matplotlib 3.10.9 / mplfinance 0.12.10b0 零缺失，
**R22（pandas/numpy 2.x 兼容）标记「已实跑关闭」**。import 真源会输出既有初始化 INFO
（「使用配置目录」「股票数据服务 / 数据库连接池 / 股票数据库初始化完成」），
这是 Python 真源 import 的既有行为、**不是本轮新引入的生产写入**；golden 按需延迟 import
子模块以减少该类副作用，parity 报告单列「真源侧既有初始化日志」，
**不得据此把 A 类误判为「零副作用已破」**。`captured_warnings = 0` 约束不变
（warnings 捕获 ≠ INFO 日志）。

**条款 17-19 · Q8 对 §14 第 10 条「三套并存」的过时订正** 【分类：历史订正】
§14 第 10 条原文记载「三套并存：`eastmoney.rs` 固定 +8、`dark.rs` chrono、
`app.rs::now_hhmm()` 手写 `+8*3600`」并写「统一实现留阶段 5」。该描述在阶段 5 收口后
已成为历史状态：按主理人裁决 1，两个 `*_from_epoch_secs` 已统一到
`easyquotation/src/time_cn.rs`，`eastmoney.rs` 与 `app.rs` 均改为薄包装且行为逐字符零变化，
`calendar.rs::cn_offset()` 保持 `pub(crate)` 不改。
**§14 第 10 条逐字零改动**，本条仅作订正说明，不构成对 §14 的编辑授权。

**条款 17-20 · 零新增依赖、workspace 冻结与不回退基线（Q13 / 裁决 6）** 【分类：红线】
零新增第三方 crate、零新增 workspace member（仍 4 member）、4 份 `Cargo.toml` 的
`[dependencies]` / `[dev-dependencies]` 一行不改、`Cargo.lock` 零新增包零改写。
不回退基线：Rust `266 passed / 0 failed / 9 ignored`、stage3 parity `73 / 0 / 0`、
stage4 parity `673 / 0 / 0`、Python pytest `752 / 3`、`check_contract.py`
`3 源 / 114 键 / 6 约束`；阶段 5 新增 golden/parity `246 / 0 / 0` 与 102 个 Rust 离线单测。
严禁通过放宽容差、跳过 case、给 path 依赖加 version、加 `#![warn(missing_docs)]`
或全仓 renormalize 来「过门禁」。

**条款 17-21 · P0-1 收盘导出接线：挂 worker loop 轮询替代 schedule.rs 常驻线程** 【分类：有意偏差】
总经理原指令为「在 schedule.rs 加常驻检查线程」驱动收盘导出。实际实现改为把
`CloseExportDriver` 状态机挂到 `stock-app/src/app.rs::spawn_worker` 现有 loop，每 60s
节流调用一次 `tick()`（内部走 `stock_core::should_export_now` + `CloseExportState`），
不新起后台线程。偏差理由：①复用现有 worker loop、零新增线程；②功能语义与常驻 60s 检查
一致（`CLOSE_WINDOW_CHECK_INTERVAL_SECS=60`）；③对拍全绿——stage4 673 PASS / stage5
1864 PASS、CLI 零回退；④规避 `scripts/parity_stage5_longtail.py` 的「不启后台线程」静态
守卫（独立线程方案会踩守卫、把对拍打红）。此偏差经总经理裁决采用（2026-11-24）。
产物作业链聚合于 `stock-app/src/export_jobs.rs::run_close_export_job`，逐字对齐
`main.rs::run_trigger_export` 的 B→C→A→推送构造链，推送凭据位仍恒 false、不发 HTTP。
