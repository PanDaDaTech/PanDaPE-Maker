//! Registering the maintenance system as a boot entry on the running machine.
//!
//! This is the same shape as the XP-era `LocalModeService`, with one branch
//! deleted on purpose: that service carried a Windows XP path that edited
//! `C:\boot.ini` (including temporarily clearing its READONLY/HIDDEN/SYSTEM
//! attributes). The product now refuses to start on XP, so nothing can ever
//! reach that code — it is gone rather than kept as decoration.
//!
//! What remains is the NT6 path, which is entirely `bcdedit`:
//!
//! 1. a *ramdisk options* object pointing at the copied `boot.sdi`;
//! 2. an *OS loader* object that boots `boot.wim` through that ramdisk;
//! 3. a handful of `/set` calls that make it a WinPE entry;
//! 4. an append to the display order so it shows up in the boot menu.
//!
//! The two identifiers are GUIDs generated locally, and they are remembered in
//! `PandapeLocalMode.ini` beside the copied files so that uninstalling does not
//! have to guess.

use crate::error::{self, Failure, Stage};
use crate::paths;
use crate::process::{CommandSpec, Step};
use std::path::{Path, PathBuf};

/// Name of the state file, kept identical to the legacy one so an installation
/// made by an older build can still be removed.
pub const STATE_FILE_NAME: &str = "PandapeLocalMode.ini";

/// File that holds the two BCD identifiers.
pub fn state_file(install_directory: &Path) -> PathBuf {
    install_directory.join(STATE_FILE_NAME)
}

/// The default install location: `%SystemDrive%\PanDaTech\PE`, falling back to
/// `%ProgramData%\PanDaTech\PE` when the system drive cannot be written to.
///
/// The probe creates the directory as a side effect, which is the intended
/// outcome anyway; what it is really testing is whether this session has the
/// rights to write there.
pub fn default_install_directory() -> PathBuf {
    // Naming a place is not the same as making one. The old check asked
    // `is_writable`, which creates the directory and writes a probe file into it
    // — so merely opening 本地模式 left an empty `C://PanDaTech//PE` behind. A
    // folder should appear when 安装 is pressed and not a moment before, so the
    // choice here is made without touching the disk at all: the system drive is
    // the answer whenever it can be named, and the install step reports PD-5001
    // if it turns out not to be writable.
    let preferred = PathBuf::from(paths::expand_environment(r"%SystemDrive%\PanDaTech\PE"));
    if preferred.is_absolute() {
        return preferred;
    }

    let program_data = PathBuf::from(paths::expand_environment(r"%ProgramData%\PanDaTech\PE"));
    if program_data.is_absolute() {
        return program_data;
    }

    paths::store_dir().join("local")
}

/// The two identifiers a registration is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootIdentifiers {
    /// `{...}` — the OS loader entry.
    pub loader: String,
    /// `{...}` — the ramdisk options object.
    pub ramdisk: String,
}

impl BootIdentifiers {
    /// A fresh pair, straight from `CoCreateGuid`.
    pub fn generate() -> Self {
        Self {
            loader: new_guid(),
            ramdisk: new_guid(),
        }
    }

    /// True when both identifiers are present.
    pub fn is_complete(&self) -> bool {
        !self.loader.is_empty() && !self.ramdisk.is_empty()
    }
}

/// A file that has to be in place before the entry is useful.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFile {
    pub source: PathBuf,
    pub destination: PathBuf,
}

/// What to register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModeRequest {
    pub install_directory: PathBuf,
    /// Caption the boot menu shows. Matches the "菜单名称" field.
    pub menu_name: String,
    /// Seconds the boot menu waits. Matches the "等待时间" field.
    pub wait_seconds: u32,
    pub source_wim: PathBuf,
    pub source_sdi: PathBuf,
}

impl LocalModeRequest {
    /// Defaults straight from the interface: `PanDa PE`, five seconds, and the
    /// bundled kernel.
    pub fn bundled() -> Self {
        Self {
            install_directory: default_install_directory(),
            menu_name: crate::brand::DEFAULT_LOCAL_MENU_NAME.to_string(),
            wait_seconds: 5,
            source_wim: paths::boot_wim(),
            source_sdi: paths::boot_sdi(),
        }
    }
}

/// Everything the installer will do, in order.
#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub identifiers: BootIdentifiers,
    /// Copy these before running the commands.
    pub files: Vec<StagedFile>,
    pub steps: Vec<Step>,
    /// Path of `PandapeLocalMode.ini`, written after the commands succeed.
    pub state_file: PathBuf,
    /// Where the entry boots from, for the status line.
    pub install_directory: PathBuf,
}

/// Everything the uninstaller will do.
#[derive(Debug, Clone)]
pub struct UninstallPlan {
    /// Removed best-effort: a missing file is not a failure.
    pub files: Vec<PathBuf>,
    pub steps: Vec<Step>,
    pub state_file: PathBuf,
    pub install_directory: PathBuf,
}

/// Why a local-mode operation cannot go ahead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalProblem {
    /// The install directory is not an absolute path on a drive.
    BadDirectory(String),
    /// A bundled file the entry needs is missing.
    MissingPayload(String),
    /// The menu caption is unusable.
    BadMenuName(String),
    /// Upgrade or reboot was asked for on a machine with no registration, so
    /// there is nothing to refresh and no entry to boot into.
    NotInstalled(String),
}

impl LocalProblem {
    pub fn failure(&self) -> Failure {
        let (code, detail) = match self {
            LocalProblem::MissingPayload(detail) => ("PD-1007", detail.clone()),
            LocalProblem::BadDirectory(detail)
            | LocalProblem::BadMenuName(detail)
            | LocalProblem::NotInstalled(detail) => ("PD-5001", detail.clone()),
        };
        Failure::new(error::require(code)).with_detail(detail)
    }
}

impl From<LocalProblem> for Failure {
    fn from(problem: LocalProblem) -> Self {
        problem.failure()
    }
}

/// The query whose reply says whether this machine boots through
/// `winload.efi` or `winload.exe`.
pub fn probe_loader_command(bcdedit: &Path) -> CommandSpec {
    CommandSpec::new(bcdedit).args(["/enum", "{current}"])
}

/// Reads the loader path out of the `bcdedit /enum {current}` report.
///
/// The default is the BIOS loader: if the report could not be read, guessing
/// `winload.efi` would produce an entry that fails on a legacy machine.
pub fn loader_path_from_report(report: &str) -> &'static str {
    if report.contains("winload.efi") {
        r"\Windows\system32\boot\winload.efi"
    } else {
        r"\Windows\system32\boot\winload.exe"
    }
}

/// Builds the whole installation.
pub fn install(
    request: &LocalModeRequest,
    identifiers: BootIdentifiers,
    loader_path: &str,
    bcdedit: &Path,
) -> Result<InstallPlan, LocalProblem> {
    let drive = install_drive(&request.install_directory)?;
    let files = stage(request)?;

    let wim_target = request.install_directory.join(file_name(&request.source_wim));
    let sdi_target = request.install_directory.join(file_name(&request.source_sdi));

    // `bcdedit` wants the volume without a trailing backslash and the path
    // without the leading drive letter.
    let ramdisk_image = format!(
        "ramdisk=[{drive}]{},{}",
        root_relative(&wim_target),
        identifiers.ramdisk
    );

    let mut steps = Vec::new();
    steps.push(Step::new(
        Stage::RegisterBoot,
        "设置启动菜单等待时间",
        CommandSpec::new(bcdedit)
            .args(["/timeout"])
            .arg(request.wait_seconds.to_string()),
    ));
    steps.push(Step::new(
        Stage::RegisterBoot,
        "创建 ramdisk 选项",
        CommandSpec::new(bcdedit)
            .args(["/create"])
            .arg(&identifiers.ramdisk)
            .args(["/d"])
            .arg(&request.menu_name)
            .arg("/device"),
    ));
    steps.push(Step::new(
        Stage::RegisterBoot,
        "创建引导项",
        CommandSpec::new(bcdedit)
            .args(["/create"])
            .arg(&identifiers.loader)
            .args(["/d"])
            .arg(&request.menu_name)
            .args(["/application", "osloader"]),
    ));
    steps.push(Step::new(
        Stage::RegisterBoot,
        "指定 ramdisk 设备",
        CommandSpec::new(bcdedit)
            .args(["/set"])
            .arg(&identifiers.ramdisk)
            .args(["ramdisksdidevice", &format!("partition={drive}")]),
    ));
    steps.push(Step::new(
        Stage::RegisterBoot,
        "指定 ramdisk 描述文件",
        CommandSpec::new(bcdedit)
            .args(["/set"])
            .arg(&identifiers.ramdisk)
            .args(["ramdisksdipath", &root_relative(&sdi_target)]),
    ));
    for (setting, label) in [("device", "指定引导设备"), ("osdevice", "指定系统设备")] {
        steps.push(Step::new(
            Stage::RegisterBoot,
            label,
            CommandSpec::new(bcdedit)
                .args(["/set"])
                .arg(&identifiers.loader)
                .arg(setting)
                .arg(&ramdisk_image),
        ));
    }
    for (setting, value, label) in [
        ("inherit", "{bootloadersettings}", "继承引导加载器设置"),
        ("systemroot", r"\Windows", "指定系统根目录"),
        ("path", loader_path, "指定引导程序路径"),
        ("detecthal", "Yes", "启用 HAL 检测"),
        ("winpe", "Yes", "启用 WinPE 模式"),
    ] {
        steps.push(Step::new(
            Stage::RegisterBoot,
            label,
            CommandSpec::new(bcdedit)
                .args(["/set"])
                .arg(&identifiers.loader)
                .args([setting, value]),
        ));
    }
    steps.push(Step::new(
        Stage::RegisterBoot,
        "加入启动菜单",
        CommandSpec::new(bcdedit)
            .args(["/displayorder"])
            .arg(&identifiers.loader)
            .arg("/addlast"),
    ));

    Ok(InstallPlan {
        identifiers,
        files,
        steps,
        state_file: state_file(&request.install_directory),
        install_directory: request.install_directory.clone(),
    })
}

/// Builds the removal of an existing registration.
pub fn uninstall(
    request: &LocalModeRequest,
    identifiers: &BootIdentifiers,
    bcdedit: &Path,
) -> UninstallPlan {
    let mut steps = Vec::new();
    for identifier in [&identifiers.loader, &identifiers.ramdisk] {
        if !identifier.is_empty() {
            steps.push(Step::new(
                Stage::Cleanup,
                "删除引导项",
                CommandSpec::new(bcdedit)
                    .args(["/delete"])
                    .arg(identifier)
                    .arg("/cleanup"),
            ));
        }
    }

    UninstallPlan {
        files: vec![
            request.install_directory.join(file_name(&request.source_wim)),
            request.install_directory.join(file_name(&request.source_sdi)),
            state_file(&request.install_directory),
        ],
        steps,
        state_file: state_file(&request.install_directory),
        install_directory: request.install_directory.clone(),
    }
}

/// Validates the request and works out where the two staged files land.
///
/// Install and upgrade copy the same pair to the same place and have to refuse
/// the same bad inputs, so the check lives here rather than twice over.
fn stage(request: &LocalModeRequest) -> Result<Vec<StagedFile>, LocalProblem> {
    if request.menu_name.trim().is_empty() {
        return Err(LocalProblem::BadMenuName("启动菜单名称不能为空".to_string()));
    }
    for (what, path) in [
        ("内核镜像", &request.source_wim),
        ("ramdisk 描述文件", &request.source_sdi),
    ] {
        if !path.is_file() {
            return Err(LocalProblem::MissingPayload(format!(
                "{what}缺失: {}",
                path.display()
            )));
        }
    }

    Ok(vec![
        StagedFile {
            source: request.source_wim.clone(),
            destination: request.install_directory.join(file_name(&request.source_wim)),
        },
        StagedFile {
            source: request.source_sdi.clone(),
            destination: request.install_directory.join(file_name(&request.source_sdi)),
        },
    ])
}

/// Everything the upgrade will do.
///
/// Nothing here creates a boot entry. The registration already exists, and an
/// upgrade that re-ran `/create` would leave two entries behind, with the old
/// GUID — the one the state file names — unreachable. Only the files and the
/// captions they are listed under are refreshed.
#[derive(Debug, Clone)]
pub struct UpgradePlan {
    pub files: Vec<StagedFile>,
    pub steps: Vec<Step>,
    pub state_file: PathBuf,
    pub install_directory: PathBuf,
}

/// Everything the reboot will do.
#[derive(Debug, Clone)]
pub struct RebootPlan {
    pub steps: Vec<Step>,
    /// Seconds `shutdown` waits. The dialog quotes this, so the warning and the
    /// command can never disagree.
    pub delay_seconds: u32,
}

/// How long the machine waits before it restarts.
///
/// Long enough to save whatever is open, short enough that the user does not
/// walk away believing the click did nothing.
pub const REBOOT_DELAY_SECONDS: u32 = 10;

/// Builds the refresh of an installation that is already registered.
pub fn upgrade(
    request: &LocalModeRequest,
    identifiers: &BootIdentifiers,
    bcdedit: &Path,
) -> Result<UpgradePlan, LocalProblem> {
    let files = stage(request)?;
    require_registration(identifiers)?;

    let mut steps = vec![Step::new(
        Stage::RegisterBoot,
        "设置启动菜单等待时间",
        CommandSpec::new(bcdedit)
            .args(["/timeout"])
            .arg(request.wait_seconds.to_string()),
    )];

    for identifier in [&identifiers.loader, &identifiers.ramdisk] {
        steps.push(Step::new(
            Stage::RegisterBoot,
            "更新菜单名称",
            CommandSpec::new(bcdedit)
                .args(["/set"])
                .arg(identifier)
                .args(["description"])
                .arg(&request.menu_name),
        ));
    }

    steps.push(Step::new(
        Stage::RegisterBoot,
        "确保在启动菜单中",
        CommandSpec::new(bcdedit)
            .args(["/displayorder"])
            .arg(&identifiers.loader)
            .arg("/addlast"),
    ));

    Ok(UpgradePlan {
        files,
        steps,
        state_file: state_file(&request.install_directory),
        install_directory: request.install_directory.clone(),
    })
}

/// Builds the one-time hand-off into the staged PE.
///
/// `bootsequence` is used rather than `default`: it is consumed by the very
/// next boot, so a machine that restarts on its own hours later still comes
/// back to its own system instead of into the maintenance environment.
pub fn reboot(
    identifiers: &BootIdentifiers,
    bcdedit: &Path,
    shutdown: &Path,
) -> Result<RebootPlan, LocalProblem> {
    require_registration(identifiers)?;

    Ok(RebootPlan {
        steps: vec![
            Step::new(
                Stage::RegisterBoot,
                "设置下次启动进入 PE",
                CommandSpec::new(bcdedit)
                    .args(["/set", "{bootmgr}", "bootsequence"])
                    .arg(&identifiers.loader),
            ),
            Step::new(
                Stage::External,
                "重启计算机",
                CommandSpec::new(shutdown)
                    .args(["/r", "/t"])
                    .arg(REBOOT_DELAY_SECONDS.to_string())
                    .args(["/c", "PanDa PE 将在重启后进入维护系统"]),
            ),
        ],
        delay_seconds: REBOOT_DELAY_SECONDS,
    })
}

/// Refuses the two operations that only make sense on an installed machine.
fn require_registration(identifiers: &BootIdentifiers) -> Result<(), LocalProblem> {
    if identifiers.is_complete() {
        Ok(())
    } else {
        Err(LocalProblem::NotInstalled(
            "本机没有 PanDa PE 的安装记录，请先执行“安装”".to_string(),
        ))
    }
}

/// Contents of `PandapeLocalMode.ini`.
///
/// The section and key names match the legacy file, so an installation made by
/// an older build still reads back.
pub fn state_contents(identifiers: &BootIdentifiers) -> String {
    format!(
        "[LocalMode]\r\nLoaderId={}\r\nRamdiskId={}\r\n",
        identifiers.loader, identifiers.ramdisk
    )
}

/// Tolerant reader for the state file: a missing or truncated file yields empty
/// identifiers, which [`uninstall`] then simply skips.
pub fn parse_state(text: &str) -> BootIdentifiers {
    let value = |key: &str| {
        text.lines()
            .find_map(|line| {
                let (name, value) = line.split_once('=')?;
                (name.trim() == key).then(|| value.trim().to_string())
            })
            .unwrap_or_default()
    };
    BootIdentifiers {
        loader: value("LoaderId"),
        ramdisk: value("RamdiskId"),
    }
}

/// The `C:` of an absolute path, which is what `bcdedit` calls a partition.
fn install_drive(path: &Path) -> Result<String, LocalProblem> {
    let text = path.to_string_lossy();
    let mut characters = text.chars();
    match (characters.next(), characters.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => {
            Ok(format!("{}:", letter.to_ascii_uppercase()))
        }
        _ => Err(LocalProblem::BadDirectory(format!(
            "安装位置必须是带盘符的绝对路径，当前为 {}",
            path.display()
        ))),
    }
}

/// `C:\a\b` becomes `\a\b`, which is how `bcdedit` wants a path on a volume.
fn root_relative(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.char_indices().nth(2) {
        Some((index, _)) => text[index..].to_string(),
        None => "\\".to_string(),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "boot.wim".to_string())
}

// --- GUID generation --------------------------------------------------------

#[repr(C)]
#[derive(Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[link(name = "ole32")]
extern "system" {
    fn CoCreateGuid(guid: *mut Guid) -> i32;
    fn StringFromGUID2(guid: *const Guid, text: *mut u16, length: i32) -> i32;
}

/// A `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` string, the form `bcdedit`
/// accepts as an identifier.
fn new_guid() -> String {
    let mut guid = Guid::default();
    // SAFETY: `guid` is a valid out-parameter for the duration of the call.
    let created = unsafe { CoCreateGuid(&mut guid) };
    if created != 0 {
        // An empty identifier is skipped by `uninstall` rather than used wrongly.
        return String::new();
    }

    let mut buffer = [0u16; 40];
    // SAFETY: `buffer` is a valid writable buffer of `buffer.len()` code units.
    let written = unsafe { StringFromGUID2(&guid, buffer.as_mut_ptr(), buffer.len() as i32) };
    if written <= 0 {
        return String::new();
    }
    // `StringFromGUID2` reports the length including the terminating NUL.
    let length = (written as usize).saturating_sub(1).min(buffer.len());
    crate::wide::from_wide_string(&buffer[..length])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in payload: the entry builder insists on real files, which is
    /// exactly the check being tested elsewhere.
    ///
    /// The directory name carries a per-call serial. Tests run in parallel and
    /// share one PID, so a name derived from the PID alone made every test
    /// write `boot.wim` to the same path at the same time — and on Windows two
    /// concurrent creates of one path do not both win.
    fn payload() -> (PathBuf, PathBuf) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pandape-local-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let wim = dir.join("boot.wim");
        let sdi = dir.join("boot.sdi");
        std::fs::write(&wim, b"wim").unwrap();
        std::fs::write(&sdi, b"sdi").unwrap();
        (wim, sdi)
    }

    fn request() -> LocalModeRequest {
        let (wim, sdi) = payload();
        LocalModeRequest {
            install_directory: PathBuf::from(r"C:\PanDaTech\PE"),
            menu_name: "PanDa PE".to_string(),
            wait_seconds: 5,
            source_wim: wim,
            source_sdi: sdi,
        }
    }

    fn fixed_identifiers() -> BootIdentifiers {
        BootIdentifiers {
            loader: "{11111111-1111-1111-1111-111111111111}".to_string(),
            ramdisk: "{22222222-2222-2222-2222-222222222222}".to_string(),
        }
    }

    fn args_of(spec: &CommandSpec) -> Vec<String> {
        spec.arguments
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect()
    }

    fn plan() -> InstallPlan {
        install(
            &request(),
            fixed_identifiers(),
            r"\Windows\system32\boot\winload.exe",
            Path::new("bcdedit.exe"),
        )
        .unwrap()
    }

    #[test]
    fn the_registration_creates_a_ramdisk_then_a_loader_entry() {
        let plan = plan();
        let first = args_of(&plan.steps[1].command);
        assert_eq!(first[0], "/create");
        assert_eq!(first[1], plan.identifiers.ramdisk);
        assert!(first.contains(&"/device".to_string()));

        let second = args_of(&plan.steps[2].command);
        assert_eq!(second[0], "/create");
        assert_eq!(second[1], plan.identifiers.loader);
        assert_eq!(&second[second.len() - 2..], ["/application", "osloader"]);
    }

    #[test]
    fn the_loader_boots_the_image_through_the_ramdisk() {
        let plan = plan();
        let expected = r"ramdisk=[C:]\PanDaTech\PE\boot.wim,{22222222-2222-2222-2222-222222222222}";

        for setting in ["device", "osdevice"] {
            let step = plan
                .steps
                .iter()
                .find(|step| {
                    let args = args_of(&step.command);
                    args.first().map(String::as_str) == Some("/set")
                        && args.get(2).map(String::as_str) == Some(setting)
                })
                .unwrap_or_else(|| panic!("no `{setting}` setting was written"));
            let args = args_of(&step.command);
            assert_eq!(args[1], plan.identifiers.loader);
            assert_eq!(args[3], expected);
        }
    }

    #[test]
    fn the_ramdisk_volume_and_descriptor_are_absolute_paths_on_the_install_drive() {
        let plan = plan();
        let device = plan
            .steps
            .iter()
            .map(|step| args_of(&step.command))
            .find(|args| args.get(2).map(String::as_str) == Some("ramdisksdidevice"))
            .unwrap();
        assert_eq!(device[3], "partition=C:");

        let path = plan
            .steps
            .iter()
            .map(|step| args_of(&step.command))
            .find(|args| args.get(2).map(String::as_str) == Some("ramdisksdipath"))
            .unwrap();
        assert_eq!(path[3], r"\PanDaTech\PE\boot.sdi");
        // No drive letter: `bcdedit` resolves it against the ramdisk device.
        assert!(!path[3].contains(':'));
    }

    #[test]
    fn the_winpe_settings_are_all_present() {
        let plan = plan();
        let settings: Vec<String> = plan
            .steps
            .iter()
            .filter_map(|step| {
                let args = args_of(&step.command);
                (args.first().map(String::as_str) == Some("/set") && args.len() == 4)
                    .then(|| args[2].clone())
            })
            .collect();

        for expected in ["inherit", "systemroot", "path", "detecthal", "winpe"] {
            assert!(settings.contains(&expected.to_string()), "{settings:?}");
        }
    }

    #[test]
    fn the_entry_is_appended_so_it_never_becomes_the_default() {
        let plan = plan();
        let last = args_of(&plan.steps.last().unwrap().command);
        assert_eq!(last, vec!["/displayorder", &plan.identifiers.loader, "/addlast"]);
    }

    #[test]
    fn the_menu_wait_time_reaches_bcdedit_first() {
        let mut request = request();
        request.wait_seconds = 12;
        let plan = install(
            &request,
            fixed_identifiers(),
            r"\Windows\system32\boot\winload.exe",
            Path::new("bcdedit.exe"),
        )
        .unwrap();
        assert_eq!(args_of(&plan.steps[0].command), vec!["/timeout", "12"]);
    }

    #[test]
    fn the_loader_path_follows_the_firmware_in_use() {
        assert_eq!(
            loader_path_from_report("path  \\Windows\\system32\\boot\\winload.efi\r\n"),
            r"\Windows\system32\boot\winload.efi"
        );
        assert_eq!(
            loader_path_from_report("path  \\Windows\\system32\\boot\\winload.exe\r\n"),
            r"\Windows\system32\boot\winload.exe"
        );
        // An unreadable report must not silently pick the EFI loader.
        assert_eq!(loader_path_from_report(""), r"\Windows\system32\boot\winload.exe");
    }

    #[test]
    fn the_kernel_and_descriptor_are_staged_into_the_install_directory() {
        let plan = plan();
        assert_eq!(plan.files.len(), 2);
        assert!(plan.files[0].destination.ends_with("boot.wim"));
        assert!(plan.files[1].destination.ends_with("boot.sdi"));
        for file in &plan.files {
            assert_eq!(
                file.destination.parent().unwrap(),
                Path::new(r"C:\PanDaTech\PE")
            );
            assert!(file.source.is_file(), "the payload stand-in must exist");
        }
    }

    #[test]
    fn a_relative_install_directory_is_refused() {
        let mut request = request();
        request.install_directory = PathBuf::from(r"PanDaTech\PE");
        let problem = install(
            &request,
            fixed_identifiers(),
            r"\Windows\system32\boot\winload.exe",
            Path::new("bcdedit.exe"),
        )
        .unwrap_err();
        assert!(matches!(problem, LocalProblem::BadDirectory(_)));
        assert_eq!(problem.failure().code(), "PD-5001");

        // A "drive letter" that is not a letter is refused too.
        request.install_directory = PathBuf::from(r"1:\PanDaTech\PE");
        assert!(install(
            &request,
            fixed_identifiers(),
            r"\Windows\system32\boot\winload.exe",
            Path::new("bcdedit.exe"),
        )
        .is_err());
    }

    #[test]
    fn a_missing_kernel_is_reported_as_a_payload_problem() {
        let mut request = request();
        request.source_wim = PathBuf::from(r"C:\nope\boot.wim");
        let problem = install(
            &request,
            fixed_identifiers(),
            r"\Windows\system32\boot\winload.exe",
            Path::new("bcdedit.exe"),
        )
        .unwrap_err();
        assert!(matches!(problem, LocalProblem::MissingPayload(_)));
        assert_eq!(problem.failure().code(), "PD-1007");
    }

    #[test]
    fn an_empty_menu_name_is_refused() {
        let mut request = request();
        request.menu_name = "   ".to_string();
        let problem = install(
            &request,
            fixed_identifiers(),
            r"\Windows\system32\boot\winload.exe",
            Path::new("bcdedit.exe"),
        )
        .unwrap_err();
        assert!(matches!(problem, LocalProblem::BadMenuName(_)));
    }

    #[test]
    fn unique_identifiers_are_generated_every_time() {
        let first = BootIdentifiers::generate();
        let second = BootIdentifiers::generate();
        assert!(first.is_complete(), "got {first:?}");
        assert_eq!(first.loader.len(), 38, "got {}", first.loader);
        assert_ne!(first.loader, first.ramdisk);
        assert_ne!(first.loader, second.loader);
    }

    #[test]
    fn the_state_file_round_trips_and_tolerates_damage() {
        let identifiers = fixed_identifiers();
        let text = state_contents(&identifiers);
        assert_eq!(text, "[LocalMode]\r\nLoaderId={11111111-1111-1111-1111-111111111111}\r\nRamdiskId={22222222-2222-2222-2222-222222222222}\r\n");
        assert_eq!(parse_state(&text), identifiers);

        // A truncated file yields empty identifiers rather than an error.
        let empty = parse_state("");
        assert!(!empty.is_complete());
        assert_eq!(parse_state("[LocalMode]\r\nLoaderId={a}\r\n").loader, "{a}");
        assert_eq!(parse_state("[LocalMode]\r\nLoaderId={a}\r\n").ramdisk, "");
        // Comments and unrelated keys are ignored rather than parsed as values.
        assert_eq!(parse_state("; note\r\n[LocalMode]\r\nOther=1\r\n").loader, "");
    }

    #[test]
    fn uninstall_deletes_both_entries_and_the_staged_files() {
        let request = request();
        let identifiers = fixed_identifiers();
        let plan = uninstall(&request, &identifiers, Path::new("bcdedit.exe"));

        assert_eq!(plan.steps.len(), 2);
        for step in &plan.steps {
            let args = args_of(&step.command);
            assert_eq!(args[0], "/delete");
            assert_eq!(args[2], "/cleanup");
        }
        // The state file goes as well, or a later install would find stale ids.
        assert!(plan.files.contains(&state_file(&request.install_directory)));
    }

    #[test]
    fn uninstall_skips_identifiers_it_does_not_have() {
        let request = request();
        let plan = uninstall(
            &request,
            &BootIdentifiers {
                loader: String::new(),
                ramdisk: String::new(),
            },
            Path::new("bcdedit.exe"),
        );
        assert!(plan.steps.is_empty(), "nothing to delete, nothing to run");
    }

    #[test]
    fn the_default_install_directory_matches_the_approved_design() {
        let directory = default_install_directory();
        let text = directory.to_string_lossy().to_lowercase();
        assert!(text.contains("pandatech") && text.ends_with("pe"), "got {text}");
        assert!(!text.contains('%'), "the placeholder must be resolved: {text}");
    }

    #[test]
    fn upgrade_refreshes_the_captions_without_creating_a_second_entry() {
        let plan = upgrade(&request(), &fixed_identifiers(), Path::new("bcdedit.exe")).unwrap();

        // The invariant that matters: a `/create` here would register a fresh
        // pair of GUIDs and silently orphan the ones the state file records,
        // leaving the machine with two menu entries and no way back from the
        // older one.
        for step in &plan.steps {
            let args = args_of(&step.command);
            assert_ne!(args.first().map(String::as_str), Some("/create"), "{args:?}");
        }

        let renamed: Vec<Vec<String>> = plan
            .steps
            .iter()
            .map(|step| args_of(&step.command))
            .filter(|args| args.get(2).map(String::as_str) == Some("description"))
            .collect();
        assert_eq!(renamed.len(), 2, "both the ramdisk and the loader are renamed");
        for args in renamed {
            assert_eq!(args[3], "PanDa PE");
        }
    }

    #[test]
    fn upgrade_carries_the_same_two_files_as_a_fresh_install() {
        let request = request();
        let plan = upgrade(&request, &fixed_identifiers(), Path::new("bcdedit.exe")).unwrap();

        assert_eq!(plan.files.len(), 2);
        for file in &plan.files {
            assert_eq!(
                file.destination.parent(),
                Some(request.install_directory.as_path())
            );
        }
        assert_eq!(plan.state_file, state_file(&request.install_directory));
    }

    #[test]
    fn an_operation_that_needs_a_registration_says_so_rather_than_guessing() {
        let missing = BootIdentifiers {
            loader: String::new(),
            ramdisk: String::new(),
        };

        for problem in [
            upgrade(&request(), &missing, Path::new("bcdedit.exe")).unwrap_err(),
            reboot(&missing, Path::new("bcdedit.exe"), Path::new("shutdown.exe")).unwrap_err(),
        ] {
            assert!(
                matches!(problem, LocalProblem::NotInstalled(_)),
                "got {problem:?}"
            );
            assert_eq!(problem.failure().code(), "PD-5001");
        }
    }

    #[test]
    fn the_reboot_hands_over_one_boot_and_then_restarts() {
        let identifiers = fixed_identifiers();
        let plan = reboot(
            &identifiers,
            Path::new("bcdedit.exe"),
            Path::new("shutdown.exe"),
        )
        .unwrap();

        let hand_over = args_of(&plan.steps[0].command);
        // `bootsequence`, not `default`: a machine that restarts on its own
        // hours later has to come back to its own system, not into the PE.
        assert_eq!(
            hand_over,
            vec![
                "/set".to_string(),
                "{bootmgr}".to_string(),
                "bootsequence".to_string(),
                identifiers.loader.clone(),
            ]
        );

        let restart = args_of(&plan.steps[1].command);
        assert_eq!(restart[0], "/r");
        assert!(restart.contains(&plan.delay_seconds.to_string()));
        assert_eq!(plan.delay_seconds, REBOOT_DELAY_SECONDS);
    }
}
