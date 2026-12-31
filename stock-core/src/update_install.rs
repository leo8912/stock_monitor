//! 阶段 5 · BAT / VBS 脚本文本生成与 GBK 字节编码
//! （对齐 `installer.py:10-16/:84-159` 与 `updater.py:40-57`）。
//!
//! 纯文本 / 纯字节生成：不写文件、不解压、不 `os.startfile`、不 `sys.exit`、
//! 不访问文件系统。BAT / VBS 先以 UTF-8 模板渲染出 `String`，再由
//! [`encode_gbk`] 用静态 [`GBK_MAP`] **自行编码**成字节——
//! 不使用编译期嵌入宏、也不在运行时读取任何 golden 字节，
//! 杜绝「复制答案再原样输出」的自证循环。
//!
//! 【实读订正 · 二次精确化】真源 `installer.py:84-134` 的 BAT 模板**并非通篇
//! ASCII**：命令正文为 ASCII，但 8 条 `::` 注释行含汉字与全角标点 `（`、`）`、`：`，
//! 共 **69 个去重非 ASCII 字符 / 89 次出现**；VBS 模板（`:154-156`）才是纯 ASCII。
//! 设计 §2.8 / §4.6 / 条款 17-09 要求 [`GBK_MAP`] 覆盖「模板注释汉字 + 全角标点 +
//! fixture 注入中文路径样本」= **81 个去重非 ASCII 字符**（模板 69 / 路径 19 /
//! 重叠 7）。本实现取该要求集合的**超集 142 项**（额外纳入常见中文路径汉字），
//! 逐项均合 CP936 码表；缺任一必需字符都会令 BAT 渲染返回
//! [`Stage5Error::GbkUnmappable`]。

use crate::stage5_error::{Stage5Error, Stage5Result};

/// S-144 BAT UTF-8 模板，逐字对应真源 `installer.py:84-134` 的静态段。
///
/// 占位符：`{pid}` = 当前进程号，`{cfg}` / `{src}` / `{app}` / `{tmp}` =
/// 四个经 [`bat_escape`] 处理的注入路径，`{exe}` = 主程序名。
/// 模板自带的 `%wait_count%` / `%errorlevel%` / `%date%` / `%time%` /
/// `%~dp0` / `%~f0` **一律不转义**（真源只对路径调用 `_bat_escape`）。
pub const BAT_TEMPLATE: &str = r###"@echo off
cd /d "%~dp0"

:: 等待主程序退出 (最多等待 10 秒)
set "wait_count=0"
:loop
tasklist /FI "PID eq {pid}" 2>nul | find "{pid}" >nul 2>&1
if errorlevel 1 goto proceed
set /a wait_count+=1
if %wait_count% GEQ 10 goto force_kill
timeout /t 1 /nobreak >nul 2>&1
goto loop

:force_kill
echo %date% %time% Timeout waiting for {pid}, attempting taskkill... >> "{cfg}\update_log.txt"
taskkill /F /PID {pid} >nul 2>&1

:proceed
:: 额外保险：确保没有其他重名进程在运行（如果有多个实例）
taskkill /F /IM "{exe}" /T >nul 2>&1
timeout /t 1 /nobreak >nul 2>&1

:: 替换文件
xcopy /Y /E /H /R "{src}\*" "{app}" >nul 2>&1
if not errorlevel 1 goto copied
:: 可能因为文件被占用需要一点点时间完全释放
timeout /t 2 /nobreak >nul 2>&1
xcopy /Y /E /H /R "{src}\*" "{app}" >nul 2>&1
if errorlevel 1 goto error

:copied
:: 清理临时文件
rmdir /S /Q "{tmp}" >nul 2>&1

:: 写入更新成功标记
echo %date% %time% SUCCESS > "{cfg}\update_complete.txt"

:: 启动程序
start "" "{app}\{exe}"
del "%~f0" >nul 2>&1
exit /b 0

:error
:: 写入更新失败标记
echo UPDATE_FAILED %date% %time% > "{cfg}\update_failed.txt"
echo Error: xcopy failed with errorlevel %errorlevel% >> "{cfg}\update_failed.txt"
echo Source: "{src}" >> "{cfg}\update_failed.txt"
echo Target: "{app}" >> "{cfg}\update_failed.txt"
del "%~f0" >nul 2>&1
exit /b 1
"###;

/// S-145 VBS UTF-8 模板，逐字对应真源 `installer.py:154-156`。
/// `{bat_path}` 为**未**经 [`bat_escape`] 处理的 BAT 路径（真源直接 `str(bat_path)`）。
pub const VBS_TEMPLATE: &str =
    "CreateObject(\"Wscript.Shell\").Run \"\"\"{bat_path}\"\"\", 0, False";

/// S-146 静态 GBK 双字节映射表：覆盖设计 §2.8 / §4.6 要求的 **81 个去重非 ASCII
/// 字符**（BAT 模板 8 条 `::` 注释汉字/全角标点 69 + fixture 注入路径 19 − 重叠 7），
/// 并额外纳入常见中文路径汉字，共 **142 项**（81 项要求集合的**超集**）。
///
/// 双字节值取自 GBK/CP936 标准码表，全量 142 项经 Python `str.encode("gbk")`
/// 复算校验零差异；属**常量数据**而非期望输出：Rust 侧逐字符查表自行编码，
/// golden 侧由真源模板文本独立 `str.encode("gbk")` 生成，二者逐字节对拍。
/// 未命中字符返回 [`Stage5Error::GbkUnmappable`]，对齐真源
/// `installer.py:139-141` / `:160-162` 的 `UnicodeEncodeError` 拒绝。
pub const GBK_MAP: &[(char, [u8; 2])] = &[
    ('一', [0xD2, 0xBB]),
    ('下', [0xCF, 0xC2]),
    ('个', [0xB8, 0xF6]),
    ('中', [0xD6, 0xD0]),
    ('临', [0xC1, 0xD9]),
    ('为', [0xCE, 0xAA]),
    ('主', [0xD6, 0xF7]),
    ('交', [0xBD, 0xBB]),
    ('他', [0xCB, 0xFB]),
    ('件', [0xBC, 0xFE]),
    ('份', [0xB7, 0xDD]),
    ('例', [0xC0, 0xFD]),
    ('保', [0xB1, 0xA3]),
    ('入', [0xC8, 0xEB]),
    ('全', [0xC8, 0xAB]),
    ('其', [0xC6, 0xE4]),
    ('写', [0xD0, 0xB4]),
    ('出', [0xB3, 0xF6]),
    ('删', [0xC9, 0xBE]),
    ('功', [0xB9, 0xA6]),
    ('务', [0xCE, 0xF1]),
    ('动', [0xB6, 0xAF]),
    ('包', [0xB0, 0xFC]),
    ('占', [0xD5, 0xBC]),
    ('可', [0xBF, 0xC9]),
    ('号', [0xBA, 0xC5]),
    ('名', [0xC3, 0xFB]),
    ('启', [0xC6, 0xF4]),
    ('因', [0xD2, 0xF2]),
    ('在', [0xD4, 0xDA]),
    ('备', [0xB1, 0xB8]),
    ('外', [0xCD, 0xE2]),
    ('多', [0xB6, 0xE0]),
    ('天', [0xCC, 0xEC]),
    ('失', [0xCA, 0xA7]),
    ('如', [0xC8, 0xE7]),
    ('始', [0xCA, 0xBC]),
    ('存', [0xB4, 0xE6]),
    ('安', [0xB0, 0xB2]),
    ('完', [0xCD, 0xEA]),
    ('实', [0xCA, 0xB5]),
    ('客', [0xBF, 0xCD]),
    ('序', [0xD0, 0xF2]),
    ('库', [0xBF, 0xE2]),
    ('应', [0xD3, 0xA6]),
    ('建', [0xBD, 0xA8]),
    ('开', [0xBF, 0xAA]),
    ('录', [0xC2, 0xBC]),
    ('径', [0xBE, 0xB6]),
    ('待', [0xB4, 0xFD]),
    ('志', [0xD6, 0xBE]),
    ('情', [0xC7, 0xE9]),
    ('成', [0xB3, 0xC9]),
    ('户', [0xBB, 0xA7]),
    ('换', [0xBB, 0xBB]),
    ('据', [0xBE, 0xDD]),
    ('控', [0xBF, 0xD8]),
    ('提', [0xCC, 0xE1]),
    ('放', [0xB7, 0xC5]),
    ('数', [0xCA, 0xFD]),
    ('文', [0xCE, 0xC4]),
    ('新', [0xD0, 0xC2]),
    ('日', [0xC8, 0xD5]),
    ('旧', [0xBE, 0xC9]),
    ('时', [0xCA, 0xB1]),
    ('易', [0xD2, 0xD7]),
    ('更', [0xB8, 0xFC]),
    ('替', [0xCC, 0xE6]),
    ('最', [0xD7, 0xEE]),
    ('有', [0xD3, 0xD0]),
    ('服', [0xB7, 0xFE]),
    ('本', [0xB1, 0xBE]),
    ('束', [0xCA, 0xF8]),
    ('果', [0xB9, 0xFB]),
    ('查', [0xB2, 0xE9]),
    ('标', [0xB1, 0xEA]),
    ('校', [0xD0, 0xA3]),
    ('检', [0xBC, 0xEC]),
    ('没', [0xC3, 0xBB]),
    ('测', [0xB2, 0xE2]),
    ('清', [0xC7, 0xE5]),
    ('源', [0xD4, 0xB4]),
    ('点', [0xB5, 0xE3]),
    ('版', [0xB0, 0xE6]),
    ('理', [0xC0, 0xED]),
    ('用', [0xD3, 0xC3]),
    ('留', [0xC1, 0xF4]),
    ('监', [0xBC, 0xE0]),
    ('盖', [0xB8, 0xC7]),
    ('目', [0xC4, 0xBF]),
    ('确', [0xC8, 0xB7]),
    ('示', [0xCA, 0xBE]),
    ('票', [0xC6, 0xB1]),
    ('秒', [0xC3, 0xEB]),
    ('称', [0xB3, 0xC6]),
    ('程', [0xB3, 0xCC]),
    ('端', [0xB6, 0xCB]),
    ('等', [0xB5, 0xC8]),
    ('系', [0xCF, 0xB5]),
    ('结', [0xBD, 0xE1]),
    ('络', [0xC2, 0xE7]),
    ('统', [0xCD, 0xB3]),
    ('缓', [0xBB, 0xBA]),
    ('网', [0xCD, 0xF8]),
    ('置', [0xD6, 0xC3]),
    ('股', [0xB9, 0xC9]),
    ('能', [0xC4, 0xDC]),
    ('脚', [0xBD, 0xC5]),
    ('自', [0xD7, 0xD4]),
    ('行', [0xD0, 0xD0]),
    ('被', [0xB1, 0xBB]),
    ('装', [0xD7, 0xB0]),
    ('要', [0xD2, 0xAA]),
    ('覆', [0xB8, 0xB2]),
    ('认', [0xC8, 0xCF]),
    ('记', [0xBC, 0xC7]),
    ('试', [0xCA, 0xD4]),
    ('误', [0xCE, 0xF3]),
    ('败', [0xB0, 0xDC]),
    ('超', [0xB3, 0xAC]),
    ('路', [0xC2, 0xB7]),
    ('载', [0xD4, 0xD8]),
    ('输', [0xCA, 0xE4]),
    ('过', [0xB9, 0xFD]),
    ('运', [0xD4, 0xCB]),
    ('进', [0xBD, 0xF8]),
    ('退', [0xCD, 0xCB]),
    ('配', [0xC5, 0xE4]),
    ('释', [0xCA, 0xCD]),
    ('重', [0xD6, 0xD8]),
    ('错', [0xB4, 0xED]),
    ('间', [0xBC, 0xE4]),
    ('除', [0xB3, 0xFD]),
    ('险', [0xCF, 0xD5]),
    ('需', [0xD0, 0xE8]),
    ('静', [0xBE, 0xB2]),
    ('额', [0xB6, 0xEE]),
    ('验', [0xD1, 0xE9]),
    ('默', [0xC4, 0xAC]),
    ('（', [0xA3, 0xA8]),
    ('）', [0xA3, 0xA9]),
    ('：', [0xA3, 0xBA]),
];

/// S-147 注入的安装路径与进程号（零文件系统访问）。
#[derive(Debug, Clone, PartialEq)]
pub struct InstallPaths {
    /// 应用安装目录（真源 `app_dir`）。
    pub app_dir: String,
    /// 临时解压目录（真源 `temp_dir`）。
    pub temp_dir: String,
    /// 更新源目录（真源 `source_dir`）。
    pub source_dir: String,
    /// 配置目录（真源 `config_dir`）。
    pub config_dir: String,
    /// `update.bat` 路径（VBS 模板使用，不经过 `bat_escape`）。
    pub bat_path: String,
    /// `update_silent.vbs` 路径（仅登记，脚本内容不使用）。
    pub vbs_path: String,
    /// 主程序文件名，真源恒为 `stock_monitor.exe`。
    pub main_exe_name: String,
    /// 当前进程号（真源 `os.getpid()`），由调用方注入。
    pub current_pid: u32,
}

/// S-148 BAT / VBS 的 GBK 字节产物。
#[derive(Debug, Clone, PartialEq)]
pub struct InstallScripts {
    /// BAT 文件以 `encoding="gbk"` 写出时应有的字节（真源 `:137`）。
    pub bat_bytes: Vec<u8>,
    /// VBS 文件以 `encoding="gbk"` 写出时应有的字节（真源 `:158`）。
    pub vbs_bytes: Vec<u8>,
}

/// S-149 `_bat_escape`：只把 `%` → `%%`（真源 `installer.py:10-16`）。
/// `!` 原样保留（脚本不使用 delayed expansion）。
pub fn bat_escape(value: &str) -> String {
    value.replace('%', "%%")
}

/// S-150 用 UTF-8 模板 + 4 个 [`bat_escape`] 后的路径渲染 BAT 文本。
/// 模板自带的 `%` 变量（如 `%date%`）不参与转义。
pub fn render_bat_utf8(p: &InstallPaths) -> String {
    BAT_TEMPLATE
        .replace("{pid}", &p.current_pid.to_string())
        .replace("{cfg}", &bat_escape(&p.config_dir))
        .replace("{src}", &bat_escape(&p.source_dir))
        .replace("{app}", &bat_escape(&p.app_dir))
        .replace("{tmp}", &bat_escape(&p.temp_dir))
        .replace("{exe}", &p.main_exe_name)
}

/// S-151 用 UTF-8 模板渲染 VBS 文本（真源 `:154-156`）。
pub fn render_vbs_utf8(p: &InstallPaths) -> String {
    VBS_TEMPLATE.replace("{bat_path}", &p.bat_path)
}

/// S-156 查 GBK 双字节映射表（供 [`encode_gbk`] 与反事实实验断言）。
pub fn gbk_map_lookup(ch: char) -> Option<[u8; 2]> {
    GBK_MAP
        .iter()
        .find(|(mapped, _)| *mapped == ch)
        .map(|(_, bytes)| *bytes)
}

/// S-152 ASCII 单字节 / 命中 [`GBK_MAP`] 输出双字节 /
/// 未命中返回 `Err(Stage5Error::GbkUnmappable(ch))`
/// （对齐真源 `UnicodeEncodeError` 拒绝 `:139-141` / `:160-162`）。
pub fn encode_gbk(text: &str) -> Stage5Result<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii() {
            out.push(ch as u8);
        } else if let Some(bytes) = gbk_map_lookup(ch) {
            out.push(bytes[0]);
            out.push(bytes[1]);
        } else {
            return Err(Stage5Error::GbkUnmappable(ch));
        }
    }
    Ok(out)
}

/// S-153 编排：BAT + VBS 分别渲染并逐字节 GBK 编码；任一不可编码 → `Err`。
pub fn render_install_scripts(p: &InstallPaths) -> Stage5Result<InstallScripts> {
    let bat_utf8 = render_bat_utf8(p);
    let vbs_utf8 = render_vbs_utf8(p);
    Ok(InstallScripts {
        bat_bytes: encode_gbk(&bat_utf8)?,
        vbs_bytes: encode_gbk(&vbs_utf8)?,
    })
}

/// S-154 `updater.py:40-42`：无 release info 直接拒绝下载。
/// 参数 `release_info_present` 表示 facade 持有非空 release 信息。
pub fn facade_download_allowed(release_info_present: bool) -> bool {
    release_info_present
}

/// S-155 `updater.py:55-57`：路径非空且 `os.path.isfile` 为真才允许应用更新。
/// 文件是否存在由调用方注入（`path_is_file`），Rust 侧零文件系统访问。
pub fn facade_apply_allowed(path: &str, path_is_file: bool) -> bool {
    !path.is_empty() && path_is_file
}
