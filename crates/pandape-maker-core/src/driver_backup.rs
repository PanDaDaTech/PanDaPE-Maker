//! 本机驱动读取、按类别分组导出备份为 7z，以及外部驱动包导入内置目录。
//!
//! 参考 Dism++ 驱动管理：
//! - `list_system_drivers` 调 `DriverIndexer list` 读取当前系统驱动（只读）；
//! - `export_to_7z` 按选中的 `Class Name` 调 `DriverIndexer export` 导出一次到临时目录，
//!   再用独立 `7za.exe` 把每个类别目录压成 `<类别>.7z` 放进内置驱动目录（不覆盖已有同名文件）；
//! - `copy_driver_sources` 把用户自己提供的压缩包或驱动文件夹拷进 `data\drivers\builtin`。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::custom::{self, FileItem};
use crate::job::{Progress, Reporter};
use crate::process::{self, CommandSpec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostDriver {
    /// DriverStore 中的 INF 完整路径（唯一标识一个驱动包）。
    pub inf_path: String,
    /// 发布后的 INF 名（第三方为 `oemX.inf`），`export -i` 用。
    pub oem_name: String,
    /// 英文类别名（如 `Display`、`System`、`MEDIA`），`export -c` 用。
    pub class_name: String,
    /// 本地化类别描述（如 `显示适配器`、`系统设备`），界面展示用。
    pub class_desc: String,
    pub provider: String,
    pub size_bytes: u64,
    pub inbox: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverClassGroup {
    pub class_name: String,
    pub class_desc: String,
    pub count: usize,
    pub bytes: u64,
}

/// 与 `FileItem::size_label` 一致的体积格式。
pub fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{} KB", (bytes + 1023) / 1024)
    }
}

/// 解析 `DriverIndexer list` 输出的键值块（以 `Driver Info:` 分隔）。
pub fn parse_driver_list(output: &str) -> Vec<HostDriver> {
    let mut out = Vec::new();
    for block in output.split("Driver Info:").skip(1) {
        let mut inf_path = None;
        let mut oem_name = String::new();
        let mut class_name = String::new();
        let mut class_desc = String::new();
        let mut provider = String::new();
        let mut size_bytes = 0u64;
        let mut inbox = false;
        for line in block.lines() {
            let Some((key, value)) = line.split_once(':') else { continue };
            let value = value.trim();
            match key.trim() {
                "Inf Path" => inf_path = Some(value.to_string()),
                "OEM Name" => oem_name = value.to_string(),
                "Class Name" => class_name = value.to_string(),
                "Class Desc" => class_desc = value.to_string(),
                "Provider" => provider = value.to_string(),
                "Size" => size_bytes = value.parse().unwrap_or(0),
                "Inbox" => inbox = value.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        if let Some(path) = inf_path {
            let display_class = if class_desc.is_empty() {
                if class_name.is_empty() { "其他设备".to_string() } else { class_name.clone() }
            } else {
                class_desc
            };
            out.push(HostDriver {
                inf_path: path,
                oem_name,
                class_name,
                class_desc: display_class,
                provider,
                size_bytes,
                inbox,
            });
        }
    }
    out
}

/// 按英文 `class_name` 聚合类别（`-c` 过滤要用英文类名），按中文显示名排序。
pub fn group_classes(drivers: &[HostDriver]) -> Vec<DriverClassGroup> {
    let mut map: BTreeMap<String, (String, usize, u64)> = BTreeMap::new();
    for d in drivers {
        let entry = map.entry(d.class_name.clone()).or_insert_with(|| (d.class_desc.clone(), 0, 0));
        entry.1 += 1;
        entry.2 += d.size_bytes;
    }
    let mut groups: Vec<DriverClassGroup> = map
        .into_iter()
        .map(|(class_name, (class_desc, count, bytes))| DriverClassGroup { class_name, class_desc, count, bytes })
        .collect();
    groups.sort_by(|a, b| a.class_desc.cmp(&b.class_desc).then_with(|| a.class_name.cmp(&b.class_name)));
    groups
}

fn system_root() -> PathBuf {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    PathBuf::from(format!("{}\\", drive.trim_end_matches('\\')))
}

fn fail_detail(err: crate::error::Failure) -> String {
    let code = err.code().to_string();
    err.context.detail.unwrap_or(code)
}

/// 后台线程执行：列出当前系统驱动（`include_system` 对应 `DriverIndexer list -s`）。
pub fn list_system_drivers(include_system: bool) -> Result<Vec<HostDriver>, String> {
    let indexer = custom::find_helper("DriverIndexer.exe")
        .ok_or_else(|| "找不到 DriverIndexer.exe（应在 Bin\\Tools）".to_string())?;
    let mut spec = CommandSpec::new(indexer).arg("list").arg(system_root());
    if include_system {
        spec = spec.arg("-s");
    }
    let out = process::run(&spec);
    if !out.succeeded() {
        return Err(format!("读取驱动列表失败（退出码 {}）：{}", out.exit_code, out.tail(4)));
    }
    let drivers = parse_driver_list(&out.output);
    if drivers.is_empty() && !out.output.trim().is_empty() {
        return Err("驱动列表解析为空".to_string());
    }
    Ok(drivers)
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn unique_7z_path(dir: &Path, base_name: &str) -> PathBuf {
    let first = dir.join(base_name);
    if !first.exists() {
        return first;
    }
    let stem = base_name.strip_suffix(".7z").unwrap_or(base_name);
    for i in 2..=9999u32 {
        let cand = dir.join(format!("{stem}-{i}.7z"));
        if !cand.exists() {
            return cand;
        }
    }
    dir.join(format!("{stem}-{}.7z", std::process::id()))
}

/// 按选中 `class_names` 导出并逐类别压成 `.7z` 写入 `dest_dir`（不覆盖已有同名文件）。返回生成的包数。
pub fn export_to_7z(
    class_names: &[String],
    include_system: bool,
    dest_dir: &Path,
    report: Reporter<'_>,
) -> Result<usize, String> {
    if class_names.is_empty() {
        return Err("没有勾选要导出的驱动类别".to_string());
    }
    let indexer = custom::find_helper("DriverIndexer.exe")
        .ok_or_else(|| "找不到 DriverIndexer.exe".to_string())?;
    let sevenza = custom::find_helper("7za.exe")
        .ok_or_else(|| "找不到 7za.exe（应在 Bin\\Tools）".to_string())?;
    fs::create_dir_all(dest_dir).map_err(|e| format!("无法创建内置驱动目录：{e}"))?;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("pandape-drv-export-{}-{stamp}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("无法创建导出临时目录：{e}"))?;
    let _guard = TempDirGuard(tmp.clone());

    let export_root = tmp.join("export");
    let mut spec = CommandSpec::new(&indexer)
        .arg("export")
        .arg(system_root())
        .arg(&export_root);
    if include_system {
        spec = spec.arg("-s");
    }
    for c in class_names {
        spec = spec.arg("-c").arg(c);
    }
    custom::run_checked_span(
        &spec,
        "PD-6005",
        "导出驱动",
        "正在导出选中类别的驱动文件",
        0.04,
        0.45,
        60.0,
        report,
    )
    .map_err(fail_detail)?;

    let mut cat_dirs: Vec<PathBuf> = fs::read_dir(&export_root)
        .map_err(|e| format!("读取导出目录失败：{e}"))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    cat_dirs.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    if cat_dirs.is_empty() {
        return Err("未导出到任何驱动文件（选中类别可能不存在）".to_string());
    }

    let total = cat_dirs.len() as f32;
    let mut written = 0usize;
    for (i, cat_dir) in cat_dirs.iter().enumerate() {
        let folder_name = cat_dir
            .file_name()
            .map(|n| n.to_string_lossy().replace(['/', '\\', ':'], "_"))
            .unwrap_or_else(|| format!("drivers-{i}"));
        let target = unique_7z_path(dest_dir, &format!("{folder_name}.7z"));
        let caption = format!("打包 {}（{}/{}）", folder_name, i + 1, cat_dirs.len());
        let start = 0.45 + 0.53 * (i as f32 / total);
        let end = 0.45 + 0.53 * ((i + 1) as f32 / total);
        let spec7z = CommandSpec::new(&sevenza)
            .arg("a")
            .arg("-t7z")
            .arg("-mx5")
            .arg(&target)
            .arg(cat_dir.join("*"));
        if let Err(err) = custom::run_checked_span(&spec7z, "PD-6005", "压缩驱动包", &caption, start, end, 30.0, report) {
            let _ = fs::remove_file(&target);
            return Err(fail_detail(err));
        }
        written += 1;
    }
    report(Progress::new("驱动导出完成", 1.0));
    Ok(written)
}

/// 用户「添加驱动包」：把选中的压缩包或含 INF 的驱动文件夹复制进 `dest_dir`，返回添加数。
pub fn copy_driver_sources(sources: &[PathBuf], dest_dir: &Path) -> Result<usize, String> {
    fs::create_dir_all(dest_dir).map_err(|e| format!("无法创建内置驱动目录：{e}"))?;
    let mut added = 0usize;
    for src in sources {
        if src.is_file() {
            let ext_ok = src.extension().is_some_and(|ext| {
                ["7z", "zip", "cab", "rar"].iter().any(|k| ext.to_string_lossy().eq_ignore_ascii_case(k))
            });
            if !ext_ok {
                continue;
            }
            let Some(name) = src.file_name() else { continue };
            fs::copy(src, dest_dir.join(name)).map_err(|e| format!("复制 {} 失败：{e}", src.display()))?;
            added += 1;
        } else if src.is_dir() && custom::has_inf_recursive(src, 0) {
            let Some(name) = src.file_name() else { continue };
            custom::copy_dir_recursive(src, &dest_dir.join(name))
                .map_err(|e| format!("复制目录 {} 失败：{e}", src.display()))?;
            added += 1;
        }
    }
    Ok(added)
}

/// 扫描内置/外置驱动目录并与快照比较（用于 1 秒自动识别新放入的压缩包/文件夹）。
pub fn driver_dirs_dirty(store_dir: &Path, builtin: &[FileItem], external: &[FileItem]) -> bool {
    let b = custom::scan_driver_packs(&store_dir.join("drivers").join("builtin"));
    let e = custom::scan_driver_packs(&store_dir.join("drivers").join("external"));
    &b != builtin || &e != external
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_key_value_blocks_and_groups_by_class_name() {
        let sample = "Driver Info:\nInf Path: C:\\Windows\\System32\\DriverStore\\FileRepository\\a\\a.inf\nOEM Name: oem0.inf\nClass Name: System\nClass Desc: 系统设备\nProvider: AMD\nSize: 24576\nInbox: false\n\nDriver Info:\nInf Path: C:\\Windows\\System32\\DriverStore\\FileRepository\\b\\b.inf\nOEM Name: oem10.inf\nClass Name: Camera\nClass Desc: 照相机\nProvider: Realtek\nSize: 45244416\nInbox: false\n\nDriver Info:\nInf Path: C:\\Windows\\System32\\DriverStore\\FileRepository\\c\\c.inf\nOEM Name: oem12.inf\nClass Name: System\nClass Desc: 系统设备\nProvider: AMD\nSize: 512000\nInbox: false\n";
        let list = parse_driver_list(sample);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].class_desc, "系统设备");
        assert_eq!(list[1].size_bytes, 45244416);
        let groups = group_classes(&list);
        assert_eq!(groups.len(), 2);
        let sys = groups.iter().find(|g| g.class_name == "System").unwrap();
        assert_eq!(sys.class_desc, "系统设备");
        assert_eq!(sys.count, 2);
        assert_eq!(sys.bytes, 24576 + 512000);
        assert_eq!(size_text(45244416), "43 MB");
    }

    #[test]
    fn unique_target_never_overwrites_existing_7z() {
        let dir = std::env::temp_dir().join(format!("pandape-unique-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let first = dir.join("显示适配器.7z");
        fs::write(&first, b"x").unwrap();
        let second = unique_7z_path(&dir, "显示适配器.7z");
        assert_eq!(second.file_name().unwrap().to_string_lossy(), "显示适配器-2.7z");
        fs::write(&second, b"y").unwrap();
        assert_eq!(unique_7z_path(&dir, "显示适配器.7z").file_name().unwrap().to_string_lossy(), "显示适配器-3.7z");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn driver_dirs_dirty_tracks_added_and_removed_packs() {
        let root = std::env::temp_dir().join(format!("pandape-dirty-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("drivers").join("builtin")).unwrap();
        fs::create_dir_all(root.join("drivers").join("external")).unwrap();
        assert!(!driver_dirs_dirty(&root, &[], &[]));
        fs::write(root.join("drivers").join("builtin").join("nic.7z"), b"abc").unwrap();
        assert!(driver_dirs_dirty(&root, &[], &[]));
        let _ = fs::remove_dir_all(&root);
    }
}
