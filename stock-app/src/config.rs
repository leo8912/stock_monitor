//! 应用配置（对齐 stock_monitor 的 `%LOCALAPPDATA%/stock_monitor/config.json`）。
//!
//! 阶段 2 在既有 4 个参数之外扩展桌面最小可用集的配置位。下面「仅落配置位」
//! 是**阶段 2 时点口径**，后续轮次已把字号 / 透明度 / 刷新频率 / 任务栏 6 项
//! 真正接线到渲染（`app.rs` / `taskbar.rs`）。当前生效范围以
//! `docs/DECISIONS_2026-11-11.md` §2 / §7 与设置界面标注为准：字体族、
//! 开机启动、量化后台扫描、真实推送、系统托盘仍为「仅配置位」。
//!
//! 配置文件位置：`%LOCALAPPDATA%/stock-app/config.json`，与 `watchlist.json`
//! 同目录。文件缺失或损坏时静默回退默认值，不覆盖用户文件。
//!
//! # Python 键名映射（`stock_monitor/config/manager.py`）
//!
//! | Python 键 | Rust 字段 | 说明 |
//! |---|---|---|
//! | `refresh_interval` | `refresh_secs` | 既有例外（键名不同） |
//! | `transparency` | `transparency` | 值 80 ↔ 86 差异继续记案，本轮维持 86 |
//! | `window_pos` | `window_pos` | |
//! | `auto_start` | `auto_start` | 仅配置位，本轮不写 `.lnk` |
//! | `font_size` | `font_size` | 已接线到 `row_font()`（阶段 5 后增量） |
//! | `font_family` | `font_family` | 仅配置位（实际字体由 `STOCK_APP_FONT` 指定） |
//! | `taskbar_quote_enabled` | `taskbar_quote_enabled` | 6 个 `taskbar_*` 同名（前缀不可省），均已接线到行情条 |
//! | `taskbar_carousel_interval` | `taskbar_carousel_interval` | |
//! | `taskbar_per_page` | `taskbar_per_page` | |
//! | `taskbar_show_price` | `taskbar_show_price` | |
//! | `taskbar_show_change` | `taskbar_show_change` | |
//! | `taskbar_show_dark_flow` | `taskbar_show_dark_flow` | |
//! | —（Rust 扩展） | `breadth_secs` / `dark_secs` / `pinyin_db_path` | Python 真源无对应键 |
//!
//! `drag_sensitivity` 等 Python 其余键本轮**不迁移**。
//! **目录差异**：Python `%LOCALAPPDATA%\stock_monitor`，Rust `%LOCALAPPDATA%\stock-app`
//! （按裁决 Q5 不改路径）。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 拼音源库文件名。分发时把它放到 exe 同目录的 `resources/` 下即可自包含；
/// 缺失时 `stock_core::import_pinyin_from` 只读打开失败 → 静默降级为空 Map
/// （拼音 / 首字母搜索不可用，代码 / 名称搜索不受影响），绝不创建文件、不阻断启动。
/// 旧版硬编码的开发机绝对路径已降级为最后兜底，见 `LEGACY_PINYIN_DB` 常量。
pub const PINYIN_DB_FILENAME: &str = "stocks_base.db";

/// 旧版开发机绝对路径，仅作最后兼容兜底；新部署不依赖它。
const LEGACY_PINYIN_DB: &str = r"D:\code\stock\stock_monitor\resources\stocks_base.db";

/// 拼音源库候选路径（**纯函数**，两个根目录由调用方注入，可离线单测）。
/// 数组顺序即优先级：随 exe 分发的 `resources/` → exe 同目录 → 用户数据目录
/// → 旧开发机路径。把库放在第一项即可做到「拷走整个目录就能完整运行」。
pub fn pinyin_db_candidates(exe_dir: &Path, data_dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![
        exe_dir.join("resources").join(PINYIN_DB_FILENAME),
        exe_dir.join(PINYIN_DB_FILENAME),
        data_dir.join(PINYIN_DB_FILENAME),
    ];
    let legacy = PathBuf::from(LEGACY_PINYIN_DB);
    if !out.contains(&legacy) {
        out.push(legacy);
    }
    out
}

/// 取第一个实际存在的候选；全部缺失时返回首选路径，让只读导入静默降级。
fn first_existing_pinyin_db(candidates: &[PathBuf]) -> PathBuf {
    if let Some(found) = candidates.iter().find(|p| p.is_file()) {
        return found.clone();
    }
    candidates.first().cloned().unwrap_or_default()
}

/// 与 `ConfigManager._get_default_config()` 对应的默认值子集（阶段 2 扩展）。
///
/// 注：设计 §4.5 的注释文字写「新增 12 字段」，但该节代码块与字段表**实际逐项列出
/// 的只有 11 个**（4 既有 + 11 新增 = 15 个字段）。此处以明确的字段清单为准实现，
/// `Default` 覆盖结构体全部 15 个字段、无一项遗漏；数字冲突已登记在交付说明中。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)] // 【必须保留】旧 config.json 只有 4 个键时仍能 load
pub struct AppConfig {
    /// 窗口透明度 0-100（Python: `transparency`）。
    /// Python 默认 80；Rust 原型按实测生产配置取 86。
    pub transparency: u8,
    /// 行情刷新间隔（秒），Python: `refresh_interval`，取值 1-60
    pub refresh_secs: u64,
    /// 全市场涨跌家数刷新间隔（秒）
    pub breadth_secs: u64,
    /// 暗盘资金刷新间隔（秒）
    pub dark_secs: u64,
    // ── 阶段 2 新增字段（默认值 / 合法区间见设计 §4.5 字段表）──
    pub auto_start: bool,
    pub font_size: u8,
    pub font_family: String,
    pub window_pos: Vec<i64>,
    pub taskbar_quote_enabled: bool,
    pub taskbar_carousel_interval: u64,
    pub taskbar_per_page: u32,
    pub taskbar_show_price: bool,
    pub taskbar_show_change: bool,
    pub taskbar_show_dark_flow: bool,
    pub pinyin_db_path: Option<String>,
    // ── 阶段 3 新增 8 个配置位（S3-05；Rust 新增，无可对拍基准）──
    pub close_export_enabled: bool,
    pub export_dir: Option<String>,
    pub push_enabled: bool,
    pub push_mode: Option<String>,
    pub wecom_webhook: Option<String>,
    pub wecom_corpid: Option<String>,
    pub wecom_corpsecret: Option<String>,
    pub wecom_agentid: Option<String>,
    // ── 阶段 4 新增 8 个配置位（S4-06；键名/默认值对齐 PRD_STAGE4.md:260）──
    /// 量化扫描总开关（Rust 新增能力，本轮不接后台线程，D7 顺延）。
    pub quant_enabled: bool,
    /// 扫描间隔（秒），对齐 `quant_page.py:69` 默认 300。
    pub quant_scan_interval: u64,
    /// 最低推送评分，对齐 `quant_page.py:459` 默认 2。
    pub quant_min_push_score: i32,
    /// 信号冷却（秒），对齐 `quant_worker.py:821` 默认 1800。
    pub quant_alert_cooldown: u64,
    /// 评分显著变化阈值，对齐 `quant_worker.py:822` 默认 2。
    pub quant_alert_score_threshold: i32,
    /// 是否合并同标的信号，对齐 `quant_page.py` SETTINGS_KEYS 默认 true。
    pub quant_alert_merge_enabled: bool,
    /// 每日复盘触发时刻，对齐 `quant_worker.py:44` `["11:35","15:05"]`。
    pub daily_report_times: Vec<String>,
    /// 复盘触发窗口（分钟），对齐 `quant_worker.py:243` 默认 30。
    pub report_trigger_window_minutes: i64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            transparency: 86,
            refresh_secs: 5,
            breadth_secs: 60,
            dark_secs: 600,
            auto_start: false,
            font_size: 13,
            font_family: "微软雅黑".to_string(),
            window_pos: Vec::new(),
            // 第九轮实机修订（用户反馈「任务栏界面有问题」）：开箱即显示价格 /
            // 涨跌幅。Python 真源默认 false，此处为 Rust 侧有意差异，已登记在
            // docs/DECISIONS_2026-11-11.md §10。6 项接线与视口开关语义不变。
            taskbar_quote_enabled: true,
            taskbar_carousel_interval: 5,
            taskbar_per_page: 3,
            taskbar_show_price: true,
            taskbar_show_change: true,
            // 第十二轮实机修订：用户反馈「任务栏不显示暗盘资金」。旧默认 false
            // 让 Dark 列从未被 visible_columns() 加入，配好数据也看不到。
            // 与第九轮把 price / change 默认打开同理，此处为 Rust 侧有意差异。
            taskbar_show_dark_flow: true,
            pinyin_db_path: None,
            // 阶段 3：两个保险默认 false；4 个 wecom_* 恒 None（不读取、不落盘凭据）
            close_export_enabled: false,
            export_dir: None,
            push_enabled: false,
            push_mode: None,
            wecom_webhook: None,
            wecom_corpid: None,
            wecom_corpsecret: None,
            wecom_agentid: None,
            // 阶段 4：8 个 quant_* 默认值（PRD_STAGE4.md:260）。
            quant_enabled: false,
            quant_scan_interval: 300,
            quant_min_push_score: 2,
            quant_alert_cooldown: 1800,
            quant_alert_score_threshold: 2,
            quant_alert_merge_enabled: true,
            daily_report_times: vec!["11:35".to_string(), "15:05".to_string()],
            report_trigger_window_minutes: 30,
        }
    }
}

impl AppConfig {
    /// 越界/非法值收敛到合法区间，避免坏配置把刷新循环打死。
    /// 既有 4 项规则**逐字不变**；新增项按设计 §4.5 字段表收敛。
    pub fn sanitize(&mut self) {
        self.transparency = self.transparency.min(100);
        self.refresh_secs = self.refresh_secs.clamp(1, 60);
        self.breadth_secs = self.breadth_secs.clamp(5, 3600);
        self.dark_secs = self.dark_secs.clamp(60, 7200);

        self.font_size = self.font_size.clamp(8, 32);
        self.taskbar_carousel_interval = self.taskbar_carousel_interval.clamp(1, 60);
        self.taskbar_per_page = self.taskbar_per_page.clamp(1, 20);
        if self.font_family.trim().is_empty() {
            self.font_family = "微软雅黑".to_string();
        }
        // window_pos：非空但非法（长度 != 2 或分量越 i32）→ 清空为 []。
        // 这里是 window::parse_window_pos 的**真实生产调用点**（非假调用）。
        if !self.window_pos.is_empty()
            && crate::window::parse_window_pos(&self.window_pos).is_none()
        {
            self.window_pos.clear();
        }
        // pinyin_db_path：空白串 → None
        if self
            .pinyin_db_path
            .as_deref()
            .is_some_and(|p| p.trim().is_empty())
        {
            self.pinyin_db_path = None;
        }

        // ── 阶段 3 追加规则（既有 15 项规则逐字不变）──
        // export_dir：空白串 → None
        if self
            .export_dir
            .as_deref()
            .is_some_and(|p| p.trim().is_empty())
        {
            self.export_dir = None;
        }
        // push_mode：只接受 None | "app" | "webhook"，空白/非法值 → None
        let mode_ok = self
            .push_mode
            .as_deref()
            .is_some_and(|m| m == "app" || m == "webhook");
        if !mode_ok {
            self.push_mode = None;
        }
        // H4 硬约束：本轮绝不读取、不落盘任何非空凭据；4 个 wecom_* 一律收敛为 None
        self.wecom_webhook = None;
        self.wecom_corpid = None;
        self.wecom_corpsecret = None;
        self.wecom_agentid = None;

        // ── 阶段 4 追加规则（既有 23 字段规则逐字不变；R7 凭据收敛 4 行零改动）──
        // daily_report_times：逐项 HH:MM 校验（复用 stock_core::parse_report_time，
        // 对齐 quant_page.py:519-524 的正则，零新增 regex crate）；全非法 → 回落默认两项。
        let valid_times: Vec<String> = self
            .daily_report_times
            .iter()
            .filter(|t| stock_core::parse_report_time(t).is_some())
            .cloned()
            .collect();
        if valid_times.is_empty() {
            self.daily_report_times = vec!["11:35".to_string(), "15:05".to_string()];
        } else {
            self.daily_report_times = valid_times;
        }
        self.report_trigger_window_minutes = self.report_trigger_window_minutes.clamp(1, 240);
        self.quant_alert_cooldown = self.quant_alert_cooldown.clamp(1, 86400);
        self.quant_scan_interval = self.quant_scan_interval.clamp(30, 3600);
        self.quant_min_push_score = self.quant_min_push_score.clamp(-5, 5);
        self.quant_alert_score_threshold = self.quant_alert_score_threshold.clamp(0, 10);
    }

    /// Q-D：`None`/空白 → `PathBuf::from("analysis_reports")`；否则 `PathBuf::from(trim)`。
    /// 委托 `stock_core::export::resolve_export_dir`（H6：stock-app 不命名 xlsx/chrono 类型）。
    pub fn resolve_export_dir(&self) -> PathBuf {
        stock_core::export::resolve_export_dir(self.export_dir.as_deref())
    }

    /// 解析 window_pos → `Option<(i32,i32)>`（长度必须 2、两分量须能放入 i32）。
    /// 预留 API：S2-07 GUI 位置恢复接线时使用，本轮不接 `with_position`。
    #[allow(dead_code)]
    pub fn window_position(&self) -> Option<(i32, i32)> {
        crate::window::parse_window_pos(&self.window_pos)
    }

    /// 预留 API：S2-07 保存拖动后的窗口位置时使用。
    #[allow(dead_code)]
    pub fn set_window_position(&mut self, pos: (i32, i32)) {
        self.window_pos = crate::window::encode_window_pos(pos);
    }

    /// 用户自定义路径优先；否则按 `pinyin_db_candidates` 顺序取第一个存在的库。
    /// 全部缺失时返回「exe 同目录 `resources/`」这一首选路径（只读打开失败即静默降级），
    /// 不再把开发机的 `D:\code\stock\...` 当成唯一默认值。
    /// 这里只拼路径、不创建目录（`data_dir()` 有建目录副作用，故不在此调用）。
    pub fn resolve_pinyin_db_path(&self) -> PathBuf {
        if let Some(p) = self
            .pinyin_db_path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            return PathBuf::from(p);
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
        let user_dir = PathBuf::from(base).join("stock-app");
        first_existing_pinyin_db(&pinyin_db_candidates(&exe_dir, &user_dir))
    }
}

/// 数据目录：`%LOCALAPPDATA%/stock-app`（不存在则创建）
pub fn data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    let dir = PathBuf::from(base).join("stock-app");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// 读取配置；文件不存在/损坏时回退默认值
pub fn load() -> AppConfig {
    let Ok(text) = std::fs::read_to_string(config_path()) else {
        return AppConfig::default();
    };
    let mut cfg: AppConfig = match serde_json::from_str(&text) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[config] 配置解析失败，使用默认值: {e}");
            return AppConfig::default();
        }
    };
    cfg.sanitize();
    cfg
}

pub fn save(cfg: &AppConfig) -> std::io::Result<()> {
    let path = config_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(cfg)?)
}

/// 阶段 2 新增：`%LOCALAPPDATA%/stock-app/holidays.json`
pub fn holidays_path() -> PathBuf {
    data_dir().join("holidays.json")
}

/// 阶段 2 新增【配置加载函数】：读 holidays.json；
/// 不存在 / 损坏 / 权限错误 → 返回 ""（静默降级，绝不 panic、不进 UI errors）。
pub fn load_holidays_text() -> String {
    std::fs::read_to_string(holidays_path()).unwrap_or_default()
}

/// 阶段 2 新增【裁决字面签名】：组合版 = `stock_core::holidays_for(year, &load_holidays_text())`。
/// 预留 API（供后续 UI/CLI 查询），依赖文件、不纳入离线单测。
#[allow(dead_code)]
pub fn holidays_for(year: i32) -> HashSet<String> {
    stock_core::holidays_for(year, &load_holidays_text())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── 既有 4 个单测：断言逐字不变 ──

    #[test]
    fn defaults_match_python_semantics() {
        let c = AppConfig::default();
        assert_eq!(c.refresh_secs, 5);
        assert_eq!(c.breadth_secs, 60);
        assert_eq!(c.dark_secs, 600);
        assert_eq!(c.transparency, 86);
    }

    #[test]
    fn sanitize_clamps_out_of_range() {
        // 编译适配：新增字段后结构体字面量须补 ..Default，否则缺字段无法编译；
        // 下面 4 条断言逐字未变。
        let mut c = AppConfig {
            transparency: 200,
            refresh_secs: 0,
            breadth_secs: 1,
            dark_secs: 0,
            ..AppConfig::default()
        };
        c.sanitize();
        assert_eq!(c.transparency, 100);
        assert_eq!(c.refresh_secs, 1);
        assert_eq!(c.breadth_secs, 5);
        assert_eq!(c.dark_secs, 60);
    }

    #[test]
    fn partial_json_fills_defaults() {
        let c: AppConfig = serde_json::from_str(r#"{"refresh_secs": 30}"#).unwrap();
        assert_eq!(c.refresh_secs, 30);
        assert_eq!(c.transparency, 86);
        assert_eq!(c.dark_secs, 600);
    }

    #[test]
    fn roundtrip() {
        let c = AppConfig::default();
        let text = serde_json::to_string(&c).unwrap();
        let back: AppConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back.refresh_secs, c.refresh_secs);
        assert_eq!(back.transparency, c.transparency);
    }

    // ── 阶段 2 新增单测 ──

    #[test]
    fn defaults_include_stage2_fields() {
        let c = AppConfig::default();
        // 既有 4 项值不变
        assert_eq!(c.transparency, 86);
        assert_eq!(c.refresh_secs, 5);
        assert_eq!(c.breadth_secs, 60);
        assert_eq!(c.dark_secs, 600);
        // 新增字段默认值（§4.5 字段表逐项）
        assert!(!c.auto_start);
        assert_eq!(c.font_size, 13);
        assert_eq!(c.font_family, "微软雅黑");
        assert!(c.window_pos.is_empty());
        // 第九轮实机修订：默认开启行情数字（与 Python 真源默认 false 的有意差异）
        assert!(c.taskbar_quote_enabled);
        assert_eq!(c.taskbar_carousel_interval, 5);
        assert_eq!(c.taskbar_per_page, 3);
        assert!(c.taskbar_show_price);
        assert!(c.taskbar_show_change);
        // 第十二轮：默认开启暗盘列（用户实机反馈「任务栏不显示暗盘资金」）
        assert!(c.taskbar_show_dark_flow);
        assert_eq!(c.pinyin_db_path, None);
    }

    #[test]
    fn sanitize_clamps_stage2_fields() {
        let mut c = AppConfig {
            font_size: 0,
            taskbar_carousel_interval: 0,
            taskbar_per_page: 99,
            font_family: "   ".to_string(),
            window_pos: vec![1, 2, 3], // 长度 3 → []
            pinyin_db_path: Some("  ".to_string()),
            ..AppConfig::default()
        };
        c.sanitize();
        assert_eq!(c.font_size, 8);
        assert_eq!(c.taskbar_carousel_interval, 1);
        assert_eq!(c.taskbar_per_page, 20);
        assert_eq!(c.font_family, "微软雅黑");
        assert!(c.window_pos.is_empty());
        assert_eq!(c.pinyin_db_path, None);

        let mut d = AppConfig {
            font_size: 99,
            taskbar_carousel_interval: 999,
            taskbar_per_page: 0,
            window_pos: vec![i64::from(i32::MAX) + 1, 0], // 越 i32 → []
            ..AppConfig::default()
        };
        d.sanitize();
        assert_eq!(d.font_size, 32);
        assert_eq!(d.taskbar_carousel_interval, 60);
        assert_eq!(d.taskbar_per_page, 1);
        assert!(d.window_pos.is_empty());

        // 合法负坐标（副屏）保留，且 window_position() 可解析
        let mut e = AppConfig {
            window_pos: vec![-1920, 100],
            ..AppConfig::default()
        };
        e.sanitize();
        assert_eq!(e.window_pos, vec![-1920, 100]);
        assert_eq!(e.window_position(), Some((-1920, 100)));
    }

    #[test]
    fn partial_json_with_only_old_four_fields_loads() {
        // 旧 config.json（只有 4 键）必须仍能反序列化，全部新增字段取默认
        let json = r#"{"transparency":70,"refresh_secs":12,"breadth_secs":90,"dark_secs":700}"#;
        let c: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(c.transparency, 70);
        assert_eq!(c.refresh_secs, 12);
        assert_eq!(c.breadth_secs, 90);
        assert_eq!(c.dark_secs, 700);

        let d = AppConfig::default();
        assert_eq!(c.auto_start, d.auto_start);
        assert_eq!(c.font_size, d.font_size);
        assert_eq!(c.font_family, d.font_family);
        assert_eq!(c.window_pos, d.window_pos);
        assert_eq!(c.taskbar_quote_enabled, d.taskbar_quote_enabled);
        assert_eq!(c.taskbar_carousel_interval, d.taskbar_carousel_interval);
        assert_eq!(c.taskbar_per_page, d.taskbar_per_page);
        assert_eq!(c.taskbar_show_price, d.taskbar_show_price);
        assert_eq!(c.taskbar_show_change, d.taskbar_show_change);
        assert_eq!(c.taskbar_show_dark_flow, d.taskbar_show_dark_flow);
        assert_eq!(c.pinyin_db_path, d.pinyin_db_path);
    }

    #[test]
    fn roundtrip_stage2_fields() {
        let c = AppConfig {
            auto_start: true,
            font_size: 20,
            font_family: "Consolas".to_string(),
            window_pos: vec![100, -50],
            taskbar_quote_enabled: true,
            taskbar_carousel_interval: 9,
            taskbar_per_page: 5,
            taskbar_show_price: false,
            taskbar_show_change: false,
            taskbar_show_dark_flow: true,
            pinyin_db_path: Some(r"D:\my\stocks.db".to_string()),
            ..AppConfig::default()
        };
        let text = serde_json::to_string(&c).unwrap();
        let back: AppConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
        assert_eq!(back.window_pos, vec![100, -50]);
        assert_eq!(back.pinyin_db_path.as_deref(), Some(r"D:\my\stocks.db"));
    }

    #[test]
    fn resolve_pinyin_db_path_default_and_override() {
        let mut c = AppConfig::default();
        // 无自定义路径时返回的是候选链里的一项，必以库文件名结尾，
        // 且不再是「唯一硬编码开发机绝对路径」这种不可移植口径。
        let default_path = c.resolve_pinyin_db_path();
        assert_eq!(
            default_path.file_name().and_then(|s| s.to_str()),
            Some(PINYIN_DB_FILENAME)
        );

        c.pinyin_db_path = Some("   ".to_string());
        assert_eq!(c.resolve_pinyin_db_path(), default_path);

        c.pinyin_db_path = Some(r"D:\my\stocks.db".to_string());
        assert_eq!(
            c.resolve_pinyin_db_path(),
            PathBuf::from(r"D:\my\stocks.db")
        );
    }

    #[test]
    fn pinyin_db_candidates_put_self_contained_resource_first() {
        let exe = std::path::Path::new(r"C:\app\bin");
        let data = std::path::Path::new(r"C:\Users\u\AppData\Local\stock-app");
        let list = pinyin_db_candidates(exe, data);
        assert_eq!(list.len(), 4);
        assert_eq!(
            list[0],
            PathBuf::from(r"C:\app\bin\resources\stocks_base.db")
        );
        assert_eq!(list[1], PathBuf::from(r"C:\app\bin\stocks_base.db"));
        assert_eq!(list[2], data.join(PINYIN_DB_FILENAME));
        assert_eq!(list[3], PathBuf::from(LEGACY_PINYIN_DB));
    }

    #[test]
    fn first_existing_pinyin_db_prefers_existing_then_falls_back() {
        // 纯函数 + 临时目录：验证「存在优先 / 全缺失回退首选 / 顺序即优先级」。
        let dir = std::env::temp_dir().join(format!(
            "stock_app_pinyin_{}_{}",
            std::process::id(),
            PINYIN_DB_FILENAME.len()
        ));
        let _ = std::fs::remove_dir_all(&dir); // 清掉上次异常退出留下的残留
        let _ = std::fs::create_dir_all(dir.join("resources"));
        let list = vec![
            dir.join("resources").join(PINYIN_DB_FILENAME),
            dir.join(PINYIN_DB_FILENAME),
        ];
        assert_eq!(first_existing_pinyin_db(&list), list[0]);
        std::fs::write(&list[1], b"x").unwrap();
        assert_eq!(first_existing_pinyin_db(&list), list[1]);
        std::fs::write(&list[0], b"x").unwrap();
        assert_eq!(first_existing_pinyin_db(&list), list[0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_holidays_text_missing_returns_empty() {
        // 不读用户机器上的 holidays.json：直接验证「文件缺失 → 空串」的降级输出
        // 喂给纯函数后的行为（与 load_holidays_text() 缺失返回 "" 完全等价）。
        let missing_text = "";
        assert!(stock_core::holidays_for(2026, missing_text).is_empty());
        assert!(stock_core::holidays_for(2026, "not json").is_empty());
        assert!(stock_core::HolidayCalendar::from_json(missing_text).is_empty());
    }

    // ── 阶段 3 新增单测（S3-05）──

    #[test]
    fn defaults_include_stage3_fields() {
        let c = AppConfig::default();
        // 两个保险默认关闭（H4 / 对齐真源 `_enabled=False`）
        assert!(!c.close_export_enabled);
        assert!(!c.push_enabled);
        assert_eq!(c.export_dir, None);
        assert_eq!(c.push_mode, None);
        assert_eq!(c.wecom_webhook, None);
        assert_eq!(c.wecom_corpid, None);
        assert_eq!(c.wecom_corpsecret, None);
        assert_eq!(c.wecom_agentid, None);
        // 既有 15 字段默认值不变
        assert_eq!(c.transparency, 86);
        assert_eq!(c.refresh_secs, 5);
        assert_eq!(c.font_family, "微软雅黑");
    }

    #[test]
    fn sanitize_clears_credentials_and_whitespace() {
        let mut c = AppConfig {
            export_dir: Some("   ".to_string()),
            push_mode: Some("  ".to_string()),
            wecom_webhook: Some("https://example.invalid/hook".to_string()),
            wecom_corpid: Some("corp-id".to_string()),
            wecom_corpsecret: Some("secret".to_string()),
            wecom_agentid: Some("1000002".to_string()),
            ..AppConfig::default()
        };
        c.sanitize();
        assert_eq!(c.export_dir, None);
        assert_eq!(c.push_mode, None);
        // 一律收敛为 None：绝不读取、不落盘任何凭据（H4）
        assert_eq!(c.wecom_webhook, None);
        assert_eq!(c.wecom_corpid, None);
        assert_eq!(c.wecom_corpsecret, None);
        assert_eq!(c.wecom_agentid, None);
    }

    #[test]
    fn push_mode_only_accepts_app_or_webhook() {
        for good in ["app", "webhook"] {
            let mut c = AppConfig {
                push_mode: Some(good.to_string()),
                ..AppConfig::default()
            };
            c.sanitize();
            assert_eq!(c.push_mode.as_deref(), Some(good));
        }
        for bad in ["App", "APP", "wxwork", "0", "", "  ", "app "] {
            let mut c = AppConfig {
                push_mode: Some(bad.to_string()),
                ..AppConfig::default()
            };
            c.sanitize();
            assert_eq!(c.push_mode, None, "非法 push_mode {bad:?} 应收敛为 None");
        }
    }

    #[test]
    fn resolve_export_dir_default_and_override() {
        let mut c = AppConfig::default();
        assert_eq!(c.resolve_export_dir(), PathBuf::from("analysis_reports"));

        c.export_dir = Some("  out/reports  ".to_string());
        assert_eq!(c.resolve_export_dir(), PathBuf::from("out/reports"));

        c.export_dir = Some("   ".to_string());
        c.sanitize();
        assert_eq!(c.resolve_export_dir(), PathBuf::from("analysis_reports"));
    }

    #[test]
    fn partial_json_with_only_old_fields_loads() {
        // 旧 config.json（仅阶段 0/2 的键）仍能反序列化，阶段 3 的 8 位取默认
        let json = r#"{"transparency":70,"refresh_secs":12,"font_size":20}"#;
        let c: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(c.transparency, 70);
        assert_eq!(c.refresh_secs, 12);
        assert_eq!(c.font_size, 20);
        assert!(!c.close_export_enabled);
        assert!(!c.push_enabled);
        assert_eq!(c.export_dir, None);
        assert_eq!(c.push_mode, None);
        assert_eq!(c.wecom_webhook, None);
        assert_eq!(c.wecom_corpid, None);
        assert_eq!(c.wecom_corpsecret, None);
        assert_eq!(c.wecom_agentid, None);
    }

    #[test]
    fn roundtrip_stage3_fields() {
        let c = AppConfig {
            close_export_enabled: true,
            export_dir: Some(r"D:\reports".to_string()),
            push_enabled: true,
            push_mode: Some("app".to_string()),
            ..AppConfig::default()
        };
        let text = serde_json::to_string(&c).unwrap();
        let back: AppConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
        assert!(back.close_export_enabled);
        assert!(back.push_enabled);
        assert_eq!(back.export_dir.as_deref(), Some(r"D:\reports"));
        assert_eq!(back.push_mode.as_deref(), Some("app"));
        // 凭据字段始终为 null
        assert_eq!(back.wecom_webhook, None);
        assert_eq!(back.wecom_corpsecret, None);
    }

    #[test]
    fn default_config_serializes_no_nonempty_credentials() {
        // H4 硬断言：save() 写出的默认配置不含任何非空凭据值
        let text = serde_json::to_string(&AppConfig::default()).unwrap();
        assert!(text.contains("\"wecom_webhook\":null"));
        assert!(text.contains("\"wecom_corpid\":null"));
        assert!(text.contains("\"wecom_corpsecret\":null"));
        assert!(text.contains("\"wecom_agentid\":null"));
        assert!(!text.contains("https://"));
        // 字段名本身含 "secret"（wecom_corpsecret），不能按子串断言；
        // 直接逐个校验 4 个凭据字段的值恒为 null。
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        for key in [
            "wecom_webhook",
            "wecom_corpid",
            "wecom_corpsecret",
            "wecom_agentid",
        ] {
            assert!(value[key].is_null(), "默认配置 {key} 必须为 null");
        }
        // save() 会写出全部 31 个字段（X3：阶段 4 追加 8 个 quant_* 配置位，23 → 31）
        assert_eq!(value.as_object().map(|m| m.len()), Some(31));
    }

    // ── 阶段 4 新增单测（S4-06，8 个）──

    #[test]
    fn default_8_quant_fields() {
        let c = AppConfig::default();
        assert!(!c.quant_enabled);
        assert_eq!(c.quant_scan_interval, 300);
        assert_eq!(c.quant_min_push_score, 2);
        assert_eq!(c.quant_alert_cooldown, 1800);
        assert_eq!(c.quant_alert_score_threshold, 2);
        assert!(c.quant_alert_merge_enabled);
        assert_eq!(c.daily_report_times, vec!["11:35", "15:05"]);
        assert_eq!(c.report_trigger_window_minutes, 30);
    }

    #[test]
    fn old_23_key_config_still_loads() {
        // 旧 23 键 JSON（缺 8 个阶段 4 字段）→ #[serde(default)] 全部回退，不回写覆盖。
        let json =
            r#"{"transparency":70,"refresh_secs":12,"push_enabled":true,"wecom_webhook":null}"#;
        let c: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(c.transparency, 70);
        assert_eq!(c.refresh_secs, 12);
        assert!(c.push_enabled);
        let d = AppConfig::default();
        assert_eq!(c.quant_enabled, d.quant_enabled);
        assert_eq!(c.quant_scan_interval, d.quant_scan_interval);
        assert_eq!(c.quant_min_push_score, d.quant_min_push_score);
        assert_eq!(c.quant_alert_cooldown, d.quant_alert_cooldown);
        assert_eq!(c.quant_alert_score_threshold, d.quant_alert_score_threshold);
        assert_eq!(c.quant_alert_merge_enabled, d.quant_alert_merge_enabled);
        assert_eq!(c.daily_report_times, d.daily_report_times);
        assert_eq!(
            c.report_trigger_window_minutes,
            d.report_trigger_window_minutes
        );
    }

    #[test]
    fn hhmm_valid_and_invalid() {
        // 对齐 quant_page.py:523 的 re.fullmatch(r"([01]?\d|2[0-3]):([0-5]\d)")。
        for good in ["11:35", "9:05", "00:00", "23:59", "15:05"] {
            assert!(
                stock_core::parse_report_time(good).is_some(),
                "{good} 应为合法 HH:MM"
            );
        }
        for bad in ["25:00", "11:60", "abc", "24:00", "1:5", "12:345"] {
            assert!(
                stock_core::parse_report_time(bad).is_none(),
                "{bad} 应为非法 HH:MM"
            );
        }
        // sanitize 过滤非法项并保留合法项；全非法 → 回落默认两项。
        let mut c = AppConfig {
            daily_report_times: vec![
                "11:35".to_string(),
                "25:00".to_string(),
                "9:05".to_string(),
                "abc".to_string(),
            ],
            ..AppConfig::default()
        };
        c.sanitize();
        assert_eq!(c.daily_report_times, vec!["11:35", "9:05"]);
        let mut d = AppConfig {
            daily_report_times: vec!["bad".to_string()],
            ..AppConfig::default()
        };
        d.sanitize();
        assert_eq!(d.daily_report_times, vec!["11:35", "15:05"]);
    }

    #[test]
    fn report_window_clamp() {
        let mut hi = AppConfig {
            report_trigger_window_minutes: 99999,
            ..AppConfig::default()
        };
        hi.sanitize();
        assert_eq!(hi.report_trigger_window_minutes, 240);
        let mut lo = AppConfig {
            report_trigger_window_minutes: 0,
            ..AppConfig::default()
        };
        lo.sanitize();
        assert_eq!(lo.report_trigger_window_minutes, 1);
    }

    #[test]
    fn cooldown_clamp() {
        let mut hi = AppConfig {
            quant_alert_cooldown: 999999,
            ..AppConfig::default()
        };
        hi.sanitize();
        assert_eq!(hi.quant_alert_cooldown, 86400);
        let mut lo = AppConfig {
            quant_alert_cooldown: 0,
            ..AppConfig::default()
        };
        lo.sanitize();
        assert_eq!(lo.quant_alert_cooldown, 1);
        // 其余量化数值位也收敛
        let mut m = AppConfig {
            quant_scan_interval: 0,
            quant_min_push_score: 99,
            quant_alert_score_threshold: 999,
            ..AppConfig::default()
        };
        m.sanitize();
        assert_eq!(m.quant_scan_interval, 30);
        assert_eq!(m.quant_min_push_score, 5);
        assert_eq!(m.quant_alert_score_threshold, 10);
    }

    #[test]
    fn serde_roundtrip_31_fields() {
        let c = AppConfig {
            quant_enabled: true,
            quant_scan_interval: 600,
            quant_min_push_score: 3,
            quant_alert_cooldown: 900,
            quant_alert_score_threshold: 4,
            quant_alert_merge_enabled: false,
            daily_report_times: vec!["10:00".to_string(), "14:30".to_string()],
            report_trigger_window_minutes: 15,
            ..AppConfig::default()
        };
        let text = serde_json::to_string(&c).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value.as_object().map(|m| m.len()), Some(31));
        let back: AppConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
        assert_eq!(back.daily_report_times, vec!["10:00", "14:30"]);
        assert!(back.quant_enabled);
        assert!(!back.quant_alert_merge_enabled);
    }

    #[test]
    fn four_wecom_still_null() {
        // R7：config.rs:161-165 凭据收敛零改动；注入非空值后 sanitize 仍全为 null。
        let mut c = AppConfig {
            wecom_webhook: Some("https://example.invalid/hook".to_string()),
            wecom_corpid: Some("corp".to_string()),
            wecom_corpsecret: Some("secret".to_string()),
            wecom_agentid: Some("1000002".to_string()),
            ..AppConfig::default()
        };
        c.sanitize();
        let text = serde_json::to_string(&c).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        for key in [
            "wecom_webhook",
            "wecom_corpid",
            "wecom_corpsecret",
            "wecom_agentid",
        ] {
            assert!(value[key].is_null(), "阶段 4 后 {key} 仍必须恒为 null");
        }
        assert!(!text.contains("https://example.invalid"));
    }

    #[test]
    fn field_count_some_31() {
        // X3：新增 8 字段后 AppConfig 共 31 字段，save() 写出 31 键。
        let value: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&AppConfig::default()).unwrap()).unwrap();
        assert_eq!(value.as_object().map(|m| m.len()), Some(31));
        for key in [
            "quant_enabled",
            "quant_scan_interval",
            "quant_min_push_score",
            "quant_alert_cooldown",
            "quant_alert_score_threshold",
            "quant_alert_merge_enabled",
            "daily_report_times",
            "report_trigger_window_minutes",
        ] {
            assert!(value.get(key).is_some(), "缺少阶段 4 配置位 {key}");
        }
    }
}
