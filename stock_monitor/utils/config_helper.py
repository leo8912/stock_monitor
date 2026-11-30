"""
配置键常量，避免硬编码字符串
"""


class ConfigKeys:
    """配置键常量定义"""

    # 用户自选股
    USER_STOCKS = "user_stocks"

    # 刷新间隔
    REFRESH_INTERVAL = "refresh_interval"

    # 量化相关
    QUANT_ENABLED = "quant_enabled"
    QUANT_SCAN_INTERVAL = "quant_scan_interval"  # 量化扫描间隔（秒）
    DAILY_REPORT_TIMES = "daily_report_times"  # 每日复盘触发时刻列表 ["HH:MM", ...]

    # 显示相关
    FONT_FAMILY = "font_family"
    FONT_SIZE = "font_size"
    TRANSPARENCY = "transparency"

    # 消息推送
    WECOM_WEBHOOK = "wecom_webhook"
    PUSH_MODE = "push_mode"
    WECOM_CORPID = "wecom_corpid"
    WECOM_CORPSECRET = "wecom_corpsecret"
    WECOM_AGENTID = "wecom_agentid"

    # 更新下载镜像前缀列表（每项形如 https://example.com/ ，拼在完整 GitHub URL 前）
    UPDATE_MIRRORS = "update_mirrors"

    # 窗口位置
    WINDOW_POS = "window_pos"

    # 自动导出相关
    AUTO_EXPORT_EXCEL = "auto_export_excel"
    AUTO_CLOSE_EXPORT = "auto_close_export"  # 收盘时自动抓取全网数据

    # 任务栏行情条
    TASKBAR_QUOTE_ENABLED = "taskbar_quote_enabled"  # 是否启用任务栏行情条
    TASKBAR_CAROUSEL_INTERVAL = "taskbar_carousel_interval"  # 自动轮播间隔(秒)
    TASKBAR_PER_PAGE = "taskbar_per_page"  # 每页显示股票数
    TASKBAR_SHOW_PRICE = "taskbar_show_price"  # 是否显示价格
    TASKBAR_SHOW_CHANGE = "taskbar_show_change"  # 是否显示涨跌幅
    TASKBAR_SHOW_DARK_FLOW = "taskbar_show_dark_flow"  # 是否显示暗盘净流入
    TASKBAR_SHOW_SEAL = "taskbar_show_seal"  # 是否显示封单

    # 封单骤减预警
    SEAL_ALERT_ENABLED = "seal_alert_enabled"  # 是否启用封单骤减弹窗预警
    SEAL_ALERT_WINDOW = "seal_alert_window"  # 评估窗口(秒)
    SEAL_ALERT_DECAY_RATIO = "seal_alert_decay_ratio"  # 缩水比阈值 R
    SEAL_ALERT_MIN_SEAL_AMOUNT = "seal_alert_min_seal_amount"  # 最小封单额(元)
    SEAL_ALERT_MIN_NET_OUT = "seal_alert_min_net_outflow"  # 最小净撤离额(元)
    SEAL_ALERT_COOLDOWN = "seal_alert_cooldown"  # 同股冷却(秒)
    SEAL_ALERT_OPEN_BOARD = "seal_alert_open_board"  # 开板是否立即提醒
    SEAL_ALERT_MIN_DURATION = "seal_alert_min_seal_duration"  # 封板持续时间门槛(秒)
    SEAL_ALERT_SAMPLE_INTERVAL = "seal_alert_sample_interval"  # 采样间隔(秒)
