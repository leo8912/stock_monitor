//! Windows 开机启动：以当前用户注册表 Run 项为唯一真值，不新增配置字段。
//! 写入的是当前运行的可执行文件完整路径（加引号），避免部署新版本后指向旧路径。
//! 写入的命令末尾带 `--autostart`：GUI 据此在登录后直接收起到托盘，不在桌面弹出主窗。

/// Run 命令行末尾的启动参数：GUI 据此在启动后隐藏主窗（收起到托盘）。
pub(crate) const AUTOSTART_FLAG: &str = "--autostart";

use std::path::Path;

use crate::win32::*;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "StockApp";

struct RegKey(isize);
impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: 句柄由 RegOpenKeyExW 成功返回，且只在这里释放一次。
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn win_error(action: &str, code: i32) -> String {
    format!(
        "{action}失败：{}（错误码 {code}）",
        std::io::Error::from_raw_os_error(code)
    )
}

pub(crate) fn current_command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
    Ok(format!("\"{}\" {AUTOSTART_FLAG}", exe.display()))
}

/// 从 Run 命令行取出可执行文件路径；支持标准带引号形式与简单的不带空格路径。
fn executable_from_command(command: &str) -> Option<&str> {
    let command = command.trim();
    if command.is_empty() {
        return None;
    }
    if let Some(rest) = command.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(&rest[..end]);
    }
    command.split_whitespace().next()
}

fn same_executable(left: &str, right: &Path) -> bool {
    left.eq_ignore_ascii_case(right.to_string_lossy().as_ref())
}

fn read_run_command() -> Result<Option<String>, String> {
    let key = wide(RUN_KEY);
    let name = wide(VALUE_NAME);
    // SAFETY: 所有指针指向本函数持有的有效缓冲区，key 在返回前由 RAII 关闭。
    unsafe {
        let mut hkey: isize = 0;
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        );
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(win_error("读取开机启动项", status));
        }
        let hkey = RegKey(hkey);
        let mut value_type = 0u32;
        let mut buffer = vec![0u16; 32768];
        let mut bytes = (buffer.len() * 2) as u32;
        let status = RegQueryValueExW(
            hkey.0,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut value_type,
            buffer.as_mut_ptr() as *mut u8,
            &mut bytes,
        );
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(win_error("读取开机启动项", status));
        }
        if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
            return Err("读取开机启动项失败：启动项不是文本类型".to_string());
        }
        buffer.truncate(((bytes as usize) / 2).min(buffer.len()));
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        Ok(Some(String::from_utf16_lossy(&buffer).trim().to_string()))
    }
}

/// 真实状态：仅当 Run 值存在且指向当前可执行文件时才算已启用。
pub(crate) fn is_enabled() -> Result<bool, String> {
    let Some(command) = read_run_command()? else {
        return Ok(false);
    };
    let Some(path) = executable_from_command(&command) else {
        return Ok(false);
    };
    let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
    Ok(same_executable(path, &exe))
}

pub(crate) fn set_enabled(enabled: bool) -> Result<bool, String> {
    let key = wide(RUN_KEY);
    let name = wide(VALUE_NAME);
    // SAFETY: 注册表句柄在成功后交给 RAII；写入缓冲区与长度一致并在调用期间存活。
    unsafe {
        let mut hkey: isize = 0;
        let access = KEY_SET_VALUE;
        let status = RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, access, &mut hkey);
        if !enabled && status == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if status != ERROR_SUCCESS {
            return Err(win_error(
                if enabled {
                    "开启开机启动"
                } else {
                    "关闭开机启动"
                },
                status,
            ));
        }
        let hkey = RegKey(hkey);
        if enabled {
            let command = wide(&current_command()?);
            let status = RegSetValueExW(
                hkey.0,
                name.as_ptr(),
                0,
                REG_SZ,
                command.as_ptr() as *const u8,
                (command.len() * 2) as u32,
            );
            if status != ERROR_SUCCESS {
                return Err(win_error("开启开机启动", status));
            }
        } else {
            let status = RegDeleteValueW(hkey.0, name.as_ptr());
            if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
                return Err(win_error("关闭开机启动", status));
            }
        }
    }
    let actual = is_enabled()?;
    if actual != enabled {
        return Err(format!(
            "{}开机启动后状态未生效，请检查注册表权限",
            if enabled { "开启" } else { "关闭" }
        ));
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_quoted_current_executable_with_autostart_flag() {
        let command = current_command().unwrap();
        assert!(command.starts_with('"') && command.ends_with(AUTOSTART_FLAG));
        let path = executable_from_command(&command).unwrap();
        assert!(same_executable(path, &std::env::current_exe().unwrap()));
    }

    #[test]
    fn parses_quoted_command_with_arguments_and_spaces() {
        assert_eq!(
            executable_from_command("\"C:\\Program Files\\Stock App\\stock-app.exe\" --hidden"),
            Some("C:\\Program Files\\Stock App\\stock-app.exe")
        );
        assert_eq!(
            executable_from_command("  stock-app.exe --x"),
            Some("stock-app.exe")
        );
        assert_eq!(executable_from_command("\"unterminated"), None);
        assert_eq!(executable_from_command("  "), None);
    }

    #[test]
    fn compares_paths_case_insensitively() {
        assert!(same_executable(
            "D:\\SOFTWARE\\Stock-App.EXE",
            Path::new("D:\\software\\stock-app.exe")
        ));
        assert!(!same_executable(
            "D:\\old\\stock-app.exe",
            Path::new("D:\\software\\stock-app.exe")
        ));
    }
}
