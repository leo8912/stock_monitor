"""
消息推送服务层
负责将底层量化分析引擎捕捉到的高优信号，即时推送到指定的外部通信渠道（如企业微信机器人）
"""

import os
import threading
import time

import requests

from ..utils.logger import app_logger
from ..utils.network_helper import (
    HTTPStatusError,
    NetworkRequestError,
    SafeRequest,
    create_session,
)

# ====== 网络请求常量 ======
DEFAULT_TIMEOUT_SECONDS = 10  # 默认超时时间 (秒)
WEBHOOK_TIMEOUT_SECONDS = 5  # Webhook 超时时间 (秒)
TOKEN_EXPIRY_BUFFER_SECONDS = 60  # Token 提前过期缓冲 (秒)

# 企微返回这些 errcode 表示 access_token 已失效/错误，需要清除本地缓存重新获取：
# 40001 secret 错误、40014 不合法的 access_token、41001 缺少 access_token、
# 42001 access_token 超时
TOKEN_INVALID_ERRCODES = frozenset({40001, 40014, 41001, 42001})


# ====== 重试装饰器（使用统一重试模块）======
from stock_monitor.utils.retry import network_retry as retry


class NotifierService:
    # 简单的应用 Token 缓存: {(corp_id, secret): (token, expiry_ts)}
    _token_cache = {}
    # 共享 HTTP 会话改为 thread-local（requests.Session 非线程安全，
    # 推送可能从多个工作线程并发调用）；测试仍可 patch Session.get/post
    _local = threading.local()
    _lock = threading.Lock()

    @classmethod
    def _get_session(cls) -> requests.Session:
        """获取当前线程绑定的 requests.Session（惰性创建）"""
        session = getattr(cls._local, "session", None)
        if session is None:
            session = create_session({"Content-Type": "application/json"})
            cls._local.session = session
        return session

    @classmethod
    def _get_app_token(cls, corp_id: str, secret: str) -> str | None:
        """获取并缓存企业微信应用 AccessToken（仅返回 token）。"""
        token, _error = cls._resolve_app_token(corp_id, secret)
        return token

    @classmethod
    def invalidate_app_token(cls, corp_id: str, secret: str) -> None:
        """清除指定应用凭证的 token 缓存（服务端拒绝 token 时调用）。"""
        with cls._lock:
            cls._token_cache.pop((corp_id, secret), None)

    @classmethod
    def _resolve_app_token(cls, corp_id: str, secret: str) -> tuple:
        """获取企业微信应用 AccessToken，返回 ``(token, error_detail)``。

        缓存键为 ``(corp_id, secret)`` —— 同一 corp_id 一旦换了 secret，必须重新
        走网络校验；否则会沿用旧 token，导致「测试推送」按钮用错误凭证也"通过"，
        与按钮本意相悖（真实推送路径同样存在"改密后沿用旧 token"的隐患）。

        Args:
            corp_id: 企业 ID。
            secret: 应用 Secret。

        Returns:
            ``(token, error_detail)``：成功时 ``error_detail`` 为 None；失败时
            token 为 None，``error_detail`` 携带服务端响应或异常文本（供诊断）。
        """
        import time

        now = time.time()
        cache_key = (corp_id, secret)

        # 1. 检查缓存（按 corp_id + secret 精确命中）
        with cls._lock:
            if cache_key in cls._token_cache:
                token, expiry = cls._token_cache[cache_key]
                if now < expiry - 60:  # 提前1分钟过期
                    return token, None

        # 2. 从服务器获取
        try:
            url = f"https://qyapi.weixin.qq.com/cgi-bin/gettoken?corpid={corp_id}&corpsecret={secret}"
            resp = cls._get_session().get(url, timeout=10).json()
            if resp.get("errcode") == 0:
                token = resp["access_token"]
                expires_in = resp.get("expires_in", 7200)
                with cls._lock:
                    cls._token_cache[cache_key] = (token, now + expires_in)
                return token, None
            else:
                app_logger.error_ctx("获取企微 App Token 失败", resp=resp)
                return None, resp
        except Exception as e:
            app_logger.error_ctx("获取企微 App Token 异常", error=str(e))
            return None, str(e)

    @classmethod
    @retry(max_attempts=3, backoff_factor=0.5)
    def send_wecom_app_message(
        cls, config: dict, title: str, description: str, url: str = ""
    ) -> bool:
        """发送企业微信应用消息（使用 text 格式以获得更好的个人微信兼容性）

        支持自动重试机制（指数退避）
        """
        corp_id = config.get("wecom_corpid")
        secret = config.get("wecom_corpsecret")
        agent_id = config.get("wecom_agentid")

        if not all([corp_id, secret, agent_id]):
            app_logger.warning("企微应用配置不全，无法发送卡片消息。")
            return False

        token = cls._get_app_token(corp_id, secret)
        if not token:
            return False

        send_url = (
            f"https://qyapi.weixin.qq.com/cgi-bin/message/send?access_token={token}"
        )

        # 【优化】使用 text 消息类型替代 markdown，以获得更好的个人微信兼容性
        payload = {
            "touser": "@all",
            "msgtype": "text",
            "agentid": agent_id,
            "text": {"content": f"{title}\n\n{description}"},
            "safe": 0,
        }

        try:
            resp = cls._get_session().post(send_url, json=payload, timeout=10).json()
            if resp.get("errcode") == 0:
                app_logger.info_ctx("企微应用消息发送成功", title=title, channel="app")
                return True
            else:
                if resp.get("errcode") in TOKEN_INVALID_ERRCODES:
                    # token 被服务端拒绝：清除缓存，下次发送重新获取
                    cls.invalidate_app_token(corp_id, secret)
                    app_logger.warning(
                        f"企微 token 已失效（errcode={resp.get('errcode')}），"
                        "已清除本地缓存，下次发送将重新获取"
                    )
                app_logger.error(f"企微应用消息发送失败: {resp}")
                return False
        except Exception as e:
            app_logger.error(f"企微应用消息推送异常: {e}")
            raise  # 让retry装饰器捕获异常

    @classmethod
    def test_app_push(cls, corp_id: str, secret: str, agent_id: str) -> dict:
        """向指定企业应用发送一条测试消息（供设置页"测试推送"使用）。

        把原本散落在 UI 线程类里的 token 获取 / 消息发送逻辑收敛到服务层，
        避免在对话框模块内直接使用 requests。

        Args:
            corp_id: 企业微信 CorpID。
            secret: 应用 Secret。
            agent_id: 应用 AgentID。

        Returns:
            dict: ``{"success": bool, "error": str | None, "response": dict | None}``
        """
        result: dict = {"success": False, "error": None, "response": None}
        try:
            token, token_error = cls._resolve_app_token(corp_id, secret)
            if not token:
                # 恢复带细节的错误串（保留 UI 侧依赖的子串「Token 失败」）
                result["error"] = (
                    f"获取企业应用 Token 失败: {token_error}"
                    if token_error
                    else "获取企业应用 Token 失败"
                )
                return result

            send_url = (
                f"https://qyapi.weixin.qq.com/cgi-bin/message/send?access_token={token}"
            )
            payload = {
                "touser": "@all",
                "msgtype": "text",
                "agentid": int(agent_id) if str(agent_id).isdigit() else agent_id,
                "text": {
                    "content": (
                        "🚀 企业应用测试成功\n\n"
                        "您的股票监控系统已成功通过企业自建应用通道连接！\n"
                        f"当前时间: {time.strftime('%Y-%m-%d %H:%M:%S')}"
                    )
                },
                "safe": 0,
            }
            resp = cls._get_session().post(send_url, json=payload, timeout=10).json()
            result["response"] = resp
            result["success"] = resp.get("errcode") == 0
            if not result["success"]:
                if resp.get("errcode") in TOKEN_INVALID_ERRCODES:
                    cls.invalidate_app_token(corp_id, secret)
                result["error"] = f"发送失败: {resp}"
        except Exception as e:
            result["error"] = str(e)
        return result

    @staticmethod
    @retry(max_attempts=3, backoff_factor=0.5)
    def send_wecom_webhook_text(webhook_url: str, content: str) -> bool:
        """向企业微信机器人的 Webhook 发送纯文本消息

        支持自动重试机制（指数退避）
        """
        if not webhook_url or not webhook_url.startswith("https://"):
            app_logger.warning(f"无效的 Webhook URL: {webhook_url}")
            return False

        headers = {"Content-Type": "application/json"}
        payload = {"msgtype": "text", "text": {"content": content}}

        try:
            resp = SafeRequest.post(
                webhook_url,
                json=payload,
                headers=headers,
                timeout=WEBHOOK_TIMEOUT_SECONDS,
            )
            return resp.json().get("errcode") == 0

        except (HTTPStatusError, NetworkRequestError) as e:
            app_logger.error(f"Webhook 消息推送失败：{e}")
            raise  # 让retry装饰器捕获异常
        except Exception as e:
            app_logger.error(f"Webhook 消息推送异常: {e}")
            raise  # 让retry装饰器捕获异常

    @classmethod
    def dispatch_alert(
        cls,
        config: dict,
        symbol: str,
        stock_name: str,
        signals: list[str],
        cycle_info: str = "",
        price_info: dict | None = None,
    ) -> bool:
        """
        分发预警：优先使用企业应用通道，若未配置则回退到 Webhook 文字。
        【优化】使用 Markdown 格式替代 HTML，确保企业微信正确渲染
        """
        if not signals:
            return False

        # 【优化】优雅处理缺失的价格数据
        # 注意：App/Webhook 均为 msgtype=text，不渲染 Markdown，正文一律不带 **
        if price_info and price_info.get("price", 0) > 0:
            p = price_info.get("price", 0.0)
            pct = price_info.get("pct", 0.0)
            sign = "+" if pct >= 0 else ""
            price_display = f"{sign}{pct:.2f}%"
            price_detail = f"📊 实时股价: ¥{p:.2f} ({sign}{pct:.2f}%)"
        else:
            # 价格数据缺失时的降级显示
            price_display = "价格待更新"
            price_detail = "📊 实时股价: -- (数据获取中)"
            app_logger.debug(f"[推送降级] {symbol} 价格数据缺失，使用降级显示")

        title = f"🚨 异动: {stock_name} ({symbol}) {price_display}"

        # 【优化】使用纯文本格式以确保个人微信链接可点击
        signal_rows = "\n".join([f"• {s}" for s in signals])
        # cycle_info 等上游文案可能带 Markdown 星号，text 通道不渲染，发送前统一剥离
        clean_body = (cycle_info or "").replace("**", "")
        desc_body = (
            f"{price_detail}\n\n关键信号：\n{signal_rows}\n\n---\n\n{clean_body}"
        )

        success = False
        # 1. 尝试企业应用（改用 text 格式以兼容个人微信）
        if config.get("push_mode") == "app" or config.get("wecom_corpsecret"):
            agent_id = config.get("wecom_agentid", "")
            corp_id = config.get("wecom_corpid", "")
            corp_secret = config.get("wecom_corpsecret", "")

            if all([agent_id, corp_id, corp_secret]):
                # 获取 Access Token（使用缓存）
                try:
                    access_token = cls._get_app_token(corp_id, corp_secret)
                    if access_token:
                        send_url = f"https://qyapi.weixin.qq.com/cgi-bin/message/send?access_token={access_token}"

                        # 构造纯文本内容
                        full_content = f"{title}\n\n{desc_body}"
                        payload = {
                            "touser": "@all",
                            "msgtype": "text",
                            "agentid": int(agent_id)
                            if str(agent_id).isdigit()
                            else agent_id,
                            "text": {"content": full_content},
                            "safe": 0,
                        }
                        resp = (
                            cls._get_session()
                            .post(send_url, json=payload, timeout=10)
                            .json()
                        )
                        if resp.get("errcode") == 0:
                            app_logger.info(f"企微应用消息发送成功: {title}")
                            success = True
                        else:
                            app_logger.error(f"企微应用消息发送失败: {resp}")
                    else:
                        app_logger.error(
                            f"获取企微 Token 失败: access_token={access_token}"
                        )
                except Exception as e:
                    app_logger.error(f"企微应用消息推送异常: {e}")
            else:
                app_logger.warning("企微应用配置不完整，跳过应用通道推送")

        # 2. 回退到 Webhook（纯文本）
        if not success:
            webhook_url = config.get("wecom_webhook", "")
            if webhook_url:
                app_logger.info(
                    "企微应用推送未成功（可能是IP白名单限制），正在回退至 Webhook 渠道推送预警..."
                )
                body = f"{title}\n\n{price_detail}\n\n关键信号：\n{signal_rows}\n\n---\n\n{clean_body}"
                return cls.send_wecom_webhook_text(webhook_url, body)
            else:
                app_logger.warning(
                    "企微应用推送失败，且未配置 Webhook URL，无法发送预警"
                )
                return False
        return True

    @classmethod
    def dispatch_report(
        cls, config: dict, title: str, content_items: list[str], footer: str = ""
    ) -> bool:
        """推送汇总型报告（使用 markdown 格式）"""
        if not content_items:
            return False

        # 1. 企业应用通道 (每一个股一条 markdown 信息，防止信息过长被隐藏)
        success = False
        if config.get("push_mode") == "app" or config.get("wecom_corpsecret"):
            try:
                # 发送概览总卡片（text 通道不渲染 Markdown，统一去星号）
                header_desc = (
                    f"{footer}\n\n**报告时间**: {time.strftime('%Y-%m-%d %H:%M')}"
                ).replace("**", "")
                if cls.send_wecom_app_message(
                    config, f"📊 {title} (总览)", header_desc
                ):
                    success = True
                    # 循环发送每一个股详情卡片
                    for item in content_items:
                        card_title = "个股表现"
                        first_line = item.split("\n")[0]
                        if "**" in first_line:
                            card_title = first_line.replace("**", "").strip()

                        card_desc = (
                            "\n".join(item.split("\n")[1:]) if "\n" in item else item
                        )
                        cls.send_wecom_app_message(
                            config, f"📈 {card_title}", card_desc.replace("**", "")
                        )
                        time.sleep(0.5)
            except Exception as app_err:
                app_logger.error(f"企业应用推送汇总报告异常: {app_err}")
                success = False

        # App 通道成功，直接返回
        if success:
            return True

        # 2. Webhook Markdown 通道
        if not success:
            webhook_url = config.get("wecom_webhook", "")
            if not webhook_url:
                app_logger.warning(
                    "企微应用发送未成功且未配置 Webhook URL，无法发送汇总报告"
                )
                return False

            app_logger.info(
                "企微应用发送未成功（可能是IP白名单限制），正在回退至 Webhook 渠道推送汇总报告..."
            )
            text_content = (
                f"📊 {title}\n\n报告时间：{time.strftime('%Y-%m-%d %H:%M')}\n\n"
            )
            text_content += "\n\n".join(
                [item.replace("**", "") for item in content_items]
            )
            if footer:
                text_content += f"\n\n---\n{footer}"
            return cls.send_wecom_webhook_text(webhook_url, text_content)

    @classmethod
    def dispatch_custom_message(
        cls,
        config: dict,
        title: str,
        content: str,
        webhook_override: str | None = None,
    ) -> bool:
        """
        发送自定义消息（用于定时复盘报告，使用 markdown 格式）

        Args:
            config: 配置字典
            title: 消息标题
            content: 消息内容（markdown 格式）
            webhook_override: 可选的 Webhook URL 覆盖

        Returns:
            bool: 是否发送成功
        """
        try:
            # 1. 企业应用通道（msgtype=text 不渲染 Markdown，发送前去星号）
            success = False
            if config.get("push_mode") == "app" or config.get("wecom_corpsecret"):
                try:
                    success = cls.send_wecom_app_message(
                        config, title, (content or "").replace("**", "")
                    )
                except Exception as app_err:
                    app_logger.error(f"企业应用推送异常: {app_err}")
                    success = False

            # 如果企业应用推送成功，直接返回
            if success:
                return True

            # 2. Webhook Markdown 通道
            webhook_url = webhook_override or config.get("wecom_webhook", "")
            if not webhook_url:
                app_logger.warning(
                    "企微应用发送未成功且未配置 Webhook URL，无法发送自定义消息"
                )
                return False

            # 如果内容包含 HTML 标签或 Markdown 符号，尝试进行简单的清理转换为纯文本
            import re

            text_content = content
            if "<" in text_content and ">" in text_content:
                text_content = re.sub(r"<[^>]+>", "", text_content)  # 移除 HTML 标签
                text_content = text_content.replace("&nbsp;", " ").strip()

            # 移除常见的 Markdown 标记
            text_content = text_content.replace("**", "")
            text_content = re.sub(r"^#+\s+", "", text_content, flags=re.MULTILINE)

            return cls.send_wecom_webhook_text(
                webhook_url, f"【{title}】\n\n{text_content}"
            )
        except Exception as e:
            app_logger.error(f"发送自定义消息失败：{e}")
            return False

    @classmethod
    def dispatch_image(
        cls,
        config: dict,
        image_path: str,
        title: str = "",
    ) -> bool:
        """
        推送图片消息（支持企业应用通道与 Webhook 通道）

        Args:
            config: 配置字典
            image_path: 本地图片路径
            title: 辅助标题文本（发送完图片后会以文本消息形式追加发送，作为说明）

        Returns:
            bool: 是否发送成功
        """
        if not image_path or not os.path.exists(image_path):
            app_logger.warning(f"图片路径无效或不存在: {image_path}")
            return False

        try:
            # 1. 企业微信应用通道 (App)
            success = False
            if config.get("push_mode") == "app" or config.get("wecom_corpsecret"):
                corp_id = config.get("wecom_corpid", "")
                corp_secret = config.get("wecom_corpsecret", "")
                agent_id = config.get("wecom_agentid", "")

                if all([corp_id, corp_secret, agent_id]):
                    token = cls._get_app_token(corp_id, corp_secret)
                    if token:
                        # A. 上传临时素材获取 media_id
                        upload_url = f"https://qyapi.weixin.qq.com/cgi-bin/media/upload?access_token={token}&type=image"
                        try:
                            with open(image_path, "rb") as f:
                                files = {"media": f}
                                upload_resp = (
                                    cls._get_session()
                                    .post(upload_url, files=files, timeout=15)
                                    .json()
                                )

                            media_id = upload_resp.get("media_id")
                            if media_id:
                                # B. 发送图片消息
                                send_url = f"https://qyapi.weixin.qq.com/cgi-bin/message/send?access_token={token}"
                                payload = {
                                    "touser": "@all",
                                    "msgtype": "image",
                                    "agentid": int(agent_id)
                                    if str(agent_id).isdigit()
                                    else agent_id,
                                    "image": {"media_id": media_id},
                                    "safe": 0,
                                }
                                resp = (
                                    cls._get_session()
                                    .post(send_url, json=payload, timeout=10)
                                    .json()
                                )
                                if resp.get("errcode") == 0:
                                    app_logger.info("企微应用图片消息发送成功")
                                    if title:
                                        # 追加一条说明文本
                                        cls.send_wecom_app_message(
                                            config, "说明", title
                                        )
                                    success = True
                                else:
                                    app_logger.error(f"企微应用图片发送失败: {resp}")
                            else:
                                app_logger.error(
                                    f"企微图片上传失败，响应: {upload_resp}"
                                )
                        except Exception as upload_err:
                            app_logger.error(
                                f"企微图片上传/发送过程发生异常: {upload_err}"
                            )
                    else:
                        app_logger.error("获取企微 Token 失败，跳过应用通道图片发送")
                else:
                    app_logger.warning("企微应用配置不全，跳过图片应用通道。")

            # 2. Webhook 通道 (图片 Base64 + MD5)
            if not success:
                webhook_url = config.get("wecom_webhook", "")
                if not webhook_url:
                    app_logger.warning("未配置 Webhook URL，无法发送图片消息")
                    return False

                import base64
                import hashlib

                # 读取图片字节，计算 MD5 和 Base64
                with open(image_path, "rb") as f:
                    image_bytes = f.read()
                    md5_str = hashlib.md5(image_bytes).hexdigest()
                    base64_str = base64.b64encode(image_bytes).decode("utf-8")

                payload = {
                    "msgtype": "image",
                    "image": {"base64": base64_str, "md5": md5_str},
                }

                headers = {"Content-Type": "application/json"}
                resp = (
                    cls._get_session()
                    .post(webhook_url, json=payload, headers=headers, timeout=15)
                    .json()
                )

                if resp.get("errcode") == 0:
                    app_logger.info("Webhook 图片发送成功")
                    if title:
                        # 追加一条说明文本
                        cls.send_wecom_webhook_text(webhook_url, title)
                    return True
                else:
                    app_logger.error(f"Webhook 图片发送失败: {resp}")
                    return False
            return True

        except Exception as e:
            app_logger.error(f"发送图片消息异常: {e}", exc_info=True)
            return False

    # ====== 封单骤减本地弹窗（复用异动告警的内容风格）======

    @staticmethod
    def format_seal_alert(event) -> tuple[str, str]:
        """把封单预警事件格式化为 ``(标题, 正文)``，供本地弹窗使用。

        正文含股票名、封单量从多少降到多少、估算净撤离金额、时间。
        与 ``dispatch_alert`` 的 emoji + 数据行风格保持一致。
        """
        ts = getattr(event, "ts", None)
        time_str = ts.strftime("%H:%M:%S") if ts else ""
        name = getattr(event, "name", "") or event.code
        side_text = (
            "涨停封单撤离"
            if getattr(event, "side", "") == "up"
            else (
                "跌停封单撤离" if getattr(event, "side", "") == "down" else "封单异动"
            )
        )
        if getattr(event, "is_open_board", False):
            title = f"🚨 开板提醒: {name} ({event.code})"
            body = (
                f"📉 {side_text}后开板（第 {event.open_times} 次）\n⏰ 时间: {time_str}"
            )
            return title, body

        title = f"🚨 {side_text}: {name} ({event.code})"
        peak = getattr(event, "seal_peak", 0.0) or 0.0
        now = getattr(event, "seal_now", 0.0) or 0.0
        net_wan = (getattr(event, "net_outflow_amt", 0.0) or 0.0) / 10000.0
        body = (
            f"📊 封单量: {peak:.0f} → {now:.0f} 股\n"
            f"📉 缩水: {getattr(event, 'decay_ratio', 0.0):.0%}\n"
            f"💰 估算净撤离: {net_wan:.0f} 万元\n"
            f"⏰ 时间: {time_str}"
        )
        return title, body

    @staticmethod
    def show_seal_alert_popup(event, parent=None) -> bool:
        """在主线程弹出封单骤减提醒（PyQt6 QMessageBox，惰性导入避免 worker 依赖 Qt）。"""
        try:
            from PyQt6.QtWidgets import QMessageBox

            title, body = NotifierService.format_seal_alert(event)
            QMessageBox.information(parent, title, body, QMessageBox.StandardButton.Ok)
            app_logger.info_ctx(
                "封单骤减弹窗预警已显示", code=getattr(event, "code", "")
            )
            return True
        except Exception as e:
            app_logger.error(f"显示封单预警弹窗失败: {e}")
            return False
