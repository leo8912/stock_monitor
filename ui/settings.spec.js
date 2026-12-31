/* =====================================================================
 * settings.spec.js - SINGLE SOURCE OF TRUTH for the stock-app settings UI
 * =====================================================================
 * Consumed by:
 *   1. ui/preview.html       - zero-compile interactive design mockup
 *   2. out/sync_ui_spec.py   - exports ui/settings.spec.json + runs guards
 *   3. FUTURE Rust renderer  - include_str!("settings.spec.json"), single exe
 *
 * SCHEMA 2 (2026-11-12) - information architecture + copy rewrite
 *   - Tabs are ordered by USER TASK, not by config struct: 行情条 / 自选股 / 外观
 *   - 8 unwired quant sliders are GONE from the UI (fields stay in config.json)
 *   - "关于" is no longer a tab; it is a status strip + bottom disclosure
 *   - Copy rules are data, enforced by guard G5 (no developer jargon in UI)
 *   - Two themes: instrument (round 14) / glass (proposal, this round)
 *
 * SCHEMA 3 (2026-11-12, round 17) - WATCHLIST FLOW REWRITE
 *   - Old: TWO input boxes (添加代码 / 搜索并添加), two submit paths, a
 *     bare-code list with no scroll, and flow-wrapped chips. Clicking a stock
 *     already in the list produced a red banner far away from the control.
 *   - New: ONE query input, one candidate list, one add action. Rows show the
 *     stock name + market badge, can be reordered, and removal is undoable.
 *   - Interaction contract lives in `watchlist_ux` below; the Rust renderer
 *     (app.rs / settings_watchlist_page) is the implementation of that contract.
 *
 * FIELD CONTRACT
 *   key        AppConfig field name (or virtual group key)
 *   kind       bool | range | text | chipGroup | readonly | custom
 *   effective  live         -> saved value changes rendering immediately
 *              config-only  -> persisted but NOT wired (must be in collapsed section)
 *   preview    true         -> toggling it redraws the taskbar live preview
 *   hint       <= 24 chars; shown on hover in desktop UI, inline in HTML
 *
 * RULE: never expose a control for a capability that does not exist.
 *       No fake buttons, no disabled-looking-but-clickable controls.
 * Keep the object below STRICT JSON (no comments / trailing commas).
 * ===================================================================== */

window.STOCK_SETTINGS_SPEC = {
  "schema": 3,
  "product": "stock-app",
  "baseline": "round17 / watchlist-single-entry",
  "window": {
    "title": "设置",
    "subtitle": "A 股行情监控",
    "width": 880,
    "height": 600,
    "min_width": 720,
    "min_height": 460
  },
  "layout": { "top": 64, "nav": 168, "bottom": 64, "label_width": 92 },
  "type_scale": { "title": 22, "section": 12, "body": 13, "hint": 11.5 },
  "themes": ["instrument", "glass"],
  "default_theme": "glass",
  "tokens": { "instrument": "ui/tokens.css", "glass": "ui/glass.css" },

  "tabs": [
    {
      "id": "taskbar",
      "label": "行情条",
      "icon": "bar",
      "kind": "schema",
      "summary": "决定任务栏上显示什么、多久换一页",
      "sections": [
        {
          "id": "content",
          "title": "显示内容",
          "fields": [
            { "key": "taskbar_quote_enabled", "label": "显示行情", "kind": "bool", "default": true, "effective": "live", "preview": true, "hint": "关闭后只显示股票名称" },
            {
              "key": "taskbar_columns", "label": "显示列", "kind": "chipGroup", "preview": true, "effective": "live",
              "items": [
                { "key": "taskbar_show_price", "label": "价格", "default": true },
                { "key": "taskbar_show_change", "label": "涨跌幅", "default": true },
                { "key": "taskbar_show_dark_flow", "label": "暗盘资金", "default": true }
              ]
            }
          ]
        },
        {
          "id": "rotation",
          "title": "排列与切换",
          "fields": [
            { "key": "taskbar_per_page", "label": "每页显示", "kind": "range", "min": 1, "max": 20, "step": 1, "unit": "只", "default": 3, "effective": "live" },
            { "key": "taskbar_carousel_interval", "label": "切换间隔", "kind": "range", "min": 1, "max": 60, "step": 1, "unit": "s", "default": 5, "effective": "live" }
          ]
        },
        { "id": "preview", "title": "实时预览", "custom": "bar_preview", "hint": "勾选上方开关，预览立即更新" }
      ]
    },
    {
      "id": "watchlist",
      "label": "自选股",
      "icon": "list",
      "kind": "custom",
      "summary": "搜索名称或代码，一键加入关注",
      "sections": [
        {
          "id": "add",
          "title": "添加股票",
          "custom": "watchlist_add",
          "hint": "一个输入框，代码 / 名称 / 拼音通用"
        },
        {
          "id": "list",
          "title": "我的自选",
          "custom": "watchlist_rows",
          "hint": "显示名称与市场，移除可撤销"
        }
      ]
    },
    {
      "id": "appearance",
      "label": "外观",
      "icon": "spark",
      "kind": "schema",
      "summary": "主窗口的字号、透明度和刷新节奏",
      "sections": [
        {
          "id": "window",
          "title": "主窗口",
          "fields": [
            { "key": "font_size", "label": "字号", "kind": "range", "min": 8, "max": 32, "step": 1, "unit": "px", "default": 13, "effective": "live" },
            { "key": "transparency", "label": "不透明度", "kind": "range", "min": 0, "max": 100, "step": 1, "unit": "%", "default": 86, "effective": "live" },
            { "key": "refresh_secs", "label": "刷新间隔", "kind": "text", "width": 56, "hint": "1-60 秒", "default": 5, "effective": "live" }
          ]
        },
        {
          "id": "theme",
          "title": "外观风格",
          "collapsed": true,
          "fields": [
            { "key": "ui_theme", "label": "当前主题", "kind": "readonly", "text": "苹果玻璃", "effective": "readonly" }
          ]
        },
        {
          "id": "advanced",
          "title": "高级",
          "collapsed": true,
          "fields": [
            { "key": "advanced_summary", "label": "偏好", "kind": "readonly", "text": "字体族与开机启动偏好保存在配置文件中", "effective": "readonly" }
          ]
        }
      ]
    }
  ],

  "about": {
    "title": "关于",
    "status_lights": [
      { "key": "version", "label": "版本", "value": "0.1.0", "tone": "ok" },
      { "key": "dark_data", "label": "暗盘", "value": "最近可用日", "tone": "ok" },
      { "key": "pinyin_db", "label": "拼音库", "value": "可选资源", "tone": "warn" },
      { "key": "dirty", "label": "草稿", "value": "未保存", "tone": "warn" }
    ],
    "experimental_note": "量化扫描、收盘导出与消息推送尚未启用。相关参数仍保留在配置文件中，本界面不提供开关。",
    "version_hint": "版本、构建号与校验值见 version.json"
  },

  "preview_rows": [
    { "name": "贵州茅台", "price": "1688.00", "change": "+1.25%", "dark": "+2.0 亿", "up": true },
    { "name": "平安银行", "price": "11.42", "change": "-0.61%", "dark": "-6014 万", "up": false }
  ],

  "watchlist_ux": {
    "single_input": true,
    "query_binding": "SettingsDraft.query",
    "candidate_order": "规范化代码直添置顶，其后为目录搜索命中",
    "search_limit": 5,
    "search_modes": ["代码", "名称", "拼音", "首字母"],
    "candidate_filter": "已在列表的代码不给可点按钮",
    "enter_rule": "只有精确代码可回车直添；名称或拼音必须点选一条结果",
    "row": "序号 + 名称 + 代码 + 市场徽标 + 上移 / 下移 / 移除",
    "name_source": "启动期目录缓存；缺失时回落显示代码",
    "catalog_empty": "目录未就绪时仍可按 6 位代码直接添加",
    "feedback": "行内错误与轻提示，不进全局错误区",
    "undo": "移除后按原索引插回",
    "list_scroll": "列表独立限高滚动，添加区始终可见"
  },

  "copy_rules": {
    "banned_terms": ["仅配置位", "未启用能力", "顺延能力", "不落盘", "自动回滚", "草稿 · 未保存", "本轮", "配置位", "禁用"],
    "max_hint_chars": 24,
    "note": "UI 文案面向用户，不写开发过程、内部裁决或免责长句；说明走 hover，状态走状态灯。"
  },

  "glass_design": {
    "name": "苹果玻璃 / Liquid Glass (拟态实现)",
    "layers": [
      { "name": "桌面层", "css": "渐变底色 + 模糊光斑", "egui": "不可实现（窗口外内容不可采样）" },
      { "name": "窗口层", "css": "backdrop-filter: blur(30px) saturate(180%)", "egui": "需 Windows DWM Mica/Acrylic，见 _archive/2026-12-16-historical-ui-docs/GLASS_UI.md 方案 B" },
      { "name": "面板层", "css": "半透明 + 1px 内高光 + 20px 圆角", "egui": "可实现：Color32 alpha + Stroke + CornerRadius" },
      { "name": "控件层", "css": "iOS 开关 / 分段控件", "egui": "可实现：Shape::rect_filled + circle_filled 自绘" },
      { "name": "深度层", "css": "多层柔和外阴影", "egui": "可实现：Frame::shadow(Shadow)" }
    ],
    "accent": "#0A84FF",
    "accent_light": "#007AFF",
    "corner_radius": 20,
    "note": "设计稿用 CSS 真毛玻璃预览；egui 侧方案 A 用分层+高光+阴影拟态，零 OS 依赖、零重编风险。"
  },

  "proposal": {
    "name": "按任务组织 + 状态可解释",
    "changes": [
      "三个页签按用户任务重排：行情条（默认）/ 自选股 / 外观",
      "8 个未接线的量化滑块从界面移除，配置字段保留不删",
      "免责长句换成 4 个状态灯，只显示用户需要的状态",
      "文案去开发黑话，说明移进 hover，标签统一为动宾短语",
      "实时预览与开关同屏；Enter 保存 / Esc 取消（需 egui 接线）",
      "玻璃主题为默认，单色仪表主题保留可切换",
      "自选股合并为一个查询入口，候选项行式展示、可点选加入",
      "列表显示名称与市场，可撤销移除、可调整顺序"
    ]
  }
};
