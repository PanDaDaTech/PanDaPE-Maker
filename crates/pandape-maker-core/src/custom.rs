//! 自定义：把界面选择真实写进一份新内核 `data\wim\<名字>.wim`，不改动原版 `Bin\boot\BOOT\boot.wim`。
//!
//! 流程参考批处理工程的「解包目录改 hive → ru.exe 压缩 → wimlib 重新封装」路线：
//!
//! 1. `wimlib-imagex apply` 把底本完整解包到临时目录 `X`（不按清单提取系统文件）；
//! 2. 只挂载 `X` 自带的 `SOFTWARE` / `SYSTEM` / `DEFAULT` / `NTUSER.DAT` 为 `HKLM\Tmp_*`；
//! 3. 导入 `data\reg` 下用户可编辑的 `.reg`（内嵌文件兜底）和界面开关生成的 `.reg`，
//!    所有节标题前缀一律改写到 `Tmp_*` 挂载点，绝不写当前系统 hive；再拷入选中的组件文件；
//! 4. 勾选的内置驱动包用 `DriverIndexer import` 导入解包目录的驱动存储区；
//! 5. 卸载全部 `Tmp_*` hive（失败/取消也强制卸载），再用 `ru.exe -accepteula -h` 压缩并清理事务日志；
//! 6. `wimlib-imagex capture` 打包到临时文件，成功后原子改名为目标 `data\wim\<名字>.wim` 并清理工作目录。

use std::ffi::c_void;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::error::{self, Failure};
use crate::job::{Progress, Reporter};
use crate::json::{self, Object, Value};
use crate::process::{self, CommandSpec};
use crate::wide::to_wide;

// --- 界面选择模型 -------------------------------------------------------------

pub const DEFAULT_OUTPUT_NAME: &str = "boot_custom.wim";

/// 自定义页上的全部选择。只保留会真实写进内核或制作输出的项。
#[derive(Debug, Clone, PartialEq)]
pub struct Custom {
    /// 输出到 `data\wim` 的文件名（允许用户自由输入，生成时统一清洗为 `<name>.wim`）。
    pub output_name: String,
    /// 桌面显示回收站（写默认用户 hive 的 Explorer 键）。
    pub recycle: bool,
    /// 任务栏图标居中（`TaskbarAl`）。
    pub taskbar_centered: bool,
    /// 锁定任务栏（`TaskbarSizeMove`）。
    pub taskbar_locked: bool,
    /// 拷入 PS7 目录并导入内嵌关联注册表（`ps_dir` 留空时用 `Bin\Components\PowerShell`）。
    pub ps: bool,
    pub ps_dir: String,
    /// 拷入 HRime 输入法目录。
    pub ime: bool,
    pub ime_dir: String,
    /// 拷入屏幕键盘目录。
    pub keyboard: bool,
    pub kbd_dir: String,
    /// `data\reg` 下被取消勾选（不导入）的 `.reg` 文件名。
    pub disabled_regs: Vec<String>,
    /// `data\drivers\builtin` 下被取消勾选（不集成进内核）的驱动包名。
    pub disabled_builtin_drivers: Vec<String>,
    /// 本机驱动备份列表显示系统自带（inbox）驱动（关闭时只列第三方驱动）。
    pub backup_include_system: bool,
}

impl Default for Custom {
    fn default() -> Self {
        Self {
            output_name: DEFAULT_OUTPUT_NAME.to_string(),
            recycle: true,
            taskbar_centered: true,
            taskbar_locked: true,
            ps: false,
            ps_dir: String::new(),
            ime: false,
            ime_dir: String::new(),
            keyboard: false,
            kbd_dir: String::new(),
            disabled_regs: Vec::new(),
            disabled_builtin_drivers: Vec::new(),
            backup_include_system: false,
        }
    }
}

/// 自定义页的字段编辑动作（走 core `Message::EditCustom` 以便立即持久化）。
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    SetOutputName(String),
    ToggleRecycle,
    ToggleTaskbarCentered,
    ToggleTaskbarLocked,
    TogglePs,
    SetPsDir(String),
    ToggleIme,
    SetImeDir(String),
    ToggleKeyboard,
    SetKbdDir(String),
    ToggleReg(String),
    ToggleBuiltinDriver(String),
    ToggleBackupIncludeSystem,
}

fn toggle_in(list: &mut Vec<String>, key: &str) {
    if let Some(pos) = list.iter().position(|item| item == key) {
        list.remove(pos);
    } else {
        list.push(key.to_string());
    }
}

fn encode_list(items: &[String]) -> String {
    items.join("\n")
}

fn decode_list(text: &str) -> Vec<String> {
    text.split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

impl Custom {
    pub fn apply(&mut self, edit: Edit) {
        match edit {
            Edit::SetOutputName(value) => self.output_name = value,
            Edit::ToggleRecycle => self.recycle = !self.recycle,
            Edit::ToggleTaskbarCentered => self.taskbar_centered = !self.taskbar_centered,
            Edit::ToggleTaskbarLocked => self.taskbar_locked = !self.taskbar_locked,
            Edit::TogglePs => self.ps = !self.ps,
            Edit::SetPsDir(value) => self.ps_dir = value,
            Edit::ToggleIme => self.ime = !self.ime,
            Edit::SetImeDir(value) => self.ime_dir = value,
            Edit::ToggleKeyboard => self.keyboard = !self.keyboard,
            Edit::SetKbdDir(value) => self.kbd_dir = value,
            Edit::ToggleReg(name) => toggle_in(&mut self.disabled_regs, &name),
            Edit::ToggleBuiltinDriver(name) => {
                toggle_in(&mut self.disabled_builtin_drivers, &name)
            }
            Edit::ToggleBackupIncludeSystem => self.backup_include_system = !self.backup_include_system,
        }
    }

    pub fn clean_output_name(&self) -> String {
        crate::paths::sanitize_wim_name(&self.output_name)
    }

    pub fn to_object(&self) -> Object {
        let mut o = Object::new();
        o.insert("outputName".into(), Value::String(self.output_name.clone()));
        o.insert("recycle".into(), Value::Bool(self.recycle));
        o.insert("taskbarCentered".into(), Value::Bool(self.taskbar_centered));
        o.insert("taskbarLocked".into(), Value::Bool(self.taskbar_locked));
        o.insert("ps".into(), Value::Bool(self.ps));
        o.insert("psDir".into(), Value::String(self.ps_dir.clone()));
        o.insert("ime".into(), Value::Bool(self.ime));
        o.insert("imeDir".into(), Value::String(self.ime_dir.clone()));
        o.insert("keyboard".into(), Value::Bool(self.keyboard));
        o.insert("kbdDir".into(), Value::String(self.kbd_dir.clone()));
        o.insert(
            "disabledRegs".into(),
            Value::String(encode_list(&self.disabled_regs)),
        );
        o.insert(
            "disabledBuiltinDrivers".into(),
            Value::String(encode_list(&self.disabled_builtin_drivers)),
        );
        o.insert(
            "backupIncludeSystem".into(),
            Value::Bool(self.backup_include_system),
        );
        o
    }

    pub fn from_object(o: &Object) -> Self {
        let mut c = Custom::default();
        let text = |k: &str| o.get(k).and_then(Value::as_str);
        let flag = |k: &str| o.get(k).and_then(Value::as_bool);
        if let Some(v) = text("outputName") {
            c.output_name = v.to_string();
        }
        if let Some(v) = flag("recycle") {
            c.recycle = v;
        }
        if let Some(v) = flag("taskbarCentered") {
            c.taskbar_centered = v;
        }
        if let Some(v) = flag("taskbarLocked") {
            c.taskbar_locked = v;
        }
        if let Some(v) = flag("ps") {
            c.ps = v;
        }
        if let Some(v) = text("psDir") {
            c.ps_dir = v.to_string();
        }
        if let Some(v) = flag("ime") {
            c.ime = v;
        }
        if let Some(v) = text("imeDir") {
            c.ime_dir = v.to_string();
        }
        if let Some(v) = flag("keyboard") {
            c.keyboard = v;
        }
        if let Some(v) = text("kbdDir") {
            c.kbd_dir = v.to_string();
        }
        if let Some(v) = text("disabledRegs") {
            c.disabled_regs = decode_list(v);
        }
        if let Some(v) = text("disabledBuiltinDrivers") {
            c.disabled_builtin_drivers = decode_list(v);
        }
        if let Some(v) = flag("backupIncludeSystem") {
            c.backup_include_system = v;
        }
        c
    }

    pub fn to_json(&self) -> String {
        let plain = json::write_object(&self.to_object());
        let mut out = String::from("\u{feff}{\n  // PanDaPE 自定义配置（界面保存会自动写入）\n");
        for line in plain.lines() {
            if line == "{" || line == "}" || line.trim().is_empty() {
                continue;
            }
            let key = line
                .trim_start()
                .trim_start_matches('"')
                .split('"')
                .next()
                .unwrap_or("");
            let comment = match key {
                "outputName" => "自定义内核文件名（保存在 data\\wim）",
                "recycle" => "桌面显示回收站：true / false",
                "taskbarCentered" => "任务栏图标居中：true / false",
                "taskbarLocked" => "锁定任务栏：true / false",
                "ps" => "集成 PowerShell 7：true / false",
                "psDir" => "PowerShell 7 源目录路径",
                "ime" => "集成输入法：true / false",
                "imeDir" => "输入法源目录路径",
                "keyboard" => "集成屏幕键盘：true / false",
                "kbdDir" => "屏幕键盘源目录路径",
                "disabledRegs" => "不导入的注册表文件名（换行分隔，留空全导入）",
                "disabledBuiltinDrivers" => "不内置的驱动包文件名（换行分隔，留空全选）",
                "backupIncludeSystem" => "本机驱动备份列表显示系统自带驱动：true / false",
                _ => "",
            };
            if !comment.is_empty() {
                out.push_str("  // ");
                out.push_str(comment);
                out.push('\n');
            }
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("}\n");
        out
    }

    pub fn from_json(text: &str) -> Self {
        Self::from_object(&json::read_object(text))
    }

    pub fn load(store_dir: &Path) -> Self {
        match fs::read_to_string(custom_config_path(store_dir)) {
            Ok(text) => Self::from_json(&text),
            Err(_) => Custom::default(),
        }
    }

    pub fn save(&self, store_dir: &Path) -> io::Result<()> {
        crate::settings::atomic_write(&custom_config_path(store_dir), &self.to_json())
    }
}

fn custom_config_path(store_dir: &Path) -> PathBuf {
    store_dir.join("custom.json")
}

// --- 目录扫描与内嵌注册表 -----------------------------------------------------

/// 目录里一个可见条目的快照（文件或驱动目录），供 UI 直接渲染而不每帧扫盘。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem {
    pub name: String,
    pub bytes: u64,
    pub is_dir: bool,
}

impl FileItem {
    pub fn size_label(&self) -> String {
        let mb = self.bytes as f64 / (1024.0 * 1024.0);
        if mb >= 1.0 {
            format!("{mb:.0} MB")
        } else {
            format!("{} KB", (self.bytes + 1023) / 1024)
        }
    }
}

const EMBEDDED_REG_NAME: &str = "01-PanDaPE-Custom.reg";
const EMBEDDED_REG_BYTES: &[u8] = include_bytes!("../assets/reg/01-PanDaPE-Custom.reg");
/// 绑定 PS7 开关的内嵌关联注册表（源文件使用 `PE_SW` 占位根，导入时映射到 `map.software`）。
const PS7_REG_BYTES: &[u8] = include_bytes!("../assets/reg/Pwsh7PE-offline.reg");

/// 确保 `data\reg` 存在；目录里没有任何 `.reg` 时释放内嵌默认文件兜底。
pub fn ensure_reg_dir(store_dir: &Path) -> io::Result<()> {
    let dir = store_dir.join("reg");
    crate::paths::ensure_dir(&dir)?;
    let has_reg = fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .any(|e| e.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("reg")));
    if !has_reg {
        fs::write(dir.join(EMBEDDED_REG_NAME), EMBEDDED_REG_BYTES)?;
    }
    Ok(())
}

/// 把内嵌默认 `.reg` 重新写回 `data\reg`（「恢复内置默认」按钮）。
pub fn restore_default_reg(store_dir: &Path) -> io::Result<PathBuf> {
    crate::paths::ensure_dir(&store_dir.join("reg"))?;
    let path = store_dir.join("reg").join(EMBEDDED_REG_NAME);
    fs::write(&path, EMBEDDED_REG_BYTES)?;
    Ok(path)
}

/// 扫描 `data\reg` 下的 `.reg` 文件，按文件名排序。
pub fn scan_reg_files(store_dir: &Path) -> Vec<FileItem> {
    let dir = store_dir.join("reg");
    let mut out: Vec<FileItem> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            if !path.is_file()
                || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("reg"))
            {
                return None;
            }
            Some(FileItem {
                name: path.file_name()?.to_string_lossy().into_owned(),
                bytes: e.metadata().ok()?.len(),
                is_dir: false,
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub(crate) fn has_inf_recursive(dir: &Path, depth: u8) -> bool {
    if depth > 3 {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("inf")) {
            return true;
        }
        if path.is_dir() && has_inf_recursive(&path, depth + 1) {
            return true;
        }
    }
    false
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| {
            let p = e.path();
            if p.is_dir() {
                dir_size(&p)
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

/// 扫描驱动包目录：支持 DriverIndexer `import` 接受的压缩包或含 `.inf` 的驱动文件夹。
pub fn scan_driver_packs(dir: &Path) -> Vec<FileItem> {
    let exts = ["7z", "zip", "cab", "wim", "rar"];
    let mut out: Vec<FileItem> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            if path.is_file() {
                let supported = path.extension().is_some_and(|ext| {
                    exts.iter().any(|known| ext.to_string_lossy().eq_ignore_ascii_case(known))
                });
                if !supported {
                    return None;
                }
                let bytes = e.metadata().ok()?.len();
                return Some(FileItem {
                    name: path.file_name()?.to_string_lossy().into_owned(),
                    bytes,
                    is_dir: false,
                });
            }
            if path.is_dir() && has_inf_recursive(&path, 0) {
                return Some(FileItem {
                    name: path.file_name()?.to_string_lossy().into_owned(),
                    bytes: dir_size(&path),
                    is_dir: true,
                });
            }
            None
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

// --- 注册表文本解码与键根改写（纯函数，单测覆盖） ------------------------------

#[link(name = "kernel32")]
extern "system" {
    fn MultiByteToWideChar(
        code_page: u32,
        flags: u32,
        src: *const u8,
        src_len: i32,
        dst: *mut u16,
        dst_len: i32,
    ) -> i32;
}

fn ansi_to_string(bytes: &[u8]) -> String {
    unsafe {
        let needed = MultiByteToWideChar(
            0,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        );
        if needed <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut wide = vec![0u16; needed as usize];
        let written = MultiByteToWideChar(
            0,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            needed,
        );
        crate::wide::from_wide_string(&wide[..written.max(0) as usize])
    }
}

/// Decodes a `.reg` file saved as UTF-16LE/BE, UTF-8 (with or without BOM) or ANSI.
pub fn decode_reg_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let body = &bytes[2..];
        let wide: Vec<u16> = body
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&wide);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let body = &bytes[2..];
        let wide: Vec<u16> = body
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&wide);
    }
    let utf8_slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(utf8_slice) {
        return text.to_string();
    }
    ansi_to_string(bytes)
}

#[derive(Debug, Clone)]
pub struct HiveRoots {
    pub software: String,
    pub system: String,
    pub default: String,
    pub user: String,
}

impl HiveRoots {
    pub fn under(hk_lm_prefix: &str) -> Self {
        Self {
            software: format!("{hk_lm_prefix}\\Tmp_SOFTWARE"),
            system: format!("{hk_lm_prefix}\\Tmp_SYSTEM"),
            default: format!("{hk_lm_prefix}\\Tmp_DEFAULT"),
            user: format!("{hk_lm_prefix}\\Tmp_USER"),
        }
    }
}

fn match_hive_prefix<'a>(key: &'a str, candidates: &[&str]) -> Option<&'a str> {
    for cand in candidates {
        if key.len() < cand.len() {
            continue;
        }
        let head = &key[..cand.len()];
        if head.eq_ignore_ascii_case(cand) {
            let tail = &key[cand.len()..];
            if tail.is_empty() || tail.starts_with('\\') {
                return Some(tail);
            }
        }
    }
    None
}

/// Rewrites one `.reg` section header to the offline `Tmp_*` mount points.
/// Returns `None` for roots we refuse to touch so `reg import` never writes live hives.
pub fn retarget_section_line(line: &str, map: &HiveRoots) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return None;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    let (delete_marker, key_path) = if let Some(rest) = inner.strip_prefix('-') {
        ("-", rest.trim())
    } else {
        ("", inner)
    };

    // `PE_SW` is the PE SOFTWARE root placeholder; unify it onto our mounted SOFTWARE hive.
    if let Some(tail) = match_hive_prefix(
        key_path,
        &[
            "HKEY_LOCAL_MACHINE\\SOFTWARE",
            "HKLM\\SOFTWARE",
            "HKEY_LOCAL_MACHINE\\PE_SW",
            "HKLM\\PE_SW",
        ],
    ) {
        return Some(format!("[{delete_marker}{}{tail}]", map.software));
    }
    if let Some(tail) =
        match_hive_prefix(key_path, &["HKEY_LOCAL_MACHINE\\SYSTEM", "HKLM\\SYSTEM"])
    {
        return Some(format!("[{delete_marker}{}{tail}]", map.system));
    }
    if let Some(tail) = match_hive_prefix(key_path, &["HKEY_USERS\\.DEFAULT", "HKU\\.DEFAULT"]) {
        return Some(format!("[{delete_marker}{}{tail}]", map.default));
    }
    if let Some(tail) = match_hive_prefix(key_path, &["HKEY_CURRENT_USER", "HKCU"]) {
        return Some(format!("[{delete_marker}{}{tail}]", map.user));
    }
    if let Some(tail) = match_hive_prefix(key_path, &["HKEY_CLASSES_ROOT", "HKCR"]) {
        return Some(format!("[{delete_marker}{}\\Classes{tail}]", map.software));
    }
    None
}

/// Converts one `.reg` text into a safe offline-importable body (always starting
/// with the 5.00 header). Sections pointing at unknown roots are skipped whole.
pub fn prepare_reg_import(text: &str, map: &HiveRoots) -> String {
    let mut out = String::from("Windows Registry Editor Version 5.00\r\n");
    let mut keep_section = false;
    let mut saw_section = false;

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            saw_section = true;
            if let Some(rewritten) = retarget_section_line(line, map) {
                keep_section = true;
                out.push_str(&rewritten);
                out.push_str("\r\n");
            } else {
                keep_section = false;
            }
            continue;
        }
        if line
            .trim()
            .eq_ignore_ascii_case("Windows Registry Editor Version 5.00")
            || trimmed.starts_with("REGEDIT4")
        {
            continue;
        }
        if !saw_section {
            if trimmed.starts_with(';') || trimmed.is_empty() {
                out.push_str(line);
                out.push_str("\r\n");
            }
            continue;
        }
        if keep_section {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out
}

/// Generates the `.reg` for the interface's own Explorer switches. Imported
/// after the user's `data\reg` files so the UI toggles always win.
pub fn build_ui_tweaks_reg(custom: &Custom, map: &HiveRoots) -> String {
    let base = format!(
        "{}\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer",
        map.user
    );
    let recycle_val = if custom.recycle {
        "dword:00000000"
    } else {
        "dword:00000001"
    };
    let center_val = if custom.taskbar_centered {
        "dword:00000001"
    } else {
        "dword:00000000"
    };
    let lock_val = if custom.taskbar_locked {
        "dword:00000000"
    } else {
        "dword:00000001"
    };

    format!(
        "Windows Registry Editor Version 5.00\r\n\
         \r\n\
         [{base}\\HideDesktopIcons\\NewStartPanel]\r\n\
         \"{{645FF040-5081-101B-9F08-00AA002F954E}}\"={recycle_val}\r\n\
         \r\n\
         [{base}\\HideDesktopIcons\\ClassicStartMenu]\r\n\
         \"{{645FF040-5081-101B-9F08-00AA002F954E}}\"={recycle_val}\r\n\
         \r\n\
         [{base}\\Advanced]\r\n\
         \"TaskbarAl\"={center_val}\r\n\
         \"TaskbarSizeMove\"={lock_val}\r\n"
    )
}

fn write_utf16le_reg(path: &Path, text: &str) -> io::Result<()> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(path, bytes)
}

// --- 路径、外部工具与前置检查 -------------------------------------------------

/// Finds a helper tool under `Bin\Tools` (`x64` / `x86` subfolder first, then flat).
pub fn find_helper(exe: &str) -> Option<PathBuf> {
    let arch = crate::paths::tools_arch_dir().join(exe);
    if arch.is_file() {
        return Some(arch);
    }
    let flat = crate::paths::tools_dir().join(exe);
    if flat.is_file() {
        return Some(flat);
    }
    crate::paths::find_system_tool(exe)
}

pub fn wimlib_tool() -> Result<PathBuf, Failure> {
    let exe = find_helper("wimlib-imagex.exe").ok_or_else(|| {
        failure("PD-6002", "找不到 wimlib-imagex.exe，请放进 Bin\\Tools\\x64 或 Bin\\Tools")
    })?;
    let dll = exe
        .parent()
        .unwrap_or(Path::new("."))
        .join("libwim-15.dll");
    if !dll.is_file() {
        return Err(failure(
            "PD-6002",
            format!(
                "wimlib-imagex.exe 旁边缺少 libwim-15.dll（目录：{}）",
                exe.parent().unwrap_or(Path::new(".")).display()
            ),
        ));
    }
    Ok(exe)
}

fn system_tool(name: &str) -> PathBuf {
    crate::paths::find_system_tool(name).unwrap_or_else(|| PathBuf::from(name))
}

/// Everything needed for one custom-kernel build.
#[derive(Debug, Clone)]
pub struct Write {
    /// 底本镜像（固定用内置原版 `Bin\boot\BOOT\boot.wim`，保证结果干净可重复）。
    pub source_wim: PathBuf,
    /// 最终输出（`data\wim\<name>.wim`）。
    pub output_wim: PathBuf,
    pub store_dir: PathBuf,
}

impl Write {
    pub fn bundled(output_name: &str) -> Self {
        Self {
            source_wim: crate::paths::boot_wim(),
            output_wim: crate::paths::custom_wim_path(output_name),
            store_dir: crate::paths::store_dir(),
        }
    }

    pub fn output_file_name(&self) -> String {
        self.output_wim
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| DEFAULT_OUTPUT_NAME.to_string())
    }
}

/// Pre-flight check shown on the custom page and before starting the job.
pub fn blocker(write: &Write, custom: &Custom) -> Option<Failure> {
    if !write.source_wim.is_file() {
        return Some(failure(
            "PD-6001",
            format!("找不到内置原版内核：{}", write.source_wim.display()),
        ));
    }
    if let Err(err) = wimlib_tool() {
        return Some(err);
    }
    if find_helper("ru.exe").is_none() {
        return Some(failure(
            "PD-6003",
            "找不到 ru.exe，请放进 Bin\\Tools\\x64 或 Bin\\Tools",
        ));
    }
    if !selected_builtin_drivers(custom).is_empty()
        && find_helper("DriverIndexer.exe").is_none()
    {
        return Some(failure(
            "PD-6005",
            "勾选了内置驱动包，但找不到 DriverIndexer.exe（放 Bin\\Tools\\x64 或 Bin\\Tools）",
        ));
    }
    None
}

/// PS7 source directory: explicit `ps_dir` override, else bundled `Bin\Components\PowerShell`.
pub fn ps_source_dir(ps_dir: &str) -> PathBuf {
    let trimmed = ps_dir.trim();
    if trimmed.is_empty() {
        crate::paths::ps7_payload_dir()
    } else {
        PathBuf::from(trimmed)
    }
}

fn selected_component_dirs(custom: &Custom) -> Vec<(String, PathBuf, PathBuf)> {
    let groups = [
        (
            custom.ps,
            ps_source_dir(&custom.ps_dir),
            r"Program Files\PowerShell",
            "PowerShell 7",
        ),
        (
            custom.ime,
            PathBuf::from(custom.ime_dir.trim()),
            r"PanDaPE\HRime",
            "HRime 输入法",
        ),
        (
            custom.keyboard,
            PathBuf::from(custom.kbd_dir.trim()),
            r"PanDaPE\HKeyboard",
            "屏幕键盘",
        ),
    ];
    groups
        .into_iter()
        .filter(|(on, src, _, _)| *on && !src.as_os_str().is_empty())
        .map(|(_, src, dst, label)| (label.to_string(), src, PathBuf::from(dst)))
        .collect()
}

/// Returns `(enabled, on_disk_exists)` for each component source folder (UI hints).
pub fn component_source_status(custom: &Custom) -> [(bool, bool); 3] {
    let dirs = [
        (custom.ps, ps_source_dir(&custom.ps_dir)),
        (custom.ime, PathBuf::from(custom.ime_dir.trim())),
        (custom.keyboard, PathBuf::from(custom.kbd_dir.trim())),
    ];
    dirs.map(|(on, dir)| (on, !dir.as_os_str().is_empty() && dir.is_dir()))
}

pub fn selected_builtin_drivers(custom: &Custom) -> Vec<PathBuf> {
    scan_driver_packs(&crate::paths::custom_drivers_dir(true))
        .into_iter()
        .filter(|item| !custom.disabled_builtin_drivers.contains(&item.name))
        .map(|item| crate::paths::custom_drivers_dir(true).join(item.name))
        .collect()
}

/// External driver packs the user kept checked, as full source paths. Shared by
/// the preview on the custom page and by `job` payload planning.
pub fn selected_external_driver_paths(off_list: &str) -> Vec<PathBuf> {
    let off: Vec<String> = off_list
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    scan_driver_packs(&crate::paths::custom_drivers_dir(false))
        .into_iter()
        .filter(|item| !off.contains(&item.name))
        .map(|item| crate::paths::custom_drivers_dir(false).join(item.name))
        .collect()
}

// --- 执行 ---------------------------------------------------------------------

fn failure(code: &str, detail: impl Into<String>) -> Failure {
    Failure::new(error::require(code)).with_detail(detail)
}

fn reg_command() -> PathBuf {
    system_tool("reg.exe")
}

fn run_checked(spec: &CommandSpec, code: &str, what: &str) -> Result<process::CommandOutput, Failure> {
    let out = process::run(spec);
    if out.succeeded() {
        Ok(out)
    } else {
        Err(failure(
            code,
            format!("{what}失败（退出码 {:?}）：\n{}", out.exit_code, out.tail(8)),
        ))
    }
}

/// Long-running step wrapper: keeps reporting smooth sub-step progress in
/// `[start, end]` while the helper runs instead of freezing at one percent for
/// minutes. The bar always lands below `end` until the process actually exits.
pub(crate) fn run_checked_span(
    spec: &CommandSpec,
    code: &str,
    what: &str,
    caption: &str,
    start: f32,
    end: f32,
    expected_secs: f32,
    report: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    report(Progress::new(caption, start));
    let t0 = std::time::Instant::now();
    let mut last_sent = start;
    let out = process::run_with_heartbeat(spec, || {
        let frac = 1.0 - (-t0.elapsed().as_secs_f32() / expected_secs).exp();
        let p = start + (end - start) * frac.min(0.95);
        if p - last_sent >= 0.005 {
            last_sent = p;
            report(Progress::new(caption, p));
        }
    });
    if out.succeeded() {
        Ok(())
    } else {
        Err(failure(
            code,
            format!("{what}失败（退出码 {:?}）：\n{}", out.exit_code, out.tail(8)),
        ))
    }
}

fn unload_hive(point: &str) {
    for _ in 0..4 {
        let out = process::run(
            &CommandSpec::new(reg_command())
                .arg("unload")
                .arg(format!("HKLM\\{point}")),
        );
        if out.succeeded() {
            return;
        }
        thread::sleep(Duration::from_millis(350));
    }
}

pub(crate) fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<u64> {
    fs::create_dir_all(dst)?;
    let mut count = 0u64;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            count += copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
            count += 1;
        }
    }
    Ok(count)
}

/// Executes the full wimlib pipeline and returns the generated `.wim` path.
/// Always unloads any mounted `HKLM\Tmp_*` hives before returning, and never
/// touches the original `Bin\boot\BOOT\boot.wim`.
pub fn write(write: &Write, custom: &Custom, report: Reporter<'_>) -> Result<PathBuf, Failure> {
    if let Some(failure) = blocker(write, custom) {
        return Err(failure);
    }

    let work_root = write
        .store_dir
        .join("wim")
        .join(format!("_work_{}", std::process::id()));
    if work_root.exists() {
        let _ = fs::remove_dir_all(&work_root);
    }
    let root_x = work_root.join("X");
    let side = work_root.join("side");
    crate::paths::ensure_dir(&root_x)
        .and_then(|_| crate::paths::ensure_dir(&side))
        .map_err(|err| failure("PD-6004", format!("无法创建工作目录 {}：{err}", work_root.display())))?;

    let mut mounted_points: Vec<String> = Vec::new();
    let outcome = build_unpacked(write, custom, &root_x, &side, &mut mounted_points, report);
    for point in mounted_points.iter().rev() {
        unload_hive(point);
    }
    if let Err(failure) = outcome {
        let _ = fs::remove_dir_all(&work_root);
        return Err(failure);
    }

    thread::sleep(Duration::from_millis(300));

    report(Progress::new("压缩离线注册表", 0.76));
    if let Ok(ru) = ru_tool() {
        for hive_name in ["SYSTEM", "SOFTWARE"] {
            let hive_path = root_x.join(r"Windows\System32\config").join(hive_name);
            if hive_path.is_file() {
                let out = process::run(
                    &CommandSpec::new(&ru)
                        .arg("-accepteula")
                        .arg("-h")
                        .arg(&hive_path),
                );
                if !out.succeeded() {
                    let _ = fs::remove_dir_all(&work_root);
                    return Err(failure(
                        "PD-6004",
                        format!("ru.exe 压缩 {hive_name} 失败：{}", out.tail(6)),
                    ));
                }
            }
        }
    }

    let config_dir = root_x.join(r"Windows\System32\config");
    if let Ok(entries) = fs::read_dir(&config_dir) {
        for entry in entries.filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.is_file() {
                if let Some(ext) = path.extension() {
                    let ext = ext.to_string_lossy().to_ascii_lowercase();
                    // ru.exe -h leaves .LOG* plus .TM.blf / .regtrans-ms beside the hive.
                    if matches!(
                        ext.as_str(),
                        "log" | "log1" | "log2" | "log3" | "blf" | "regtrans-ms"
                    ) {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }
    }

    let partial = write
        .store_dir
        .join("wim")
        .join(format!(".{}.partial.wim", std::process::id()));
    let _ = fs::remove_file(&partial);

    let wimlib = wimlib_tool()?;
    let capture = CommandSpec::new(&wimlib)
        .arg("capture")
        .arg(&root_x)
        .arg(&partial)
        .arg("WindowsPE")
        .arg("--boot")
        .arg("--compress=lzx")
        .arg("--rebuild")
        .arg("--no-progress");
    if let Err(err) = run_checked_span(&capture, "PD-6006", "wimlib 封装内核", "封装新内核镜像", 0.82, 0.98, 120.0, report) {
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_dir_all(&work_root);
        return Err(err);
    }

    let size = fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
    if size < 8 * 1024 * 1024 {
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_dir_all(&work_root);
        return Err(failure(
            "PD-6006",
            format!("封装出的镜像体积异常（{size} 字节）"),
        ));
    }

    if let Some(parent) = write.output_wim.parent() {
        crate::paths::ensure_dir(parent)
            .map_err(|err| failure("PD-6006", format!("无法创建输出目录：{err}")))?;
    }
    if write.output_wim.exists() {
        fs::remove_file(&write.output_wim).map_err(|err| {
            failure(
                "PD-6006",
                format!("无法替换已有文件 {}：{err}", write.output_wim.display()),
            )
        })?;
    }
    fs::rename(&partial, &write.output_wim)
        .map_err(|err| failure("PD-6006", format!("保存内核文件失败：{err}")))?;

    let _ = fs::remove_dir_all(&work_root);
    report(Progress::new("完成", 1.0));
    Ok(write.output_wim.clone())
}

fn ru_tool() -> Result<PathBuf, Failure> {
    find_helper("ru.exe")
        .ok_or_else(|| failure("PD-6003", "找不到 ru.exe（放 Bin\\Tools\\x64 或 Bin\\Tools）"))
}

fn build_unpacked(
    write: &Write,
    custom: &Custom,
    root_x: &Path,
    side: &Path,
    mounted_points: &mut Vec<String>,
    report: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    let wimlib = wimlib_tool()?;
    let apply = CommandSpec::new(&wimlib)
        .arg("apply")
        .arg(&write.source_wim)
        .arg("1")
        .arg(root_x)
        .arg("--no-acls")
        .arg("--no-progress");
    run_checked_span(&apply, "PD-6002", "wimlib 解包内核", "解包原版内核到临时目录", 0.04, 0.30, 90.0, report)?;

    let hive_specs = [
        ("Tmp_SOFTWARE", r"Windows\System32\config\SOFTWARE"),
        ("Tmp_SYSTEM", r"Windows\System32\config\SYSTEM"),
        ("Tmp_DEFAULT", r"Windows\System32\config\DEFAULT"),
        ("Tmp_USER", r"Users\Default\NTUSER.DAT"),
    ];
    report(Progress::new("挂载离线注册表", 0.3));
    for (point, rel) in hive_specs {
        let hive_path = root_x.join(rel);
        if !hive_path.is_file() {
            continue;
        }
        let out = process::run(
            &CommandSpec::new(reg_command())
                .arg("load")
                .arg(format!("HKLM\\{point}"))
                .arg(&hive_path),
        );
        if !out.succeeded() {
            return Err(failure(
                "PD-6004",
                format!("挂载注册表 {point} 失败：{}", out.tail(5)),
            ));
        }
        grant_hive_full_control(point);
        mounted_points.push(point.to_string());
    }

    let user_root = if mounted_points.iter().any(|p| p == "Tmp_USER") {
        "HKLM\\Tmp_USER"
    } else {
        "HKLM\\Tmp_DEFAULT"
    };
    let map = HiveRoots {
        software: "HKLM\\Tmp_SOFTWARE".to_string(),
        system: "HKLM\\Tmp_SYSTEM".to_string(),
        default: "HKLM\\Tmp_DEFAULT".to_string(),
        user: user_root.to_string(),
    };

    report(Progress::new("导入自定义注册表", 0.42));
    let reg_dir = write.store_dir.join("reg");
    ensure_reg_dir(&write.store_dir)
        .map_err(|err| failure("PD-6004", format!("准备注册表目录失败：{err}")))?;

    let reg_files: Vec<FileItem> = scan_reg_files(&write.store_dir)
        .into_iter()
        .filter(|item| !custom.disabled_regs.contains(&item.name))
        .collect();

    for (index, item) in reg_files.iter().enumerate() {
        let raw = fs::read(reg_dir.join(&item.name))
            .map_err(|err| failure("PD-6004", format!("读取 {} 失败：{err}", item.name)))?;
        let decoded = decode_reg_bytes(&raw);
        let prepared = prepare_reg_import(&decoded, &map);
        let file_path = side.join(format!("user-{index:02}.reg"));
        write_utf16le_reg(&file_path, &prepared)
            .map_err(|err| failure("PD-6004", format!("写入临时注册表失败：{err}")))?;
        run_checked(
            &CommandSpec::new(reg_command()).arg("import").arg(&file_path),
            "PD-6004",
            &format!("导入 {}", item.name),
        )?;
    }

    if custom.ps {
        report(Progress::new("导入 PS7 关联注册表", 0.5));
        let ps_prepared = prepare_reg_import(&decode_reg_bytes(PS7_REG_BYTES), &map);
        let ps_path = side.join("ps7-offline.reg");
        write_utf16le_reg(&ps_path, &ps_prepared)
            .map_err(|err| failure("PD-6004", format!("写入 PS7 注册表失败：{err}")))?;
        run_checked(
            &CommandSpec::new(reg_command()).arg("import").arg(&ps_path),
            "PD-6004",
            "导入 PS7 关联注册表",
        )?;
    }

    report(Progress::new("写入界面外观注册表", 0.52));
    let ui_reg = build_ui_tweaks_reg(custom, &map);
    let ui_path = side.join("ui-tweaks.reg");
    write_utf16le_reg(&ui_path, &ui_reg)
        .map_err(|err| failure("PD-6004", format!("写入开关注册表失败：{err}")))?;
    run_checked(
        &CommandSpec::new(reg_command()).arg("import").arg(&ui_path),
        "PD-6004",
        "导入界面开关注册表",
    )?;

    // Unload registry hives before driver injection and packing so hive files
    // are flushed and DriverIndexer never sees mounted hive locks.
    for point in mounted_points.drain(..).rev() {
        unload_hive(&point);
    }

    let components = selected_component_dirs(custom);
    let total_c = components.len().max(1) as f32;
    for (index, (label, src, rel_dst)) in components.iter().enumerate() {
        if !src.is_dir() {
            continue;
        }
        report(Progress::new(
            format!("写入组件：{label}"),
            0.54 + 0.06 * (index as f32 / total_c),
        ));
        copy_dir_recursive(src, &root_x.join(rel_dst))
            .map_err(|err| failure("PD-6003", format!("复制组件 {label} 到内核失败：{err}")))?;
    }

    let packs = selected_builtin_drivers(custom);
    if !packs.is_empty() {
        let indexer = find_helper("DriverIndexer.exe")
            .ok_or_else(|| failure("PD-6005", "找不到 DriverIndexer.exe"))?;
        let total_p = packs.len() as f32;
        for (index, pack) in packs.iter().enumerate() {
            let span_start = 0.6 + 0.16 * (index as f32 / total_p);
            let span_end = 0.6 + 0.16 * ((index + 1) as f32 / total_p);
            let caption = format!(
                "集成驱动包 {}",
                pack.file_name().unwrap_or_default().to_string_lossy()
            );
            run_checked_span(
                &CommandSpec::new(&indexer).arg("import").arg(root_x).arg(pack),
                "PD-6005",
                "DriverIndexer 导入驱动",
                &caption,
                span_start,
                span_end,
                30.0,
                report,
            )?;
        }
    }

    Ok(())
}

// --- Win32 离线 hive 赋权（替代 SetACL.exe） -----------------------------------

#[repr(C)]
struct TrusteeW {
    p_multiple_trustee: *mut c_void,
    multiple_trustee_operation: u32,
    trustee_form: u32,
    trustee_type: u32,
    ptstr_name: *mut u16,
}

#[repr(C)]
struct ExplicitAccessW {
    grf_access_permissions: u32,
    grf_access_mode: u32,
    grf_inheritance: u32,
    trustee: TrusteeW,
}

#[link(name = "advapi32")]
extern "system" {
    fn CreateWellKnownSid(
        well_known_sid_type: u32,
        domain_sid: *mut c_void,
        domain_sid_ptr: *mut u8,
        cb_sid: *mut u32,
    ) -> i32;
    fn SetEntriesInAclW(
        count_of_explicit_entries: u32,
        list_of_explicit_entries: *const ExplicitAccessW,
        old_acl: *const c_void,
        new_acl: *mut *mut c_void,
    ) -> u32;
    fn SetNamedSecurityInfoW(
        object_name: *mut u16,
        object_type: u32,
        security_info: u32,
        owner: *mut c_void,
        group: *mut c_void,
        dacl: *mut c_void,
        sacl: *mut c_void,
    ) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(mem: *mut c_void) -> *mut c_void;
}

/// Grants `Everyone` full control over `HKLM\<point>` (and subkeys) so `reg import`
/// does not trip over TrustedInstaller-owned keys in offline hives.
fn grant_hive_full_control(point: &str) {
    const WIN_WORLD_SID: u32 = 1;
    const SE_REGISTRY_KEY: u32 = 4;
    const OWNER_SECURITY_INFORMATION: u32 = 0x0000_0001;
    const DACL_SECURITY_INFORMATION: u32 = 0x0000_0004;
    const GENERIC_ALL: u32 = 0x1000_0000;
    const GRANT_ACCESS: u32 = 1;
    const SUB_CONTAINERS_AND_OBJECTS_INHERIT: u32 = 0x0003;
    const TRUSTEE_IS_SID: u32 = 0;

    unsafe {
        let mut sid = [0u8; 68];
        let mut sid_len = sid.len() as u32;
        if CreateWellKnownSid(
            WIN_WORLD_SID,
            std::ptr::null_mut(),
            sid.as_mut_ptr(),
            &mut sid_len,
        ) == 0
        {
            return;
        }
        let ea = ExplicitAccessW {
            grf_access_permissions: GENERIC_ALL,
            grf_access_mode: GRANT_ACCESS,
            grf_inheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            trustee: TrusteeW {
                p_multiple_trustee: std::ptr::null_mut(),
                multiple_trustee_operation: 0,
                trustee_form: TRUSTEE_IS_SID,
                trustee_type: 5,
                ptstr_name: sid.as_mut_ptr() as *mut u16,
            },
        };
        let mut acl: *mut c_void = std::ptr::null_mut();
        let rc = SetEntriesInAclW(1, &ea, std::ptr::null(), &mut acl);
        if rc != 0 || acl.is_null() {
            return;
        }
        let mut path = to_wide(format!("MACHINE\\{point}"));
        SetNamedSecurityInfoW(
            path.as_mut_ptr(),
            SE_REGISTRY_KEY,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            sid.as_mut_ptr() as *mut c_void,
            std::ptr::null_mut(),
            acl,
            std::ptr::null_mut(),
        );
        LocalFree(acl);
    }
}

// --- 测试 ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_json_round_trips_all_fields() {
        let mut c = Custom::default();
        c.output_name = "my_pe".into();
        c.recycle = false;
        c.ps = true;
        c.ps_dir = r"D:\tools\ps7".into();
        c.disabled_regs = vec!["a.reg".into(), "b c.reg".into()];
        c.disabled_builtin_drivers = vec!["net.7z".into()];
        c.backup_include_system = true;
        let back = Custom::from_json(&c.to_json());
        assert_eq!(back, c);
    }

    #[test]
    fn default_reg_bytes_decode_as_utf16() {
        let text = decode_reg_bytes(EMBEDDED_REG_BYTES);
        assert!(text.starts_with("Windows Registry Editor Version 5.00"), "{text}");
        assert!(text.contains(r"[HKLM\SOFTWARE\PanDaPE]"));
    }

    #[test]
    fn retarget_only_touches_section_roots_and_maps_user_and_classes_safely() {
        let map = HiveRoots::under("HKLM");
        assert_eq!(
            retarget_section_line(r"[HKLM\SOFTWARE\Classes\Test]", &map).unwrap(),
            r"[HKLM\Tmp_SOFTWARE\Classes\Test]"
        );
        assert_eq!(
            retarget_section_line("  [-hkey_local_machine\\system\\ControlSet001]  ", &map).unwrap(),
            "[-HKLM\\Tmp_SYSTEM\\ControlSet001]"
        );
        assert_eq!(
            retarget_section_line(r"[HKCU\Software\Explorer]", &map).unwrap(),
            r"[HKLM\Tmp_USER\Software\Explorer]"
        );
        assert_eq!(
            retarget_section_line(r"[HKEY_USERS\.DEFAULT\Control Panel]", &map).unwrap(),
            r"[HKLM\Tmp_DEFAULT\Control Panel]"
        );
        assert_eq!(
            retarget_section_line(r"[HKCR\.txt]", &map).unwrap(),
            r"[HKLM\Tmp_SOFTWARE\Classes\.txt]"
        );
        assert_eq!(
            retarget_section_line(r"[HKEY_LOCAL_MACHINE\PE_SW\Classes\.ps1]", &map).unwrap(),
            r"[HKLM\Tmp_SOFTWARE\Classes\.ps1]"
        );
        assert_eq!(
            retarget_section_line(r"[HKLM\PE_SW\Microsoft\Windows]", &map).unwrap(),
            r"[HKLM\Tmp_SOFTWARE\Microsoft\Windows]"
        );
        assert!(retarget_section_line(r"[HKLM\PE_SW2\Foo]", &map).is_none());
        assert!(retarget_section_line(r"[HKLM\SOFTWARE2\Foo]", &map).is_none());
        assert!(retarget_section_line(r"[HKLM\HARDWARE\DESCRIPTION]", &map).is_none());
        assert!(retarget_section_line(r"  ; [HKLM\SOFTWARE\Comment]", &map).is_none());
    }

    #[test]
    fn prepare_reg_import_never_leaks_live_hkcu_or_unknown_hives() {
        let map = HiveRoots::under("HKLM");
        let input = r#"Windows Registry Editor Version 5.00

[HKEY_CURRENT_USER\Software\Test]
"RootNote"="HKLM\SOFTWARE\keep-me-intact"

[HKEY_LOCAL_MACHINE\SAM\SAM]
"Admin"=dword:00000001

[HKLM\SYSTEM\CurrentControlSet\Services]
"Type"=dword:00000002
"#;
        let out = prepare_reg_import(input, &map);
        assert!(out.contains(r"[HKLM\Tmp_USER\Software\Test]"), "{out}");
        assert!(
            out.contains(r#""RootNote"="HKLM\SOFTWARE\keep-me-intact""#),
            "value strings must not be altered: {out}"
        );
        assert!(!out.contains("SAM"), "SAM live hive must be skipped: {out}");
        assert!(out.contains(r"[HKLM\Tmp_SYSTEM\CurrentControlSet\Services]"));
        assert!(!out.contains("HKEY_CURRENT_USER\\"));
    }

    #[test]
    fn ui_tweaks_reg_reflects_all_three_switches() {
        let map = HiveRoots::under("HKLM");
        let mut c = Custom::default();
        let on = build_ui_tweaks_reg(&c, &map);
        assert!(on.contains("\"TaskbarAl\"=dword:00000001"));
        assert!(on.contains("\"TaskbarSizeMove\"=dword:00000000"));
        c.recycle = false;
        c.taskbar_centered = false;
        c.taskbar_locked = false;
        let off = build_ui_tweaks_reg(&c, &map);
        assert!(off.contains("\"{645FF040-5081-101B-9F08-00AA002F954E}\"=dword:00000001"));
        assert!(off.contains("\"TaskbarAl\"=dword:00000000"));
        assert!(off.contains("\"TaskbarSizeMove\"=dword:00000001"));
        assert!(!off.contains("HKEY_CURRENT_USER"));
    }

    #[test]
    fn ps7_embedded_reg_targets_powershell_root_and_maps_all_pe_sw_sections() {
        let map = HiveRoots::under("HKLM");
        let decoded = decode_reg_bytes(PS7_REG_BYTES);
        let out = prepare_reg_import(&decoded, &map);
        assert!(!out.contains("PE_SW"), "no PE_SW placeholder may survive: {out}");
        assert!(
            out.contains(r"[HKLM\Tmp_SOFTWARE\Classes\Pwsh.ScriptFile]"),
            "{out}"
        );
        assert!(
            out.contains(
                r"[HKLM\Tmp_SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\pwsh.exe]"
            ),
            "{out}"
        );
        assert!(
            out.contains(r#"X:\\Program Files\\PowerShell\\pwsh.exe"#),
            "{out}"
        );

        let mut c = Custom::default();
        c.ps = true;
        let dirs = selected_component_dirs(&c);
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].1, crate::paths::ps7_payload_dir());
        assert_eq!(dirs[0].2, PathBuf::from(r"Program Files\PowerShell"));
        assert!(!dirs[0].2.ends_with("7"));

        c.ps_dir = r"D:\custom\ps".into();
        let dirs = selected_component_dirs(&c);
        assert_eq!(dirs[0].1, PathBuf::from(r"D:\custom\ps"));
    }

    #[test]
    fn disabled_lists_toggle_without_duplicates() {
        let mut c = Custom::default();
        c.apply(Edit::ToggleReg("x.reg".into()));
        assert_eq!(c.disabled_regs, vec!["x.reg".to_string()]);
        c.apply(Edit::ToggleReg("x.reg".into()));
        assert!(c.disabled_regs.is_empty());
    }
}
