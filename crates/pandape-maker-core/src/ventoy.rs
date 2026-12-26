//! Driving Ventoy's own command line.
//!
//! Ventoy 1.0.86 added a headless mode, which is what makes "更新 Ventoy 组件"
//! possible at all — before that the only way to touch a Ventoy drive was to
//! open its window and click through it.
//!
//! ```text
//! Ventoy2Disk.exe VTOYCLI CMD DISK [Options]
//!
//!   arg1  VTOYCLI         fixed
//!   arg2  /I | /U         install or update
//!   arg3  /Drive:F:       by drive letter
//!         /PhyDrive:1     by physical disk number
//!
//!   /GPT           GPT instead of the default MBR        (install only)
//!   /NOSB          do not enable Secure Boot support     (install and update)
//!   /NOUSBCheck    skip the "is this really USB" check   (install only)
//!   /R:XXX         reserve XXX MB at the end             (install only)
//!   /FS:XXX        NTFS / EXFAT / FAT32 …                (install only)
//!   /NonDest       non-destructive install               (install only)
//! ```
//!
//! Progress cannot be read from stdout — the tool detaches from the console.
//! It reports through three files in **its own working directory**:
//!
//! | File               | Meaning                                            |
//! |--------------------|----------------------------------------------------|
//! | `cli_log.txt`      | full log of the run                                |
//! | `cli_percent.txt`  | progress percentage                                |
//! | `cli_done.txt`     | appears when finished; `0` = success, `1` = failure |
//!
//! Two consequences the rest of the product has to respect:
//!
//! * the working directory must be set explicitly. Left alone, it would be the
//!   folder holding `Ventoy2Disk.exe`, which is exactly the place an installed
//!   build may not be allowed to write to — and a tool that cannot create
//!   `cli_done.txt` looks like a tool that never finishes.
//! * an update refuses to run when the drive has no Ventoy on it ("No Ventoy
//!   information detected"), so the installed version is checked first.
//!
//! Source of truth: <https://www.ventoy.net/en/doc_windows_cli.html>.
//! The options table above, the `/Drive:D:` spelling and the contents of
//! `cli_done.txt` were all taken from that page.

use crate::error::{self, Failure};
use crate::model::FsType;
use crate::process::CommandSpec;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// First Ventoy release with the `VTOYCLI` entry point.
pub const MINIMUM_CLI_VERSION: &str = "1.0.86";

/// The fixed first argument.
pub const CLI_TOKEN: &str = "VTOYCLI";

/// Progress file names, relative to the working directory.
pub const LOG_FILE: &str = "cli_log.txt";
pub const PERCENT_FILE: &str = "cli_percent.txt";
pub const DONE_FILE: &str = "cli_done.txt";

/// `grub\grub.cfg` inside the 32 MiB `VTOYEFI` partition carries the installed
/// version on a `VENTOY_VERSION` line.
pub const VTOYEFI_GRUB_CFG: &str = r"grub\grub.cfg";
/// The package layout keeps the version in a plain file instead.
pub const PACKAGE_VERSION_FILE: &str = r"ventoy\version";

/// Install Ventoy, or update the copy already on the drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Install,
    Upgrade,
}

impl Action {
    /// The `arg2` command word.
    pub fn command_word(self) -> &'static str {
        match self {
            Action::Install => "/I",
            Action::Upgrade => "/U",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Install => "写入 Ventoy",
            Action::Upgrade => "更新 Ventoy 组件",
        }
    }
}

/// Which disk to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// `E:` — measured from the volume the user picked.
    DriveLetter(char),
    /// Zero-based physical disk number, the same one the partition planner uses.
    PhysicalDrive(i32),
}

impl Target {
    /// The `arg3` value.
    pub fn argument(self) -> Result<String, VentoyProblem> {
        match self {
            // The documented form is `/Drive:D:` — a colon after `Drive` *and*
            // after the letter, which is easy to misread as `/DriveD:`.
            Target::DriveLetter(letter) if letter.is_ascii_alphabetic() => {
                Ok(format!("/Drive:{}:", letter.to_ascii_uppercase()))
            }
            Target::DriveLetter(letter) => Err(VentoyProblem::BadTarget(format!(
                "盘符不可用: {letter:?}"
            ))),
            Target::PhysicalDrive(index) if index >= 0 => Ok(format!("/PhyDrive:{index}")),
            Target::PhysicalDrive(index) => Err(VentoyProblem::BadTarget(format!(
                "物理磁盘号不可用: {index}"
            ))),
        }
    }
}

/// The optional parameters.
///
/// All of them default to "off", which is Ventoy's own default: MBR, Secure
/// Boot support enabled, USB check on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Options {
    /// `/GPT`. Install only.
    pub gpt: bool,
    /// `/NOSB`. Ventoy enables Secure Boot support by default; this turns it off.
    pub no_secure_boot: bool,
    /// `/NOUSBCheck`. Install only — Ventoy refuses a non-USB disk otherwise.
    pub no_usb_check: bool,
    /// `/R:XXX`, megabytes reserved at the end of the disk. Install only.
    pub reserve_mb: Option<u32>,
    /// `/FS:XXX`. Install only.
    pub file_system: Option<FsType>,
    /// `/NonDest`. Install only.
    pub non_destructive: bool,
}

impl Options {
    /// The flags to append, in documented order.
    ///
    /// The install-only switches are dropped for an update rather than passed
    /// along: the documentation scopes them to installation, and Ventoy ignores
    /// them there anyway, so passing them would only suggest they did something.
    pub fn arguments(&self, action: Action) -> Vec<String> {
        let mut arguments = Vec::new();
        if action != Action::Install {
            if self.no_secure_boot {
                arguments.push("/NOSB".to_string());
            }
            return arguments;
        }

        if self.gpt {
            arguments.push("/GPT".to_string());
        }
        if self.no_secure_boot {
            arguments.push("/NOSB".to_string());
        }
        if self.no_usb_check {
            arguments.push("/NOUSBCheck".to_string());
        }
        if let Some(megabytes) = self.reserve_mb {
            arguments.push(format!("/R:{megabytes}"));
        }
        if let Some(file_system) = self.file_system {
            arguments.push(format!("/FS:{}", file_system.label().to_uppercase()));
        }
        if self.non_destructive {
            arguments.push("/NonDest".to_string());
        }
        arguments
    }
}

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VentoyRequest {
    pub action: Action,
    pub target: Target,
    pub options: Options,
    /// Directory the three status files are written into. **Must be writable**,
    /// which is why it is never left to default.
    pub working_directory: PathBuf,
}

impl VentoyRequest {
    pub fn new(action: Action, target: Target) -> Self {
        Self {
            action,
            target,
            options: Options::default(),
            working_directory: default_working_directory(),
        }
    }

    /// Where the three status files will appear.
    pub fn files(&self) -> OutputFiles {
        OutputFiles::in_directory(&self.working_directory)
    }
}

/// The three files Ventoy reports through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFiles {
    pub log: PathBuf,
    pub percent: PathBuf,
    pub done: PathBuf,
}

impl OutputFiles {
    pub fn in_directory(directory: &Path) -> Self {
        Self {
            log: directory.join(LOG_FILE),
            percent: directory.join(PERCENT_FILE),
            done: directory.join(DONE_FILE),
        }
    }
}

/// Where the status files go when the caller does not choose: beside the tool's
/// own configuration, which is portable-first and therefore writable.
pub fn default_working_directory() -> PathBuf {
    crate::paths::store_dir().join("ventoy-work")
}

/// How far along a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Nothing has started.
    Idle,
    /// `cli_percent.txt` is present and `cli_done.txt` is not.
    Running { percent: u8 },
    Succeeded,
    Failed,
}

impl Status {
    pub fn is_finished(self) -> bool {
        matches!(self, Status::Succeeded | Status::Failed)
    }
}

/// Why Ventoy cannot be driven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VentoyProblem {
    /// The target disk could not be described.
    BadTarget(String),
    /// `Ventoy2Disk.exe` is not where it should be.
    MissingTool(String),
    /// The bundled Ventoy is older than the command-line entry point.
    TooOld(String),
}

impl VentoyProblem {
    pub fn failure(&self) -> Failure {
        let detail = match self {
            VentoyProblem::BadTarget(detail)
            | VentoyProblem::MissingTool(detail)
            | VentoyProblem::TooOld(detail) => detail.clone(),
        };
        Failure::new(error::require("PD-1007")).with_detail(detail)
    }
}

impl From<VentoyProblem> for Failure {
    fn from(problem: VentoyProblem) -> Self {
        problem.failure()
    }
}

/// Builds the `VTOYCLI` invocation.
pub fn command(
    request: &VentoyRequest,
    executable: &Path,
) -> Result<CommandSpec, VentoyProblem> {
    if !executable.is_file() {
        return Err(VentoyProblem::MissingTool(format!(
            "Ventoy 组件缺失: {}",
            executable.display()
        )));
    }

    let target = request.target.argument()?;
    let mut arguments = vec![CLI_TOKEN.to_string(), request.action.command_word().to_string()];
    arguments.push(target);
    arguments.extend(request.options.arguments(request.action));

    Ok(CommandSpec::new(executable)
        .args(arguments)
        // Without this the status files would land next to the tool, which may
        // be read-only, and the run would look like it never finished.
        .current_dir(&request.working_directory))
}

/// Launches Ventoy's own window, for the releases that predate `VTOYCLI`.
pub fn open_tool_window(executable: &Path) -> CommandSpec {
    CommandSpec::new(executable)
}

/// Which route a given bundled Ventoy has to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    /// `VTOYCLI`, with the job's progress read from the status files.
    CommandLine,
    /// Older than [`MINIMUM_CLI_VERSION`]: the tool's window has to be opened.
    OpenToolWindow,
}

/// Chooses the route for a bundled version.
///
/// An unreadable version is treated as too old: silently assuming the command
/// line exists would leave the user watching a window that never appears to
/// make progress.
pub fn strategy(bundled_version: &str) -> Strategy {
    if supports_cli(bundled_version) {
        Strategy::CommandLine
    } else {
        Strategy::OpenToolWindow
    }
}

/// Whether a version has the `VTOYCLI` entry point.
pub fn supports_cli(version: &str) -> bool {
    !version_parts(version).is_empty()
        && compare_versions(version, MINIMUM_CLI_VERSION) != Ordering::Less
}

/// Compares two dotted version strings, ignoring any non-numeric decoration so
/// that `1.0.99`, `v1.0.99` and `1.0.99-Windows` all mean the same thing.
///
/// Missing components count as zero, so `1.1` equals `1.1.0`.
pub fn compare_versions(left: &str, right: &str) -> Ordering {
    let left = version_parts(left);
    let right = version_parts(right);
    for index in 0..left.len().max(right.len()) {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        match a.cmp(&b) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    Ordering::Equal
}

fn version_parts(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|piece| !piece.is_empty())
        .filter_map(|piece| piece.parse::<u64>().ok())
        .collect()
}

/// Reads the progress percentage Ventoy wrote.
pub fn parse_percent(text: &str) -> Option<u8> {
    let digits: String = text
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u32>().ok().map(|value| value.min(100) as u8)
}

/// Reads `cli_done.txt`: `0` means success, `1` means failure.
pub fn parse_done(text: &str) -> Option<bool> {
    match text.trim() {
        "0" => Some(true),
        "1" => Some(false),
        _ => None,
    }
}

/// Reads the three files and reports where the run got to.
pub fn read_status(files: &OutputFiles) -> Status {
    if let Ok(text) = std::fs::read_to_string(&files.done) {
        return match parse_done(&text) {
            Some(true) => Status::Succeeded,
            // `1` means the tool ran and failed; anything else means it wrote
            // something unexpected, which is not a success either.
            Some(false) => Status::Failed,
            None => Status::Failed,
        };
    }

    match std::fs::read_to_string(&files.percent) {
        Ok(text) => Status::Running {
            percent: parse_percent(&text).unwrap_or(0),
        },
        Err(_) => Status::Idle,
    }
}

/// Clears the status files so a new run is not confused with the last one.
pub fn clear_status(files: &OutputFiles) -> std::io::Result<()> {
    for path in [&files.percent, &files.done] {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

// --- version discovery ------------------------------------------------------

/// The version on the drive, read from `VTOYEFI:\grub\grub.cfg`.
pub fn version_from_grub_cfg(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        // The line looks like `set VENTOY_VERSION="1.0.99"`.
        if !key.contains("VENTOY_VERSION") {
            return None;
        }
        let value = value.trim().trim_matches('"').trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// The version from the package's plain `ventoy\version` file.
///
/// This is the same file Ventoy's own tool reads to show "installer version",
/// so it is the authoritative source for what this build ships.
pub fn version_from_version_file(text: &str) -> Option<String> {
    let value = text.trim().trim_matches('"').trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// Looks for a version under `root`, trying the package layout first and the
/// raw `VTOYEFI` partition second.
pub fn read_version(root: &Path) -> Option<String> {
    if let Ok(text) = std::fs::read_to_string(root.join(PACKAGE_VERSION_FILE)) {
        if let Some(version) = version_from_version_file(&text) {
            return Some(version);
        }
    }
    let text = std::fs::read_to_string(root.join(VTOYEFI_GRUB_CFG)).ok()?;
    version_from_grub_cfg(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A per-call serial for naming scratch directories.
    ///
    /// Tests run in parallel and share one PID, so a name derived from the PID
    /// alone puts every test on the same directory and the writes collide.
    fn unique_serial() -> usize {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        SERIAL.fetch_add(1, Ordering::Relaxed)
    }

    fn request(action: Action) -> VentoyRequest {
        let mut request = VentoyRequest::new(action, Target::PhysicalDrive(1));
        request.working_directory = std::env::temp_dir();
        request
    }

    fn args_of(spec: &CommandSpec) -> Vec<String> {
        spec.arguments
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect()
    }

    fn existing_program() -> PathBuf {
        crate::paths::executable_path()
    }

    #[test]
    fn an_upgrade_matches_the_documented_example() {
        let spec = command(&request(Action::Upgrade), &existing_program()).unwrap();
        assert_eq!(args_of(&spec), vec!["VTOYCLI", "/U", "/PhyDrive:1"]);
    }

    #[test]
    fn an_install_with_options_matches_the_documented_example() {
        let mut request = request(Action::Install);
        request.target = Target::PhysicalDrive(2);
        request.options = Options {
            gpt: true,
            no_usb_check: true,
            no_secure_boot: true,
            reserve_mb: Some(4096),
            ..Options::default()
        };
        let spec = command(&request, &existing_program()).unwrap();
        assert_eq!(
            args_of(&spec),
            vec![
                "VTOYCLI",
                "/I",
                "/PhyDrive:2",
                "/GPT",
                "/NOSB",
                "/NOUSBCheck",
                "/R:4096"
            ]
        );
    }

    #[test]
    fn a_drive_letter_target_keeps_the_colon_and_drops_the_backslash() {
        let mut request = request(Action::Upgrade);
        request.target = Target::DriveLetter('d');
        let spec = command(&request, &existing_program()).unwrap();
        // The documented form is `/Drive:D:` — upper-cased, no backslash.
        assert_eq!(args_of(&spec), vec!["VTOYCLI", "/U", "/Drive:D:"]);
        assert_eq!(
            Target::DriveLetter('e').argument().unwrap(),
            "/Drive:E:"
        );
    }

    #[test]
    fn install_only_switches_are_left_off_an_upgrade() {
        let mut request = request(Action::Upgrade);
        request.options = Options {
            gpt: true,
            no_usb_check: true,
            reserve_mb: Some(1024),
            file_system: Some(FsType::Ntfs),
            non_destructive: true,
            no_secure_boot: true,
        };
        let arguments = args_of(&command(&request, &existing_program()).unwrap());

        // `/NOSB` is documented for both operations and survives…
        assert!(arguments.contains(&"/NOSB".to_string()));
        // …while the rest are install-only and are dropped.
        for dropped in ["/GPT", "/NOUSBCheck", "/R:1024", "/FS:NTFS", "/NonDest"] {
            assert!(
                !arguments.contains(&dropped.to_string()),
                "{dropped} should not be sent on an upgrade: {arguments:?}"
            );
        }
    }

    #[test]
    fn the_file_system_is_upper_cased_for_ventoy() {
        for (fs, expected) in [
            (FsType::Ntfs, "/FS:NTFS"),
            (FsType::Fat32, "/FS:FAT32"),
            (FsType::ExFat, "/FS:EXFAT"),
        ] {
            let options = Options {
                file_system: Some(fs),
                ..Options::default()
            };
            assert!(options
                .arguments(Action::Install)
                .contains(&expected.to_string()));
        }
    }

    #[test]
    fn the_working_directory_is_set_explicitly() {
        // Left to default, the status files would land beside the tool, which a
        // portable install under Program Files cannot write to.
        let mut request = request(Action::Upgrade);
        request.working_directory = std::env::temp_dir();
        let spec = command(&request, &existing_program()).unwrap();
        assert_eq!(spec.working_directory.as_deref(), Some(std::env::temp_dir().as_path()));
        assert!(request.files().done.ends_with(DONE_FILE));
        assert!(request.files().percent.ends_with(PERCENT_FILE));
    }

    #[test]
    fn an_unusable_target_is_refused() {
        let mut request = request(Action::Upgrade);
        request.target = Target::PhysicalDrive(-1);
        assert!(matches!(
            command(&request, &existing_program()),
            Err(VentoyProblem::BadTarget(_))
        ));

        request.target = Target::DriveLetter('1');
        assert!(matches!(
            command(&request, &existing_program()),
            Err(VentoyProblem::BadTarget(_))
        ));
    }

    #[test]
    fn a_missing_tool_is_reported_by_name() {
        let problem = command(&request(Action::Install), Path::new(r"C:\nope\Ventoy2Disk.exe"))
            .unwrap_err();
        assert!(matches!(problem, VentoyProblem::MissingTool(_)));
        assert_eq!(problem.failure().code(), "PD-1007");
    }

    #[test]
    fn status_is_read_back_from_the_three_files() {
        let directory = std::env::temp_dir().join(format!(
            "pandape-ventoy-{}-{}",
            std::process::id(),
            unique_serial()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let files = OutputFiles::in_directory(&directory);
        clear_status(&files).unwrap();

        assert_eq!(read_status(&files), Status::Idle);

        std::fs::write(&files.percent, "42").unwrap();
        assert_eq!(read_status(&files), Status::Running { percent: 42 });

        std::fs::write(&files.done, "0\n").unwrap();
        assert_eq!(read_status(&files), Status::Succeeded);
        assert!(read_status(&files).is_finished());

        std::fs::write(&files.done, "1\n").unwrap();
        assert_eq!(read_status(&files), Status::Failed);

        // An unexpected payload is not a success.
        std::fs::write(&files.done, "yes\n").unwrap();
        assert_eq!(read_status(&files), Status::Failed);

        clear_status(&files).unwrap();
        assert_eq!(read_status(&files), Status::Idle);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn percentage_and_done_payloads_are_parsed_leniently() {
        assert_eq!(parse_percent("0\n"), Some(0));
        assert_eq!(parse_percent("100\n"), Some(100));
        assert_eq!(parse_percent("  57 "), Some(57));
        // A value beyond the scale is clamped rather than rejected.
        assert_eq!(parse_percent("1000"), Some(100));
        assert_eq!(parse_percent(""), None);
        assert_eq!(parse_percent("starting"), None);

        assert_eq!(parse_done("0"), Some(true));
        assert_eq!(parse_done("0\n"), Some(true));
        assert_eq!(parse_done("1"), Some(false));
        assert_eq!(parse_done(""), None);
        assert_eq!(parse_done("true"), None);
    }

    #[test]
    fn versions_compare_numerically_not_as_text() {
        assert_eq!(compare_versions("1.0.99", "1.1.05"), Ordering::Less);
        assert_eq!(compare_versions("1.1.05", "1.0.99"), Ordering::Greater);
        assert_eq!(compare_versions("1.0.99", "1.0.99"), Ordering::Equal);
        // Decoration is ignored, so all three of these are the same version.
        assert_eq!(compare_versions("v1.0.99", "1.0.99"), Ordering::Equal);
        assert_eq!(compare_versions("1.0.99-Windows", "1.0.99"), Ordering::Equal);
        // Missing components count as zero.
        assert_eq!(compare_versions("1.1", "1.1.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.1", "1.1.1"), Ordering::Less);
        // A numeric comparison, not a string one: 10 beats 9.
        assert_eq!(compare_versions("1.0.10", "1.0.9"), Ordering::Greater);
    }

    #[test]
    fn the_command_line_needs_one_point_zero_eightysix() {
        assert!(!supports_cli("1.0.85"));
        assert!(supports_cli("1.0.86"));
        assert!(supports_cli("1.0.99"));
        assert!(supports_cli("1.1.05"));
        // An unknown version is treated as too old rather than as capable.
        assert!(!supports_cli(""));
        assert!(!supports_cli("unknown"));
    }

    #[test]
    fn an_old_bundled_ventoy_falls_back_to_its_own_window() {
        assert_eq!(strategy("1.0.85"), Strategy::OpenToolWindow);
        assert_eq!(strategy("1.0.86"), Strategy::CommandLine);
        assert_eq!(strategy("1.1.05"), Strategy::CommandLine);

        // The fallback launches the tool with no arguments at all.
        let spec = open_tool_window(Path::new(r"C:\Bin\ventoy\Ventoy2Disk.exe"));
        assert!(spec.arguments.is_empty());
    }

    #[test]
    fn the_installed_version_is_read_from_the_ventoy_efi_grub_cfg() {
        let config = "set default=0\n\
                      set timeout=5\n\
                      set VENTOY_VERSION=\"1.0.99\"\n\
                      menuentry 'Ventoy' {\n";
        assert_eq!(version_from_grub_cfg(config).unwrap(), "1.0.99");

        // Unquoted and padded variants are accepted too.
        assert_eq!(
            version_from_grub_cfg("set VENTOY_VERSION= 1.1.05 \n").unwrap(),
            "1.1.05"
        );
        assert!(version_from_grub_cfg("set timeout=5\n").is_none());
        assert!(version_from_grub_cfg("set VENTOY_VERSION=\"\"\n").is_none());
    }

    #[test]
    fn the_bundled_version_is_read_from_the_package_file() {
        assert_eq!(version_from_version_file("1.0.99\n").unwrap(), "1.0.99");
        assert_eq!(version_from_version_file("  1.1.05  ").unwrap(), "1.1.05");
        assert!(version_from_version_file("\n").is_none());
    }

    #[test]
    fn read_version_prefers_the_package_file_then_the_partition() {
        let root = std::env::temp_dir().join(format!(
            "pandape-ventoy-pkg-{}-{}",
            std::process::id(),
            unique_serial()
        ));
        let _ = std::fs::remove_dir_all(&root);

        // Nothing there at all.
        assert!(read_version(&root).is_none());

        // Only the VTOYEFI-style layout.
        std::fs::create_dir_all(root.join("grub")).unwrap();
        std::fs::write(
            root.join(VTOYEFI_GRUB_CFG),
            "set VENTOY_VERSION=\"1.0.90\"\n",
        )
        .unwrap();
        assert_eq!(read_version(&root).unwrap(), "1.0.90");

        // The package file wins when both exist, because it describes this build.
        std::fs::create_dir_all(root.join("ventoy")).unwrap();
        std::fs::write(root.join(PACKAGE_VERSION_FILE), "1.1.05\n").unwrap();
        assert_eq!(read_version(&root).unwrap(), "1.1.05");

        let _ = std::fs::remove_dir_all(&root);
    }
}
