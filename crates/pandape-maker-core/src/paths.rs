//! Where every file lives.
//!
//! The portable distribution keeps its payload in `Bin\` next to the
//! executable, which is the layout the old CMake `install(DIRECTORY bin/)` rule
//! produced and which the packaging step in CI reproduces.

use crate::wide::{from_wide_string, to_wide};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleFileNameW(module: *mut core::ffi::c_void, buffer: *mut u16, size: u32) -> u32;
}

/// Full path of the running executable.
pub fn executable_path() -> PathBuf {
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: `buffer` is a valid writable buffer of `buffer.len()` elements.
    let length = unsafe {
        GetModuleFileNameW(
            std::ptr::null_mut(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    };
    if length == 0 {
        return PathBuf::from("PanDaPE-Maker.exe");
    }
    PathBuf::from(from_wide_string(&buffer[..length as usize]))
}

/// Directory containing the executable.
pub fn executable_dir() -> PathBuf {
    executable_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `Bin` — the payload root inside the portable distribution.
pub fn bin_dir() -> PathBuf {
    executable_dir().join("Bin")
}

/// `Bin\Tools` — common helper executables and data files, plus the `x86` and
/// `x64` subfolders holding architecture-specific tools.
pub fn tools_dir() -> PathBuf {
    bin_dir().join("Tools")
}

/// `Bin\Tools\x86` on a 32-bit build, `Bin\Tools\x64` on a 64-bit build.
///
/// CI ships separate 32-bit (`i686-pc-windows-msvc`) and 64-bit
/// (`x86_64-pc-windows-msvc`) packages; each build always invokes the tools
/// built for its own architecture.
pub fn tools_arch_dir() -> PathBuf {
    tools_dir().join(tool_arch_name())
}

fn tool_arch_name() -> &'static str {
    if cfg!(target_arch = "x86") { "x86" } else { "x64" }
}

/// Resolves an arch-specific tool from a `Bin\Tools` root.
///
/// A single-architecture package flattens its four executables straight into
/// `Bin\Tools`, whereas a future combined x64+x86 package keeps `Tools\x64`
/// and `Tools\x86` subfolders. Preferring the architecture subfolder when the
/// file exists there and falling back to `Tools\<file>` supports both layouts
/// with the exact same binary.
fn resolve_tool_in(tools_root: &std::path::Path, arch: &str, filename: &str) -> PathBuf {
    let arch_specific = tools_root.join(arch).join(filename);
    if arch_specific.is_file() {
        arch_specific
    } else {
        tools_root.join(filename)
    }
}

fn resolve_tool(filename: &str) -> PathBuf {
    resolve_tool_in(&tools_dir(), tool_arch_name(), filename)
}

/// `Bin\boot` — the built-in boot components.
pub fn boot_dir() -> PathBuf {
    bin_dir().join("boot")
}

/// `Bin\data` — files copied onto the data partition.
pub fn payload_dir() -> PathBuf {
    bin_dir().join("data")
}

/// `Bin\local` — files used by local mode.
pub fn local_payload_dir() -> PathBuf {
    bin_dir().join("local")
}

/// `Bin\Pack` — the sample's flat pack directory holding the signed EFI boot
/// managers (`bootmgfw.efi` for PCA 2011, `bootmgfw_EX.efi` for CA 2023) and
/// their `.mui` language files. Nothing else lives here.
pub fn pack_dir() -> PathBuf {
    bin_dir().join("Pack")
}

/// `Bin\Components\PowerShell` — bundled PS7 payload root (contains `pwsh.exe`).
pub fn ps7_payload_dir() -> PathBuf {
    bin_dir().join("Components").join("PowerShell")
}

/// `Bin\ventoy` — the Ventoy package the user drops in to enable Ventoy mode.
pub fn ventoy_dir() -> PathBuf {
    bin_dir().join("ventoy")
}

/// `Bin\ventoy\Ventoy2Disk.exe`.
pub fn ventoy_executable() -> PathBuf {
    ventoy_dir().join("Ventoy2Disk.exe")
}

/// `oscdimg.exe` — `Bin\Tools\<arch>` if present, else flat `Bin\Tools`.
pub fn oscdimg_executable() -> PathBuf {
    resolve_tool("oscdimg.exe")
}

/// `qemu.exe` — `Bin\Tools\<arch>` if present, else flat `Bin\Tools`.
pub fn qemu_executable() -> PathBuf {
    resolve_tool("qemu.exe")
}

/// `diskpart.exe` — shipped with Windows, so it is resolved through `PATH`
/// rather than copied into the payload.
pub fn diskpart_executable() -> PathBuf {
    PathBuf::from("diskpart.exe")
}

/// `bcdedit.exe` — likewise a system tool.
pub fn bcdedit_executable() -> PathBuf {
    PathBuf::from("bcdedit.exe")
}

/// `shutdown.exe` — carries out the restart that hands the next boot over to
/// the local-mode entry. A system tool for the same reason as the two above.
pub fn shutdown_executable() -> PathBuf {
    PathBuf::from("shutdown.exe")
}

/// Where a system tool actually is, resolved the way Windows resolves it.
///
/// The three system tools above are named rather than pathed so that the
/// machine's own copy is used, and `CreateProcess` finds that copy through
/// `PATH`. That is fine for *running* one and useless for *asking whether it
/// is there*, which is what the interface has to do before offering an option
/// that cannot work — and a bare name handed to `Path::exists` does not look
/// on `PATH` at all, it looks in the current directory.
///
/// `%SystemRoot%\System32` is searched first: it is where these tools live,
/// and it is routinely missing from a `PATH` that something has rewritten.
/// The comparison is case-insensitive because that is what Windows does.
pub fn find_system_tool(name: impl AsRef<Path>) -> Option<PathBuf> {
    let named = name.as_ref();
    if named.components().count() > 1 {
        // Already a path; trust the caller rather than searching for it.
        return named.is_file().then(|| named.to_path_buf());
    }

    let mut directories: Vec<PathBuf> = Vec::new();
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        directories.push(PathBuf::from(system_root).join("System32"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        directories.extend(std::env::split_paths(&path));
    }

    directories
        .into_iter()
        .map(|directory| directory.join(named))
        .find(|candidate| candidate.is_file())
}

/// `fbinst.exe` — lays down and feeds the UD area.
pub fn fbinst_executable() -> PathBuf {
    resolve_tool("fbinst.exe")
}

/// `diskoa.exe` — the bundled partitioner and post-processor (list/format/
/// label/mbr/pbr/active/hide), resolved per architecture.
///
/// It writes partition entries straight into the sector, so it can lay out a
/// disk Windows is holding — which is exactly the situation a USB stick is in
/// while it is being made.
pub fn diskoa_executable() -> PathBuf {
    resolve_tool("diskoa.exe")
}

/// `cdoa.exe` — reads an ISO's directory without mounting it.
pub fn cdoa_executable() -> PathBuf {
    resolve_tool("cdoa.exe")
}

/// `Bin\Tools\ud.fba` — the UD image loaded into the hidden area.
pub fn ud_image() -> PathBuf {
    tools_dir().join("ud.fba")
}

/// `Bin\Tools\etfsboot.com` — the BIOS (El Torito) boot sector used by the ISO.
pub fn etfsboot_image() -> PathBuf {
    tools_dir().join("etfsboot.com")
}

/// `Bin\Tools\efisys-2011.bin` or `Bin\Tools\efisys-2023.bin` — the EFI boot
/// image matching the chosen signing chain.
pub fn efisys_image(cert_2023: bool) -> PathBuf {
    tools_dir().join(if cert_2023 {
        "efisys-2023.bin"
    } else {
        "efisys-2011.bin"
    })
}

/// `Bin\Pack\bootmgfw_EX.efi` (CA 2023) or `Bin\Pack\bootmgfw.efi` (PCA 2011)
/// — the signed boot manager for one signing chain.
///
/// Whichever one a volume gets is renamed to `EFI\BOOT\BOOTX64.EFI`, the path
/// UEFI firmware looks up. See [`crate::payload::efi_chain_entries`].
pub fn uefi_boot_manager(ca_2023: bool) -> PathBuf {
    pack_dir().join(if ca_2023 { "bootmgfw_EX.efi" } else { "bootmgfw.efi" })
}

/// The matching `.mui` language file for [`uefi_boot_manager`], written to
/// `EFI\BOOT\ZH-CN\BOOTX64.EFI.MUI` on the target volume.
pub fn uefi_boot_manager_mui(ca_2023: bool) -> PathBuf {
    pack_dir().join(if ca_2023 { "bootmgfw_EX.efi.mui" } else { "bootmgfw.efi.mui" })
}

/// `Bin\Data\PanDaPE` — where the user places the external configuration and
/// tool bundle (`PanDaPE.ini`, `Drivers`, `ExtTools`, `HotPEModule`).
///
/// The directory is created locally by the user (git-ignored); the payload copy
/// installs it to `\PanDaPE` on the USB data volume.
pub fn external_config_dir() -> PathBuf {
    payload_dir().join("PanDaPE")
}

/// `Bin\Data\PanDaPE\PanDaPE.ini` — the entry point of the external bundle,
/// and the file "自定义外部配置" reveals on disk.
pub fn external_config_file() -> PathBuf {
    external_config_dir().join("PanDaPE.ini")
}

/// `Bin\local\PanDaPE` — the GRUB4DOS boot image (the PanDaPE build that
/// replaces the old `FENPE` loader).
pub fn local_nt5_loader() -> PathBuf {
    local_payload_dir().join("PanDaPE")
}

/// `Bin\boot\BOOT` — the directory that becomes `\BOOT` on a prepared volume,
/// and the reason `Bin\boot` is copied as a whole rather than file by file.
pub fn boot_bcd_dir() -> PathBuf {
    boot_dir().join("BOOT")
}

/// `Bin\boot\BOOT\boot.wim` — the WinPE image every layout ultimately boots.
///
/// The recovered distribution keeps the kernel under `BOOT` alongside the
/// store and the boot fonts; because `Bin\boot` is copied to the root of the
/// target volume, this is also where it ends up on a prepared drive. See
/// [`crate::payload::KERNEL`].
pub fn boot_wim() -> PathBuf {
    boot_bcd_dir().join("boot.wim")
}

/// `data\wim` — 自定义生成与存放自定义内核的文件夹。
pub fn custom_wim_dir() -> PathBuf {
    store_dir().join("wim")
}

/// `data\reg` — 自定义离线导入的注册表文件目录。
pub fn custom_reg_dir() -> PathBuf {
    store_dir().join("reg")
}

/// `data\drivers\builtin`（打进内核）或 `data\drivers\external`（拷到外置目录）驱动包目录。
pub fn custom_drivers_dir(builtin: bool) -> PathBuf {
    let sub = if builtin { "builtin" } else { "external" };
    store_dir().join("drivers").join(sub)
}

/// Cleans a user-entered custom kernel name into a bare `<name>.wim` file name.
///
/// Strips any directory part, removes characters Windows forbids in file names,
/// and always ends with a single `.wim`. Empty input falls back to `boot_custom.wim`.
pub fn sanitize_wim_name(input: &str) -> String {
    let trimmed = input.trim();
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    let mut stem = base.to_string();
    if stem.to_ascii_lowercase().ends_with(".wim") {
        stem.truncate(stem.len() - 4);
    }
    let cleaned: String = stem
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control())
        .map(|c| if c == ' ' { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim_matches(['.', '_']).trim();
    if cleaned.is_empty() {
        return "boot_custom.wim".to_string();
    }
    format!("{cleaned}.wim")
}

/// Full path inside `data\wim` for a custom kernel name.
pub fn custom_wim_path(name: &str) -> PathBuf {
    custom_wim_dir().join(sanitize_wim_name(name))
}

/// `data\wim\boot.wim` — the kernel the user fetched for 自定义.
///
/// It sits in the writable data folder rather than in `Bin`, because `Bin` is
/// what the installer lays down and a download must not be able to overwrite
/// (or be mistaken for) a file that shipped with the program.
pub fn downloaded_kernel() -> PathBuf {
    store_dir().join("wim").join("boot.wim")
}

/// `Bin\boot\BOOT\boot.sdi` — the ramdisk descriptor that pairs with the image.
pub fn boot_sdi() -> PathBuf {
    boot_bcd_dir().join("boot.sdi")
}

/// Where a self-contained working copy is written.
///
/// Portable first: `data\` beside the executable when that directory can be
/// written, otherwise `%APPDATA%\PanDaPE`. This keeps the tool usable from a
/// read-only share or a locked-down Program Files install.
pub fn store_dir() -> PathBuf {
    let portable = executable_dir().join("data");
    if ensure_dir(&portable).is_ok() && is_writable(&portable) {
        return portable;
    }

    match std::env::var("APPDATA") {
        Ok(appdata) if !appdata.trim().is_empty() => PathBuf::from(appdata).join("PanDaPE"),
        _ => std::env::temp_dir().join("PanDaPE"),
    }
}

/// True when the portable layout is in use, so the front end can say so.
pub fn is_portable() -> bool {
    store_dir().starts_with(executable_dir())
}

/// Creates `path` and every missing parent.
pub fn ensure_dir(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(path)
}

/// Writes and removes a probe file to find out whether a directory is writable.
pub fn is_writable(path: &Path) -> bool {
    if ensure_dir(path).is_err() {
        return false;
    }
    // The probe name carries a per-call serial. A fixed name let two threads
    // delete each other's probe mid-write, so `is_writable` reported a false
    // negative and `store_dir()` silently moved to `%APPDATA%\PanDaPE` — a
    // change of destination nobody asked for and nobody was told about. A
    // probe is written whenever a job resolves its working directory, and jobs
    // run off the UI thread, so the collision was reachable outside tests.
    static PROBES: AtomicU64 = AtomicU64::new(0);
    let probe = path.join(format!(
        ".pandape-write-test-{}-{}",
        std::process::id(),
        PROBES.fetch_add(1, Ordering::Relaxed)
    ));
    match fs::write(&probe, b"probe") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Expands `%NAME%` references in a path using the process environment.
pub fn expand_environment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let chars: Vec<char> = value.chars().collect();
    let mut index = 0usize;

    while index < chars.len() {
        if chars[index] == '%' {
            if let Some(end) = chars[index + 1..].iter().position(|c| *c == '%') {
                let name: String = chars[index + 1..index + 1 + end].iter().collect();
                let replacement = std::env::var(&name).ok();
                if let Some(replacement) = replacement {
                    out.push_str(&replacement);
                    index += end + 2;
                    continue;
                }
            }
        }
        out.push(chars[index]);
        index += 1;
    }

    out
}

/// Wraps a path in quotes if it contains whitespace, for use in a `diskpart`
/// script or a shell description.
pub fn quote_if_needed(path: &Path) -> String {
    let text = path.display().to_string();
    if text.contains(' ') {
        format!("\"{text}\"")
    } else {
        text
    }
}

/// Wide form of a path, for the Win32 calls that need one.
pub fn wide(path: &Path) -> Vec<u16> {
    to_wide(path.as_os_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_payload_hangs_off_bin() {
        let bin = bin_dir();
        assert!(bin.ends_with("Bin"), "got {}", bin.display());
        assert!(tools_dir().ends_with(r"Bin\Tools"));
        let expected_arch = if cfg!(target_arch = "x86") { r"Bin\Tools\x86" } else { r"Bin\Tools\x64" };
        assert!(tools_arch_dir().ends_with(expected_arch));
        assert!(boot_dir().ends_with(r"Bin\boot"));
        assert!(ventoy_dir().ends_with(r"Bin\ventoy"));
        assert!(
            ventoy_executable().ends_with(r"Bin\ventoy\Ventoy2Disk.exe"),
            "got {}",
            ventoy_executable().display()
        );
        assert!(oscdimg_executable().ends_with(r"oscdimg.exe"));
        assert!(qemu_executable().ends_with(r"qemu.exe"));
        assert!(tools_arch_dir().ends_with("x64") || tools_arch_dir().ends_with("x86"));
    }

    #[test]
    fn a_system_tool_is_found_or_admitted_to_be_missing() {
        // `cmd.exe` is on every Windows machine, and finding it proves the
        // search reaches `System32` rather than only `PATH`.
        let found = find_system_tool("cmd.exe").expect("cmd.exe is part of Windows");
        assert!(found.is_file(), "got {}", found.display());

        // A name that is not there says so. This is the whole reason the
        // function exists: `Path::new("bcdedit.exe").exists()` answers for the
        // current directory, so it would report a machine without `bcdedit`
        // as having one whenever a file of that name happened to be beside
        // the executable.
        assert!(find_system_tool("no-such-tool-4c1f.exe").is_none());

        // A path is taken as given, found or not.
        assert_eq!(find_system_tool(found.display().to_string()), Some(found));
        assert!(find_system_tool(r"C:\no-such-directory\tool.exe").is_none());
    }

    #[test]
    fn the_certificate_choice_selects_the_right_payload_files() {
        // The sample `Bin\Pack` ships flat `bootmgfw.efi` (2011) and
        // `bootmgfw_EX.efi` (2023), each with its `.mui` beside it.
        assert!(efisys_image(false).ends_with("efisys-2011.bin"));
        assert!(efisys_image(true).ends_with("efisys-2023.bin"));
        assert!(uefi_boot_manager(false).ends_with(r"Bin\Pack\bootmgfw.efi"));
        assert!(uefi_boot_manager(true).ends_with(r"Bin\Pack\bootmgfw_EX.efi"));
        assert!(uefi_boot_manager_mui(false).ends_with(r"Bin\Pack\bootmgfw.efi.mui"));
        assert!(uefi_boot_manager_mui(true).ends_with(r"Bin\Pack\bootmgfw_EX.efi.mui"));
        assert!(ud_image().ends_with(r"Bin\Tools\ud.fba"));
        assert!(fbinst_executable().ends_with("fbinst.exe"));
        assert!(diskoa_executable().ends_with("diskoa.exe"));
        assert!(cdoa_executable().ends_with("cdoa.exe"));
        assert!(external_config_dir().ends_with(r"Bin\data\PanDaPE"));
        assert!(external_config_file().ends_with(r"Bin\data\PanDaPE\PanDaPE.ini"));

        // Flat single-arch packages and hierarchical combined packages both resolve.
        let base = std::env::temp_dir().join(format!("panda-tools-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("x64")).unwrap();
        assert_eq!(resolve_tool_in(&base, "x64", "diskoa.exe"), base.join("diskoa.exe"));
        std::fs::write(base.join("x64").join("diskoa.exe"), b"stub").unwrap();
        assert_eq!(resolve_tool_in(&base, "x64", "diskoa.exe"), base.join("x64").join("diskoa.exe"));
        // The x86 binary in a merged package picks x86, never x64.
        assert_eq!(resolve_tool_in(&base, "x86", "diskoa.exe"), base.join("diskoa.exe"));
        std::fs::write(base.join("diskoa.exe"), b"flat").unwrap();
        assert_eq!(resolve_tool_in(&base, "x86", "diskoa.exe"), base.join("diskoa.exe"));
        let _ = std::fs::remove_dir_all(&base);
        assert!(local_nt5_loader().ends_with(r"Bin\local\PanDaPE"));
    }

    #[test]
    fn the_kernel_sits_under_boot_ready_to_be_copied_as_it_is() {
        // The recovered distribution keeps the kernel inside `bin/boot/BOOT`,
        // and `Bin\boot` is copied to the volume root untouched — so the
        // on-disk source and the on-volume destination differ by exactly the
        // `Bin\boot` prefix.
        assert!(boot_wim().ends_with(r"Bin\boot\BOOT\boot.wim"));
        assert!(boot_sdi().ends_with(r"Bin\boot\BOOT\boot.sdi"));
        assert!(boot_bcd_dir().ends_with(r"Bin\boot\BOOT"));
        assert_eq!(
            boot_wim().strip_prefix(boot_dir()).unwrap(),
            std::path::Path::new(crate::payload::KERNEL),
        );
        assert_eq!(
            boot_sdi().strip_prefix(boot_dir()).unwrap(),
            std::path::Path::new(crate::payload::DESCRIPTOR),
        );
    }

    #[test]
    fn system_tools_are_left_on_the_path() {
        // `diskpart` and `bcdedit` ship with Windows; copying them into the
        // payload would only risk a mismatched build. So does `shutdown`.
        assert_eq!(diskpart_executable(), PathBuf::from("diskpart.exe"));
        assert_eq!(bcdedit_executable(), PathBuf::from("bcdedit.exe"));
        assert_eq!(shutdown_executable(), PathBuf::from("shutdown.exe"));
    }

    #[test]
    fn the_executable_path_is_absolute_and_exists() {
        let path = executable_path();
        assert!(path.is_absolute(), "got {}", path.display());
        assert!(path.exists(), "got {}", path.display());
    }

    #[test]
    fn environment_placeholders_are_expanded() {
        let expanded = expand_environment(r"%SystemDrive%\PanDaTech\PE");
        assert!(!expanded.contains('%'), "got {expanded}");
        assert!(expanded.ends_with(r"\PanDaTech\PE"));
        assert!(expanded.starts_with(|c: char| c.is_ascii_alphabetic()));

        // An unknown placeholder is left alone rather than silently emptied.
        assert_eq!(
            expand_environment("%PANDAPE_NOT_A_REAL_VAR%"),
            "%PANDAPE_NOT_A_REAL_VAR%"
        );
        // A lone percent sign cannot start a placeholder.
        assert_eq!(expand_environment("100% ready"), "100% ready");
    }

    #[test]
    fn quoting_only_happens_when_needed() {
        assert_eq!(quote_if_needed(Path::new(r"C:\a\b.iso")), r"C:\a\b.iso");
        assert_eq!(
            quote_if_needed(Path::new(r"C:\Program Files\a.iso")),
            r#""C:\Program Files\a.iso""#
        );
    }

    #[test]
    fn writability_probe_leaves_no_debris() {
        let mut dir = std::env::temp_dir();
        dir.push(format!("pandape-write-{}", std::process::id()));
        assert!(is_writable(&dir));
        // Whatever it is called — the name now carries a per-call serial so
        // that concurrent probes cannot erase each other — none may survive.
        let leftover = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".pandape-write-test")
            })
            .count();
        assert_eq!(leftover, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_wim_names_are_sanitised_to_bare_wim_files() {
        assert_eq!(sanitize_wim_name("boot_custom"), "boot_custom.wim");
        assert_eq!(sanitize_wim_name("boot_custom.wim"), "boot_custom.wim");
        assert_eq!(sanitize_wim_name("My PE.wim"), "My_PE.wim");
        assert_eq!(sanitize_wim_name(r"D:\temp\abc:def?.wim"), "abcdef.wim");
        assert_eq!(sanitize_wim_name("   "), "boot_custom.wim");
        assert_eq!(sanitize_wim_name("..."), "boot_custom.wim");
    }

    #[test]
    fn custom_data_folders_live_under_data() {
        let root = store_dir();
        assert_eq!(custom_wim_dir(), root.join("wim"));
        assert_eq!(custom_reg_dir(), root.join("reg"));
        assert_eq!(custom_drivers_dir(true), root.join("drivers").join("builtin"));
        assert_eq!(custom_drivers_dir(false), root.join("drivers").join("external"));
    }
}
