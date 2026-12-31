import os
import shutil
import sys
import zipfile
from pathlib import Path

from stock_monitor.utils.logger import app_logger


def _bat_escape(value: str) -> str:
    """转义 BAT 中的 ``%``（变量展开）。

    脚本全程不使用 delayed expansion，因此路径中的 ``!`` 可原样保留；
    在 enabledelayedexpansion 下对 ``!`` 做 ``^!`` 转义在双引号内并不可靠。
    """
    return value.replace("%", "%%")


class UpdateInstaller:
    """负责将下载好的应用包进行安装"""

    def apply_update(self, update_file_path: str) -> bool:
        """
        应用更新 (BAT脚本方案)

        1. 解压更新包到临时目录
        2. 生成 update.bat 脚本
        3. 运行脚本并退出主程序
        """
        try:
            app_logger.info("准备应用更新(BAT方案)...")

            # 1. 准备路径
            if getattr(sys, "frozen", False):
                app_dir = Path(sys.executable).parent
            else:
                app_dir = Path(os.getcwd())

            temp_dir = app_dir / "temp_update"
            update_zip = Path(update_file_path)

            # 清理旧的临时目录
            if temp_dir.exists():
                shutil.rmtree(temp_dir, ignore_errors=True)
            temp_dir.mkdir(exist_ok=True)

            app_logger.info(f"正在解压更新包到: {temp_dir}")

            # 2. 解压文件
            with zipfile.ZipFile(update_zip, "r") as zip_ref:
                zip_ref.extractall(temp_dir)

            # 智能寻找源目录: 查找包含 stock_monitor.exe 的目录
            source_dir = temp_dir
            for root, dirs, files in os.walk(temp_dir):
                if "stock_monitor.exe" in files:
                    source_dir = Path(root)
                    break

            app_logger.info(f"更新源目录: {source_dir}")
            if not (source_dir / "stock_monitor.exe").is_file():
                app_logger.error("更新包内未找到 stock_monitor.exe，中止更新")
                return False

            app_logger.info("正在生成静默更新脚本...")

            # 3. 生成 BAT 脚本 (静默模式)
            bat_path = app_dir / "update.bat"
            main_exe_name = "stock_monitor.exe"
            current_pid = os.getpid()
            config_dir = app_dir / ".stock_monitor"

            # 确保配置目录存在
            config_dir.mkdir(exist_ok=True)

            # 路径含 % 时会触发 BAT 变量展开；! 在无 delayed expansion 下安全
            cfg_dir_b = _bat_escape(str(config_dir.absolute()))
            src_dir_b = _bat_escape(str(source_dir.absolute()))
            app_dir_b = _bat_escape(str(app_dir.absolute()))
            temp_dir_b = _bat_escape(str(temp_dir.absolute()))

            # BAT 脚本内容：不用 delayed expansion（! 路径安全）；
            # 循环用 goto + if errorlevel，避免 %errorlevel% 在括号块内被延迟解析
            bat_content = f"""@echo off
cd /d "%~dp0"

:: 等待主程序退出 (最多等待 10 秒)
set "wait_count=0"
:loop
tasklist /FI "PID eq {current_pid}" 2>nul | find "{current_pid}" >nul 2>&1
if errorlevel 1 goto proceed
set /a wait_count+=1
if %wait_count% GEQ 10 goto force_kill
timeout /t 1 /nobreak >nul 2>&1
goto loop

:force_kill
echo %date% %time% Timeout waiting for {current_pid}, attempting taskkill... >> "{cfg_dir_b}\\update_log.txt"
taskkill /F /PID {current_pid} >nul 2>&1

:proceed
:: 额外保险：确保没有其他重名进程在运行（如果有多个实例）
taskkill /F /IM "{main_exe_name}" /T >nul 2>&1
timeout /t 1 /nobreak >nul 2>&1

:: 替换文件
xcopy /Y /E /H /R "{src_dir_b}\\*" "{app_dir_b}" >nul 2>&1
if not errorlevel 1 goto copied
:: 可能因为文件被占用需要一点点时间完全释放
timeout /t 2 /nobreak >nul 2>&1
xcopy /Y /E /H /R "{src_dir_b}\\*" "{app_dir_b}" >nul 2>&1
if errorlevel 1 goto error

:copied
:: 清理临时文件
rmdir /S /Q "{temp_dir_b}" >nul 2>&1

:: 写入更新成功标记
echo %date% %time% SUCCESS > "{cfg_dir_b}\\update_complete.txt"

:: 启动程序
start "" "{app_dir_b}\\{main_exe_name}"
del "%~f0" >nul 2>&1
exit /b 0

:error
:: 写入更新失败标记
echo UPDATE_FAILED %date% %time% > "{cfg_dir_b}\\update_failed.txt"
echo Error: xcopy failed with errorlevel %errorlevel% >> "{cfg_dir_b}\\update_failed.txt"
echo Source: "{src_dir_b}" >> "{cfg_dir_b}\\update_failed.txt"
echo Target: "{app_dir_b}" >> "{cfg_dir_b}\\update_failed.txt"
del "%~f0" >nul 2>&1
exit /b 1
"""
            # 写入 BAT 文件
            try:
                with open(bat_path, "w", encoding="gbk") as f:
                    f.write(bat_content)
            except UnicodeEncodeError as e:
                app_logger.error(f"路径含 GBK 无法表示的字符，无法生成更新脚本：{e}")
                return False
            except PermissionError as e:
                app_logger.error(f"写入 BAT 文件权限不足：{e}")
                return False
            except OSError as e:
                app_logger.error(f"写入 BAT 文件 IO 错误：{e}")
                return False
            except Exception as e:
                app_logger.error(f"写入 BAT 文件未知错误：{e}", exc_info=True)
                return False

            # 4. 生成 VBS 脚本用于隐藏运行 BAT
            vbs_path = app_dir / "update_silent.vbs"
            vbs_content = (
                f'CreateObject("Wscript.Shell").Run """{bat_path}""", 0, False'
            )
            try:
                with open(vbs_path, "w", encoding="gbk") as f:
                    f.write(vbs_content)
            except UnicodeEncodeError as e:
                app_logger.error(f"路径含 GBK 无法表示的字符，无法生成 VBS 脚本：{e}")
                return False
            except PermissionError as e:
                app_logger.error(f"写入 VBS 文件权限不足：{e}")
                return False
            except OSError as e:
                app_logger.error(f"写入 VBS 文件 IO 错误：{e}")
                return False
            except Exception as e:
                app_logger.error(f"写入 VBS 文件未知错误：{e}", exc_info=True)
                return False

            app_logger.info("启动静默更新脚本，主程序即将退出")

            # 5. 使用 VBS 静默运行 BAT
            try:
                os.startfile(str(vbs_path))
            except OSError as e:
                app_logger.error(f"VBS 启动失败 (IO 错误): {e}, 尝试回退到可见模式...")
                try:
                    os.startfile(str(bat_path))
                except OSError as e2:
                    app_logger.error(f"BAT 启动也失败 (IO 错误): {e2}")
                    return False
                except Exception as e2:
                    app_logger.error(f"BAT 启动也失败 (未知错误): {e2}", exc_info=True)
                    return False
            except Exception as e:
                app_logger.error(f"VBS 启动失败 (未知错误): {e}, 尝试回退到可见模式...")
                try:
                    os.startfile(str(bat_path))
                except Exception as e2:
                    app_logger.error(f"BAT 启动也失败：{e2}", exc_info=True)
                    return False

            # 清理关键资源后安全退出
            import time

            time.sleep(1.0)

            # 手动关闭数据库连接池，避免 WAL 文件残留
            try:
                from stock_monitor.data.stock.stock_db import get_db_pool

                get_db_pool().close_all()
            except Exception as e:
                app_logger.warning(f"更新前关闭数据库连接池失败（不影响更新）: {e}")

            # sys.exit 触发 atexit 处理器与 finally 块，比 os._exit 更安全
            sys.exit(0)

        except Exception as e:
            app_logger.error(f"启动更新程序时发生错误: {e}", exc_info=True)
            return False
