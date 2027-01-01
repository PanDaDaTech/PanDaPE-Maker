//! 本机驱动读取、常用硬件驱动分组备份为 7z，以及外部驱动包导入内置目录。
//!
//! 参考 Dism++ 驱动管理，但只整理装机常用类别（其余类别一律不列）：
//! - `list_system_drivers` 调 `DriverIndexer list` 读取当前系统驱动（只读）；
//! - `backup_groups` / `driver_bucket` 只保留有线网卡、无线网卡、磁盘控制器、蓝牙、音频、触摸板
//!   （网卡按 INF 区分有线/无线并剔除 VMware/VirtualBox 等虚拟网卡）；
//! - `export_to_7z` 直接把选中分组的 DriverStore 驱动包目录复制到暂存区，
//!   再用 `7za.exe` 压成 `<分组>.7z` 放进内置驱动目录（不覆盖已有同名文件）；
//! - `copy_driver_sources` 把用户自己提供的压缩包或驱动文件夹拷进 `data\drivers\builtin`。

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
    /// 发布后的 INF 名（第三方为 `oemX.inf`）。
    pub oem_name: String,
    /// 英文类别名（如 `Net`、`MEDIA`、`SCSIAdapter`）。
    pub class_name: String,
    /// 类别 GUID（小写花括号形式，如 `{4d36e972-...}`）。
    pub class_guid: String,
    /// 本地化类别描述（如 `网络适配器`、`系统设备`）。
    pub class_desc: String,
    pub provider: String,
    pub size_bytes: u64,
    pub inbox: bool,
}

/// 固定展示顺序的常用驱动分组定义：`(key, 显示名/压缩包名)`。
pub const BACKUP_BUCKETS: [(&str, &str); 6] = [
    ("nic_wired", "有线网卡"),
    ("nic_wireless", "无线网卡"),
    ("storage", "磁盘控制器"),
    ("bluetooth", "蓝牙"),
    ("audio", "音频"),
    ("touchpad", "触摸板"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverBackupGroup {
    pub key: String,
    pub label: String,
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
        let mut class_guid = String::new();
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
                "Class GUID" => class_guid = value.to_ascii_lowercase(),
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
                class_guid,
                class_desc: display_class,
                provider,
                size_bytes,
                inbox,
            });
        }
    }
    out
}

const GUID_NET: &str = "{4d36e972-e325-11ce-bfc1-08002be10318}";
const GUID_SCSI: &str = "{4d36e97b-e325-11ce-bfc1-08002be10318}";
const GUID_HDC: &str = "{4d36e96a-e325-11ce-bfc1-08002be10318}";
const GUID_BLUETOOTH: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
const GUID_MEDIA: &str = "{4d36e96c-e325-11ce-bfc1-08002be10318}";
const GUID_APO: &str = "{5989fce8-9cd0-467d-8a6a-5419e31529d4}";
const GUID_MOUSE: &str = "{4d36e96f-e325-11ce-bfc1-08002be10318}";
const GUID_HIDCLASS: &str = "{745a17a0-74d3-11d0-b6fe-00a0c90f57da}";

/// 非物理/虚拟网卡特征（避免把 VMware VMnet、VirtualBox Host-Only、TAP、回环网卡打进 PE）。
const VIRTUAL_NIC_MARKERS: [&str; 8] = [
    "vmware",
    "vmnetadapter",
    "virtualbox",
    "vboxnet",
    "tap-windows",
    "tap adapter",
    "root\\net\\",
    "netvsc",
];

const WIRELESS_NIC_MARKERS: [&str; 7] = [
    "wireless",
    "wi-fi",
    "wifi",
    "wlan",
    "802.11",
    "无线网卡",
    "无线局域网",
];

const TOUCHPAD_MARKERS: [&str; 5] = ["touchpad", "touch pad", "touch-pad", "触摸板", "elantp"];

fn class_is(cn: &str, cg: &str, name: &str, guid: &str) -> bool {
    cn == name || (!cg.is_empty() && cg == guid)
}

/// 纯文本分类（便于单测）：返回 `BACKUP_BUCKETS` 中的 key，不属于常用类别则 `None`。
pub fn classify_driver_parts(
    class_name: &str,
    class_guid: &str,
    inf_path: &str,
    inf_text: &str,
) -> Option<&'static str> {
    let cn = class_name.to_ascii_lowercase();
    let cg = class_guid.to_ascii_lowercase();
    let t = inf_text.to_ascii_lowercase();

    if class_is(&cn, &cg, "net", GUID_NET) {
        let inf_name = Path::new(inf_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if VIRTUAL_NIC_MARKERS.iter().any(|m| t.contains(m)) || inf_name.contains("wwan") || inf_name.contains("mbb") {
            return None;
        }
        return Some(if WIRELESS_NIC_MARKERS.iter().any(|m| t.contains(m)) {
            "nic_wireless"
        } else {
            "nic_wired"
        });
    }
    if class_is(&cn, &cg, "scsiadapter", GUID_SCSI) || class_is(&cn, &cg, "hdc", GUID_HDC) {
        return Some("storage");
    }
    if class_is(&cn, &cg, "bluetooth", GUID_BLUETOOTH) {
        return Some("bluetooth");
    }
    if class_is(&cn, &cg, "media", GUID_MEDIA) || class_is(&cn, &cg, "audioprocessingobject", GUID_APO) {
        return Some("audio");
    }
    if class_is(&cn, &cg, "mouse", GUID_MOUSE) || class_is(&cn, &cg, "hidclass", GUID_HIDCLASS) {
        if TOUCHPAD_MARKERS.iter().any(|m| t.contains(m)) {
            return Some("touchpad");
        }
    }
    None
}

/// 读取 INF 文本（兼容 UTF-16LE 带/不带 BOM、UTF-8）；失败返回空串。
fn read_inf_text(inf_path: &str) -> String {
    let Ok(bytes) = fs::read(inf_path) else { return String::new() };
    let decode_u16 = |be: bool, skip: usize| -> String {
        let u16s: Vec<u16> = bytes[skip..]
            .chunks_exact(2)
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16_lossy(&u16s)
    };
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        return decode_u16(false, 2);
    }
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        return decode_u16(true, 2);
    }
    if bytes.len() > 64 && bytes.iter().take(200).filter(|&&b| b == 0).count() > 50 {
        return decode_u16(false, 0);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// 单个驱动的归属分组（仅网卡/指针类按需读取 INF 文本判断，其他类不读盘）。
pub fn driver_bucket(d: &HostDriver) -> Option<&'static str> {
    let cn = d.class_name.to_ascii_lowercase();
    let needs_inf = matches!(cn.as_str(), "net" | "mouse" | "hidclass");
    let inf_text = if needs_inf { read_inf_text(&d.inf_path) } else { String::new() };
    classify_driver_parts(&d.class_name, &d.class_guid, &d.inf_path, &inf_text)
}

/// 汇总常用驱动分组：按 `BACKUP_BUCKETS` 固定顺序返回非空分组，其余类别不返回。
pub fn backup_groups(drivers: &[HostDriver]) -> Vec<DriverBackupGroup> {
    let mut out = Vec::new();
    for (key, label) in BACKUP_BUCKETS {
        let mut count = 0usize;
        let mut bytes = 0u64;
        for d in drivers.iter().filter(|d| driver_bucket(d) == Some(key)) {
            count += 1;
            bytes += d.size_bytes;
        }
        if count > 0 {
            out.push(DriverBackupGroup {
                key: key.to_string(),
                label: label.to_string(),
                count,
                bytes,
            });
        }
    }
    out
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

/// 把选中分组的驱动包目录（直接取自 DriverStore 包目录，与 `DriverIndexer export` 内容一致）
/// 按分组各压成一个 `<分组>.7z` 写入 `dest_dir`（不覆盖已有同名文件）。返回生成的包数。
pub fn export_to_7z(
    drivers: &[HostDriver],
    group_keys: &[String],
    dest_dir: &Path,
    report: Reporter<'_>,
) -> Result<usize, String> {
    if group_keys.is_empty() {
        return Err("没有勾选要导出的驱动分组".to_string());
    }
    let sevenza = custom::find_helper("7za.exe")
        .ok_or_else(|| "找不到 7za.exe（应在 Bin\\Tools）".to_string())?;
    fs::create_dir_all(dest_dir).map_err(|e| format!("无法创建内置驱动目录：{e}"))?;

    // 按固定分组顺序整理本轮实际要打包的 (label, drivers)
    let mut jobs: Vec<(&str, Vec<&HostDriver>)> = Vec::new();
    for (key, label) in BACKUP_BUCKETS {
        if !group_keys.iter().any(|k| k == key) {
            continue;
        }
        let members: Vec<&HostDriver> = drivers.iter().filter(|d| driver_bucket(d) == Some(key)).collect();
        if !members.is_empty() {
            jobs.push((label, members));
        }
    }
    if jobs.is_empty() {
        return Err("选中的分组在本机未找到对应驱动".to_string());
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("pandape-drv-backup-{}-{stamp}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("无法创建备份临时目录：{e}"))?;
    let _guard = TempDirGuard(tmp.clone());

    let total = jobs.len() as f32;
    let mut written = 0usize;
    for (i, (label, members)) in jobs.iter().enumerate() {
        let span_start = 0.03 + 0.95 * (i as f32 / total);
        let zip_start = 0.03 + 0.95 * ((i as f32 + 0.35) / total);
        let span_end = 0.03 + 0.95 * ((i + 1) as f32 / total);

        let stage = tmp.join(format!("stage-{i}"));
        fs::create_dir_all(&stage).map_err(|e| format!("创建暂存目录失败：{e}"))?;
        report(Progress::new(format!("整理 {label} 驱动文件"), span_start));
        for d in members.iter() {
            let src = Path::new(&d.inf_path).parent().unwrap_or(Path::new(&d.inf_path)).to_path_buf();
            if !src.is_dir() {
                return Err(format!("驱动目录不存在：{}", src.display()));
            }
            let folder = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.oem_name.clone());
            let mut dst = stage.join(&folder);
            let mut suffix = 2u32;
            while dst.exists() {
                dst = stage.join(format!("{folder}-{suffix}"));
                suffix += 1;
            }
            custom::copy_dir_recursive(&src, &dst)
                .map_err(|e| format!("复制驱动 {} 失败：{e}", folder))?;
        }

        let target = unique_7z_path(dest_dir, &format!("{label}.7z"));
        let caption = format!("打包 {}（{}/{}）", label, i + 1, jobs.len());
        let spec7z = CommandSpec::new(&sevenza)
            .arg("a")
            .arg("-t7z")
            .arg("-mx5")
            .arg(&target)
            .arg(stage.join("*"));
        if let Err(err) = custom::run_checked_span(&spec7z, "PD-6005", "压缩驱动包", &caption, zip_start, span_end, 60.0, report) {
            let _ = fs::remove_file(&target);
            return Err(fail_detail(err));
        }
        written += 1;
    }
    report(Progress::new("驱动备份完成", 1.0));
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
    fn parses_real_key_value_blocks_including_class_guid() {
        let sample = "Driver Info:\nInf Path: C:\\Windows\\System32\\DriverStore\\FileRepository\\a\\a.inf\nOEM Name: oem0.inf\nClass Name: Net\nClass Desc: 网络适配器\nClass GUID: {4D36E972-E325-11CE-BFC1-08002BE10318}\nProvider: Realtek\nSize: 24576\nInbox: false\n";
        let list = parse_driver_list(sample);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].class_guid, "{4d36e972-e325-11ce-bfc1-08002be10318}");
        assert_eq!(size_text(45244416), "43 MB");
    }

    #[test]
    fn classifies_only_curated_buckets_and_splits_nic_wired_wireless() {
        // 有线网卡
        assert_eq!(classify_driver_parts("Net", GUID_NET, "C:\\e.inf", "Realtek PCIe GbE Family Controller"), Some("nic_wired"));
        // 无线网卡
        assert_eq!(classify_driver_parts("Net", "", "C:\\w.inf", "Realtek 8852BE Wireless LAN 802.11ax"), Some("nic_wireless"));
        // VMware / VirtualBox / TAP 等虚拟网卡剔除
        assert_eq!(classify_driver_parts("Net", GUID_NET, "C:\\netadapter.inf", "VMware Virtual Ethernet Adapter *VMnetAdapter0"), None);
        assert_eq!(classify_driver_parts("Net", "", "C:\\vbox.inf", "VirtualBox Host-Only Ethernet Adapter"), None);
        // 存储 / 蓝牙 / 音频
        assert_eq!(classify_driver_parts("SCSIAdapter", "", "C:\\s.inf", ""), Some("storage"));
        assert_eq!(classify_driver_parts("HDC", "", "C:\\h.inf", ""), Some("storage"));
        assert_eq!(classify_driver_parts("Bluetooth", "", "C:\\b.inf", ""), Some("bluetooth"));
        assert_eq!(classify_driver_parts("MEDIA", "", "C:\\a.inf", ""), Some("audio"));
        assert_eq!(classify_driver_parts("AudioProcessingObject", "", "C:\\apo.inf", ""), Some("audio"));
        // 触摸板 vs 普通鼠标
        assert_eq!(classify_driver_parts("HIDClass", "", "C:\\t.inf", "HID-compliant touch pad"), Some("touchpad"));
        assert_eq!(classify_driver_parts("Mouse", "", "C:\\m.inf", "USB Optical Mouse"), None);
        // 显卡、打印机等其它类别一律不备份
        assert_eq!(classify_driver_parts("Display", "", "C:\\d.inf", "GPU"), None);
        assert_eq!(classify_driver_parts("System", "", "C:\\sys.inf", ""), None);
        assert_eq!(classify_driver_parts("Camera", "", "C:\\cam.inf", ""), None);
    }

    #[test]
    fn backup_groups_reads_utf16_inf_and_orders_by_fixed_buckets() {
        let dir = std::env::temp_dir().join(format!("pandape-bucket-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let write_u16 = |name: &str, text: &str| {
            let p = dir.join(name);
            let mut bytes = vec![0xFF, 0xFE];
            for u in text.encode_utf16() {
                bytes.extend_from_slice(&u.to_le_bytes());
            }
            fs::write(&p, bytes).unwrap();
            p.to_string_lossy().into_owned()
        };
        let wifi = write_u16("wifi.inf", "; Realtek RTL8852 Wireless LAN");
        let bt = write_u16("bt.inf", "Bluetooth adapter");
        let mk = |inf: &str, cls: &str| HostDriver {
            inf_path: inf.to_string(),
            oem_name: "oem1.inf".into(),
            class_name: cls.into(),
            class_guid: String::new(),
            class_desc: cls.into(),
            provider: String::new(),
            size_bytes: 1024,
            inbox: false,
        };
        let drivers = vec![mk(&bt, "Bluetooth"), mk(&wifi, "Net"), mk("C:\\nonexistent\\d.inf", "Display")];
        let groups = backup_groups(&drivers);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].key, "nic_wireless");
        assert_eq!(groups[0].label, "无线网卡");
        assert_eq!(groups[1].key, "bluetooth");
        let _ = fs::remove_dir_all(&dir);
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
