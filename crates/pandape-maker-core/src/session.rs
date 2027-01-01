//! The interface state machine, without a single line of rendering code.
//!
//! The front end is deliberately thin: it turns a [`Session`] and a [`Message`]
//! into widgets and hands every event straight back here. Everything that can
//! be *decided* — which rows a page shows, what the confirmation dialogs say,
//! when the primary button unlocks, what the update tab offers, which screen
//! follows a failure — is decided in this module and covered by the test suite.
//!
//! The split exists for a practical reason as well as a structural one: the
//! rendering stack cannot be built on the development machine, while this
//! module is plain Rust and runs everywhere. Putting the logic here means the
//! part of the application that can be wrong in interesting ways is the part
//! that is actually tested.
//!
//! [`Message`] is one-way and [`Session::update`] returns a list of
//! [`Effect`]s rather than performing them, so a test can assert on the
//! intent („this asks for a kernel upgrade on the selected drive") without a
//! drive, a `diskpart` or a window.

use crate::device::{self, DriveInfo};
use crate::error::{self, Failure};
use crate::model::*;
use crate::notice::{NativeNotice, TaskbarState};
use crate::os;
use crate::qemu::BootMode;
use crate::settings::{AppState, Preferences, Store};
use crate::ventoy::{self, Action as VentoyAction};
use std::path::PathBuf;

/// How long the primary button of a confirmation dialog stays locked.
///
/// The design opens a confirmation with the button disabled and a countdown
/// running, so a destructive action can never be triggered by a stray
/// double-click or a held Enter key.
pub fn countdown_seconds(job: JobKind) -> Option<u32> {
    match job {
        // The two Ventoy dialogs deliberately have no countdown: an update
        // does not touch the user's files.
        JobKind::VentoyUpdate => None,
        // Anything that rewrites the drive, or restarts the machine, gets the
        // long pause.
        JobKind::Create
        | JobKind::Restore
        | JobKind::LocalUninstall
        | JobKind::LocalReboot => Some(5),
        _ => Some(3),
    }
}

/// The catalogue entry a job reports when it fails for an unspecified reason.
///
/// Each job's most likely failure is chosen so the error screen still says
/// something useful when the underlying call gave nothing better.
pub fn default_error_code(job: JobKind) -> &'static str {
    match job {
        JobKind::Create => "PD-1005",
        JobKind::Upgrade => "PD-2002",
        JobKind::Repair => "PD-1007",
        JobKind::VentoyUpdate => "PD-1007",
        JobKind::Restore => "PD-4001",
        JobKind::Customize => "PD-6006",
        JobKind::FetchKernel => "PD-6008",
        JobKind::BuildIso => "PD-3001",
        JobKind::LocalInstall
        | JobKind::LocalUninstall
        | JobKind::LocalUpgrade
        | JobKind::LocalReboot => "PD-5001",
        JobKind::Simulate => "PD-1001",
    }
}

// --- dialogs ----------------------------------------------------------------

/// A confirmation the user has to answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Confirm {
    pub job: JobKind,
    /// Centred headline.
    pub title: String,
    /// Centred body text.
    pub description: String,
    /// The `.dev` capsule: what the job is pointed at.
    pub target: Option<String>,
    /// Red warning strip, when the action loses data.
    pub warning: Option<String>,
    /// Optional "同时更新外部配置" switch.
    pub extra: Option<String>,
    /// Whether that switch starts on.
    pub extra_on: bool,
    /// Seconds left before the button unlocks. `None` means it is live now.
    pub remaining: Option<u32>,
}

impl Confirm {
    /// Height of the button row is fixed; this is what the UI reads to decide
    /// between the grey waiting button and the live one.
    pub fn is_waiting(&self) -> bool {
        self.remaining.is_some_and(|seconds| seconds > 0)
    }

    /// Text under the buttons while the countdown runs.
    pub fn countdown_text(&self) -> String {
        match self.remaining {
            Some(0) => "等待结束，现在可以开始".to_string(),
            Some(seconds) => format!("{seconds} 秒后可以开始"),
            None => String::new(),
        }
    }
}

/// A single-button box. Used for "you have not made a PE yet" and friends.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub title: String,
    pub message: String,
    /// Red icon and red button when true, the information icon otherwise.
    pub is_warning: bool,
}

/// What one option of a multi-way dialog does when it is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Run this job (after its own confirmation).
    Job(JobKind),
    /// Start the simulator with this firmware.
    Simulate(BootMode),
}

/// A dialog that offers a small number of named outcomes.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub title: String,
    pub message: String,
    pub options: Vec<(String, Outcome)>,
}

/// Whatever is on top of the page right now.
#[derive(Debug, Clone, PartialEq)]
pub enum Dialog {
    Confirm(Confirm),
    Notice(Notice),
    Options(Options),
}

// --- screens ----------------------------------------------------------------

/// A job in flight.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub job: JobKind,
    /// 0.0 – 1.0.
    pub percent: f32,
    /// Only the remaining time is shown; the design dropped the byte counters.
    pub remaining: String,
    pub params: Vec<(String, String)>,
}

/// A job that finished well.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    pub job: JobKind,
    pub title: String,
    pub description: String,
    /// Version / certificate capsules.
    pub badges: Vec<String>,
}

/// A job that failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Broken {
    pub job: JobKind,
    pub failure: Failure,
}

/// Which of the four states the workspace is in.
#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    Idle,
    Running(Running),
    Done(Finished),
    Failed(Broken),
}

impl Screen {
    pub fn phase(&self) -> Phase {
        match self {
            Screen::Idle => Phase::Idle,
            Screen::Running(_) => Phase::Running,
            Screen::Done(_) => Phase::Done,
            Screen::Failed(_) => Phase::Failed,
        }
    }

    pub fn job(&self) -> Option<JobKind> {
        match self {
            Screen::Idle => None,
            Screen::Running(r) => Some(r.job),
            Screen::Done(d) => Some(d.job),
            Screen::Failed(f) => Some(f.job),
        }
    }
}

// --- the update tab ---------------------------------------------------------

/// What the small tab above the pinned group offers, if anything.
///
/// The tab is driven by *both* the layout and the two version comparisons; the
/// combinations are pinned by the tests below because three of the five rows
/// would be easy to get subtly wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateTip {
    /// Nothing to offer.
    Hidden,
    /// The kernel on the drive is older than the bundled one.
    Kernel,
    /// The Ventoy component on the drive is older than the bundled one.
    Ventoy,
    /// Both are stale; the tab opens a chooser.
    Both,
}

impl UpdateTip {
    pub fn derive(state: &AppState) -> UpdateTip {
        if !state.prepared {
            return UpdateTip::Hidden;
        }
        let ventoy_drive = state.is_ventoy_drive();
        match (state.kernel_outdated(), state.ventoy_outdated()) {
            (true, true) => UpdateTip::Both,
            (true, false) => UpdateTip::Kernel,
            (false, true) if ventoy_drive => UpdateTip::Ventoy,
            // A stale Ventoy on a *non*-Ventoy drive is not actionable: Ventoy
            // is not what that drive boots from, so offering it would send the
            // user to the wrong tool.
            _ => UpdateTip::Hidden,
        }
    }

    pub fn headline(self) -> &'static str {
        match self {
            UpdateTip::Hidden => "",
            UpdateTip::Kernel | UpdateTip::Both => "可免格升级",
            UpdateTip::Ventoy => "可更新 Ventoy 组件",
        }
    }

    pub fn detail(self, state: &AppState) -> &'static str {
        match self {
            UpdateTip::Hidden => "",
            UpdateTip::Kernel => "PE 内核已更新",
            UpdateTip::Ventoy => "Ventoy 组件有新版本",
            UpdateTip::Both => {
                if state.ventoy_outdated() {
                    "检测到新版本"
                } else {
                    "PE 内核已更新"
                }
            }
        }
    }

    pub fn is_visible(self) -> bool {
        self != UpdateTip::Hidden
    }
}

// --- messages and effects ---------------------------------------------------

/// Everything the interface can ask the session to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    // chrome
    Navigate(Section),
    ToggleSidebarFold,
    Minimize,
    Close,

    // device picker
    RefreshDevices,
    SelectDevice(usize),
    /// The "更换设备" button: clear the choice and rescan.
    ChangeDevice,

    // USB form
    SetCertPlan(CertPlan),
    SetPartitionMode(PartitionMode),
    /// One of the named engines, or `None` for 自动.
    SetEngine(Option<Engine>),
    SetBootType(BootType),
    SetFileSystem(FsType),
    SetUsbLabel(String),

    // ISO form
    SetIsoLabel(String),
    SetIsoOutput(String),
    /// Open the folder that holds the image, from the ISO action bar.
    ///
    /// Choosing a *new* destination is deliberately not a message: that is a
    /// native file dialog, it returns a path, and core does not carry values
    /// that only a user interface can produce. The front end feeds the result
    /// back through `SetIsoOutput`.
    OpenOutputFolder,
    SetIsoCert2023(bool),
    SetIsoWriteChecksum(bool),
    SetChecksum(ChecksumAlgorithm),

    // local mode
    SetLocalMenuName(String),
    SetLocalWait(u32),
    QuerySignature,
    /// Result of the native firmware certificate query.
    ///
    /// Boxed because a report carries strings and a `Vec` and would otherwise
    /// enlarge every message in the enum.
    SignatureReported(Box<crate::signature::Report>),
    OpenExternalConfig,

    // settings
    SetTheme(ThemeMode),
    SetHue(f32),
    SetCornerScale(f32),
    SetShowAllDevices(bool),
    /// The first EFI partition's size, in MiB.
    ///
    /// Clamped by the core rather than by the control that sends it. The number
    /// input cannot leave the range on its own, but the range is the *planner's*
    /// business — see [`crate::partition::clamp_efi_size_mib`] — and a message
    /// is not required to come from the input box.
    SetEfiSize(u32),
    /// Turns one category of 灵动通知 on or off.
    ///
    /// [`ToastKind::General`] has no row of its own, so passing it here changes
    /// nothing. It is not an error: the switch that governs a notice is looked
    /// up from its kind, and this message is only ever the settings page's.
    SetNoticeCategory(ToastKind, bool),
    /// How long a 灵动通知 stays before it folds away.
    SetNoticeTimeout(NoticeTimeout),
    SetLogLevel(LogLevel),
    SetLogLimit(LogLimitMb),
    /// Reveal the directory the log report and the settings file are written to.
    OpenLogFolder,
    OpenOfficialSite,
    OpenIssues,
    OpenBilibili,
    OpenLicense,
    OpenRepository,
    /// The About page's donation button.
    ///
    /// It opens nothing at all while [`crate::brand::DONATE_URL`] is empty, and
    /// that is deliberate rather than an oversight: the offer is made in the
    /// interface and the address is not published yet, so the honest thing for
    /// the message to do is nothing. Filling the constant in is the whole of
    /// what is needed to make the button work — see the note there.
    OpenDonate,

    // jobs
    /// Ask for a job; this opens its confirmation, it does not start it.
    Begin(JobKind),
    /// The primary button of a confirmation dialog.
    Confirmed,
    DismissDialog,
    /// One second passed while a confirmation was counting down.
    ///
    /// **The front end must keep sending these**: the session has no clock, so
    /// `Confirm::remaining` only moves when this arrives, and a dialog that
    /// never receives one stays locked forever. `pandape-maker-gui` arms the timer in
    /// `Boot::watch_countdown` for exactly as long as `Confirm::is_waiting()`.
    CountdownTick,
    /// Choose an option of a multi-way dialog.
    Choose(usize),
    ToggleExtraConfig,

    /// 「保存到内核」: write the 自定义 choices into the kernel image.
    ///
    /// It does not open a confirmation: nothing outside `boot.wim` is touched,
    /// the image can be downloaded again, and the progress screen already says
    /// what is happening.
    Customize,
    /// 自定义页字段编辑（立即写入 `data\custom.json`）。
    EditCustom(crate::custom::Edit),
    /// 还原自定义页默认设置并恢复内置默认注册表。
    ResetCustom,
    /// 把内嵌默认 `.reg` 重新写回 `data\reg`。
    RestoreDefaultReg,
    /// 重扫自定义相关目录（进入自定义页、从目录管理返回时）。
    RefreshCustomFiles,
    /// 制作页切换是否使用自定义内核。
    SetUseCustomKernel(bool),
    /// 选择 `data\wim` 下的某个自定义 wim 并切到自定义版。
    SetCustomKernelName(String),
    /// 勾选一个外置驱动包是否随制作拷入外置 `Drivers` 目录。
    ToggleExternalDriver(String),
    /// 后台自定义内核已生成成功（文件名），自动切为当前制作内核并进入完成页。
    CustomSaved(String),

    // progress reporting, produced by the runner
    Progress { percent: f32, remaining: String },

    // outcomes
    Succeeded,
    Failed { code: &'static str, win32: Option<u32> },

    // result screen
    Retry,
    BackToPage,
    CopyErrorCode,
    RevealSavedLogDir,

    // 本机驱动备份（参考 Dism++ 驱动管理）
    LoadHostDrivers,
    HostDriversLoaded(Result<Vec<crate::driver_backup::HostDriver>, String>),
    ToggleDriverBackupClass(String),
    SelectAllDriverClasses(bool),
    ExportHostDrivers,
    DriverBackupProgress { percent: f32, remaining: String },
    DriverBackupDone(Result<usize, String>),

    DismissToast,
    /// Take up a notice's offer: apply its filter action if it has one, clear
    /// the notice and switch straight to the related Tab (`U 盘制作` for
    /// device/Ventoy, `关于` for Maker). `General` only closes itself.
    AcceptToast,
}

/// Something the front end has to do that is not a state change.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Execute a job to completion, reporting back through `Message::Progress`
    /// and then `Succeeded` / `Failed`.
    Run(JobKind),
    /// Start QEMU against the selected drive, detached.
    Simulate(BootMode),
    /// Open this path — a folder, or a folder with a file selected.
    Reveal(PathBuf),
    OpenUrl(&'static str),
    /// Put this text on the clipboard; the front end reports success with a toast.
    Copy(String),
    /// Persist the preferences file.
    SavePreferences,
    /// Persist the last-run state file.
    SaveState,
    /// Re-read the drive list from Windows.
    Rescan,
    /// Query the machine's UEFI `db` / `dbx` certificate status via Win32 API.
    ///
    /// Handled on a worker thread by the front end; requires administrator
    /// rights and `SeSystemEnvironmentPrivilege` (see [`crate::signature`]).
    QuerySignature,
    /// Move the taskbar button's progress bar. See [`crate::notice`].
    ///
    /// The job runs on a worker thread and the window may well be behind
    /// something else, so the button is the only place the state shows without
    /// the user going looking for it.
    Taskbar(TaskbarState),
    /// Raise a notification outside the window, reporting how a job ended.
    Notify(NativeNotice),
    /// Background thread: read host driver list (`DriverIndexer list`).
    LoadHostDrivers { include_system: bool },
    /// Background thread: export selected curated driver groups to `.7z` packs in `dest_dir`.
    ExportHostDrivers { group_keys: Vec<String>, drivers: Vec<crate::driver_backup::HostDriver>, dest_dir: PathBuf },
    Minimize,
    Close,
}

/// A short-lived message in the window — the *灵动通知*.
///
/// It arrives as a pill over the top of the workspace and, if its kind is one
/// that docks, folds down into the top of the rail when its time is up. Core
/// owns what it says and what it is about; how far along that folding is, and
/// how long is left of the wait, is a clock, and clocks belong to the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub text: String,
    pub is_error: bool,
    /// A button on the message itself, for a notice that has an answer.
    ///
    /// Most notices only report. The one that does not is the newly-arrived
    /// drive: it tells the user a drive exists that the current filter is
    /// hiding, and the only useful thing to do with that sentence is act on it.
    pub action: Option<ToastAction>,
    /// What it is about. Decides which switch governs it, whether it folds into
    /// the rail or closes, and what the folded form says.
    pub kind: ToastKind,
}

/// What the button on a notice does.
///
/// It is a value rather than a closure so that `Toast` stays comparable and
/// `pandape-maker-core` stays free of the front end: the interface turns this into the
/// session message named here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastAction {
    /// Clear the "movable media of a modest size" filter.
    ShowAllDevices,
    /// Open the directory where the last exported log was saved.
    RevealSavedLogDir,
}

impl ToastAction {
    /// The label on the notice's button.
    pub fn label(self) -> &'static str {
        match self {
            ToastAction::ShowAllDevices => "显示所有设备",
            ToastAction::RevealSavedLogDir => "打开目录",
        }
    }

    /// What pressing it means, as a session message.
    pub fn message(self) -> Message {
        match self {
            ToastAction::ShowAllDevices => Message::SetShowAllDevices(true),
            ToastAction::RevealSavedLogDir => Message::RevealSavedLogDir,
        }
    }
}

fn missing_builtin_kernel_notice() -> Notice {
    Notice {
        title: "缺少内置原版内核".to_string(),
        message: "未找到 Bin\\boot\\BOOT\\boot.wim，不允许制作。请先将原版内核放入该目录。".to_string(),
        is_warning: true,
    }
}

fn list_wims_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wim")))
        .filter(|p| {
            !p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
}

// --- the session ------------------------------------------------------------

/// The whole mutable world of the interface.
#[derive(Debug)]
pub struct Session {
    pub store: Store,
    pub prefs: Preferences,
    pub state: AppState,
    pub section: Section,
    pub screen: Screen,
    pub dialog: Option<Dialog>,
    pub toast: Option<Toast>,
    /// Folder of the most recently saved log export, for the toast's click action.
    pub last_saved_log_dir: Option<PathBuf>,
    pub devices: Vec<DriveInfo>,
    /// Index into `devices`, or `None` when nothing is selected.
    pub selected: Option<usize>,
    /// Result of the last signature query on the local-mode entry.
    pub signature: Option<String>,
    /// The drives the previous scan saw, as `(letter, physical disk)`.
    ///
    /// Kept so a scan can tell a drive that has just been plugged in from one
    /// that was already there. The letter and the physical disk rather than the
    /// whole [`DriveInfo`]: a stick whose free space has moved is the same
    /// stick, and a different stick that has taken over the same letter is not.
    seen: Vec<(char, i32)>,
    /// Whether any scan has happened yet.
    ///
    /// The first one is not news — nothing was plugged in while the window was
    /// opening — so it announces no arrivals. It does still offer a drive the
    /// filter is hiding, because that is the one thing about the machine the
    /// window can only ever say once.
    scanned: bool,
    /// The drive the "this one is hidden" offer was last made for.
    ///
    /// Kept so a rescan the user asked for does not repeat a notice they have
    /// already read and decided against; unplugging the drive clears it, so
    /// plugging it back in is worth saying again.
    offered: Option<(char, i32)>,
    /// The update offer last announced, so a scan that finds the same thing
    /// twice says it once. See [`Session::announce_updates`].
    announced: UpdateTip,
    /// 自定义页上的那些选择。
    ///
    /// It lives here rather than in the window because 「保存到内核」 hands the
    /// whole thing to the writer, and a copy in the front end would be a second
    /// answer to "what did the user ask for".
    pub custom: crate::custom::Custom,
    /// `data\reg` 中现有 `.reg` 文件的快照（进入自定义页/编辑时刷新）。
    pub custom_reg_files: Vec<crate::custom::FileItem>,
    /// `data\drivers\builtin` 驱动包快照。
    pub custom_builtin_packs: Vec<crate::custom::FileItem>,
    /// `data\drivers\external` 驱动包快照。
    pub custom_external_packs: Vec<crate::custom::FileItem>,
    /// `data\wim` 下可选的自定义 wim 文件名。
    pub custom_wims: Vec<String>,
    /// 内置原版 `Bin\boot\BOOT\boot.wim` 是否存在（U 盘 / ISO 制作的硬门槛）。
    pub builtin_kernel_present: bool,
    /// 最近一次成功保存到 `data\wim` 的自定义内核文件名。
    pub last_custom_saved: Option<String>,
    /// 本机驱动备份页读取到的驱动列表（默认第三方驱动）。
    pub host_drivers: Vec<crate::driver_backup::HostDriver>,
    pub host_drivers_loading: bool,
    pub host_drivers_error: Option<String>,
    /// 本机驱动备份中被取消勾选的分组 key（`BACKUP_BUCKETS`），默认全选。
    pub backup_unselected_classes: Vec<String>,
    pub driver_backup_running: bool,
    pub driver_backup_percent: f32,
    pub driver_backup_stage: String,
}

/// A drive as the arrival check remembers it.
fn drive_key(drive: &DriveInfo) -> (char, i32) {
    (drive.letter, drive.physical_disk)
}

impl Session {
    /// Loads the two configuration files and probes the drives once.
    pub fn new() -> Self {
        let mut session = Self::from_store(Store::new(crate::paths::store_dir()));
        session.builtin_kernel_present = crate::paths::boot_wim().is_file();
        session.rescan();
        session
    }

    /// A session backed by an explicit directory.
    ///
    /// The drive list is deliberately left empty: probing the machine is a
    /// side effect, and the tests that need a drive list want to state what is
    /// on it rather than discover what happens to be plugged in.
    pub fn with_store(store: Store) -> Self {
        Self::from_store(store)
    }

    fn from_store(store: Store) -> Self {
        // Logs default to `data\log` and that folder exists from startup.
        let _ = crate::paths::ensure_dir(&store.log_dir());
        let mut prefs = store.load_preferences();
        let state = store.load_state();

        // An untouched output path is filled in from the dated scheme, which is
        // why it is not part of `Preferences::default`.
        if prefs.iso_output.trim().is_empty() {
            prefs.iso_output = prefs.default_iso_output();
        }

        let store_dir = store.directory();
        let _ = crate::custom::ensure_reg_dir(store_dir);
        let _ = crate::paths::ensure_dir(&store_dir.join("drivers").join("builtin"));
        let _ = crate::paths::ensure_dir(&store_dir.join("drivers").join("external"));
        let _ = crate::paths::ensure_dir(&store_dir.join("wim"));
        let custom = crate::custom::Custom::load(store_dir);

        let mut session = Self {
            store,
            prefs,
            state,
            section: Section::Home,
            screen: Screen::Idle,
            dialog: None,
            toast: None,
            last_saved_log_dir: None,
            devices: Vec::new(),
            selected: None,
            signature: None,
            seen: Vec::new(),
            scanned: false,
            offered: None,
            announced: UpdateTip::Hidden,
            custom,
            custom_reg_files: Vec::new(),
            custom_builtin_packs: Vec::new(),
            custom_external_packs: Vec::new(),
            custom_wims: Vec::new(),
            builtin_kernel_present: true,
            last_custom_saved: None,
            host_drivers: Vec::new(),
            host_drivers_loading: false,
            host_drivers_error: None,
            backup_unselected_classes: Vec::new(),
            driver_backup_running: false,
            driver_backup_percent: 0.0,
            driver_backup_stage: String::new(),
        };
        session.refresh_custom_snapshot();
        session
    }

    /// Re-reads custom folders from `store` directory from disk.
    pub fn refresh_custom_snapshot(&mut self) {
        let dir = self.store.directory().to_path_buf();
        let _ = std::fs::create_dir_all(dir.join("drivers").join("builtin"));
        let _ = std::fs::create_dir_all(dir.join("drivers").join("external"));
        self.custom_reg_files = crate::custom::scan_reg_files(&dir);
        self.custom_builtin_packs =
            crate::custom::scan_driver_packs(&dir.join("drivers").join("builtin"));
        self.custom_external_packs =
            crate::custom::scan_driver_packs(&dir.join("drivers").join("external"));
        self.custom_wims = list_wims_in(&dir.join("wim"));
    }

    /// 驱动目录是否有快照外的新增/删除/大小变化（供驱动页 1 秒自动识别）。
    pub fn custom_driver_dirs_dirty(&self) -> bool {
        crate::driver_backup::driver_dirs_dirty(
            self.store.directory(),
            &self.custom_builtin_packs,
            &self.custom_external_packs,
        )
    }

    // --- derived view state -------------------------------------------------

    pub fn update_tip(&self) -> UpdateTip {
        UpdateTip::derive(&self.state)
    }

    pub fn selected_device(&self) -> Option<&DriveInfo> {
        self.selected.and_then(|index| self.devices.get(index))
    }

    /// Whether the home page shows the "已完成" card.
    pub fn shows_completed_card(&self) -> bool {
        self.state.prepared
    }

    /// The home banner disappears as soon as a drive has been made once.
    pub fn shows_home_banner(&self) -> bool {
        !self.state.prepared
    }

    /// The greeting line, refreshed by the front end when it likes.
    pub fn greeting(&self) -> String {
        os::greeting_now()
    }

    /// Title of the running screen.
    pub fn running_title(&self) -> &'static str {
        self.screen
            .job()
            .map(JobKind::progress_title)
            .unwrap_or("正在处理")
    }

    /// Where local mode installs, in the `%SystemDrive%\PanDaTech\PE` form the
    /// design shows.
    pub fn local_install_display(&self) -> String {
        format!(r"%SystemDrive%\{}", crate::brand::LOCAL_INSTALL_SUBPATH)
    }

    /// A one-off report or standing risk hint with no category switch of its
    /// own (`ToastKind::General`). 灵动通知 has no master switch, so risk
    /// warnings such as a poor-quality stick are never silenced globally.
    fn notify(&mut self, text: impl Into<String>, is_error: bool) {
        self.raise(ToastKind::General, text, is_error, None);
    }

    /// Puts a 灵动通知 on the window, unless the user has switched that kind
    /// off. 灵动通知 本体常驻显示。
    pub fn raise(
        &mut self,
        kind: ToastKind,
        text: impl Into<String>,
        is_error: bool,
        action: Option<ToastAction>,
    ) {
        if !self.prefs.notice_switch(kind) {
            return;
        }

        self.toast = Some(Toast {
            text: text.into(),
            is_error,
            action,
            kind,
        });
    }

    // --- device list --------------------------------------------------------

    /// Rescans the drives, and says what is new about them.
    ///
    /// The volume list is enumerated once and split two ways: the drives the
    /// picker accepts, and the drives it does not. Enumerating twice would cost
    /// a second round of `DeviceIoControl` calls per volume — the rescan runs
    /// on every plug-in report — for a list this function already holds.
    pub fn rescan(&mut self) {
        let all = device::enumerate();
        let devices = all
            .iter()
            .filter(|drive| drive.accept(self.prefs.show_all_devices))
            .cloned()
            .collect();

        self.adopt_devices(devices);

        // The update offer first, so a drive that has just arrived wins the one
        // notice there is room for: it is the one with an answer on it.
        self.announce_updates();
        self.announce_arrivals(&all);
    }

    /// Says something about the drives that have just turned up.
    ///
    /// Two different things are worth a notice here, and they are not the same
    /// thing:
    ///
    /// * a USB drive that was not in the previous scan. It has just been
    ///   plugged in, and the window is otherwise perfectly silent about it — the
    ///   picker changes, which nobody is looking at.
    /// * a USB drive the filter is hiding, which has no other way of being
    ///   mentioned at all. That one is offered once per drive, so a rescan the
    ///   user asked for does not repeat a sentence they have already read and
    ///   decided against, and unplugging the drive makes it a fresh subject
    ///   again.
    ///
    /// Only USB drives are considered. An internal disk that a rescan has just
    /// noticed is not something anybody plugged in, and the same filter hiding
    /// it is doing the user a favour: the default filter accepts removable
    /// media up to 256 GB precisely so that an internal fixed disk is not put
    /// on a list of things to format.
    fn announce_arrivals(&mut self, all: &[DriveInfo]) {
        let previous = std::mem::take(&mut self.seen);
        let first_scan = !self.scanned;
        self.scanned = true;
        self.seen = all.iter().map(drive_key).collect();

        let usb: Vec<&DriveInfo> = all.iter().filter(|drive| drive.is_usb()).collect();
        let hidden: Vec<&DriveInfo> = usb
            .iter()
            .copied()
            .filter(|drive| !drive.accept(self.prefs.show_all_devices))
            .collect();

        // A drive we offered for that is no longer here stops counting.
        if self
            .offered
            .is_some_and(|key| !usb.iter().any(|drive| drive_key(drive) == key))
        {
            self.offered = None;
        }

        // Hidden first: it is the only case with an answer to offer, so a drive
        // that is both newly arrived *and* hidden should be asked about rather
        // than merely announced.
        let subject = hidden
            .iter()
            .find(|drive| self.offered != Some(drive_key(drive)))
            .map(|drive| (*drive, true))
            .or_else(|| {
                if first_scan {
                    // Nothing has been plugged in yet: everything on this scan
                    // was there before the window opened.
                    return None;
                }
                usb.iter()
                    .find(|drive| !previous.contains(&drive_key(drive)))
                    .map(|drive| (*drive, false))
            });

        let Some((drive, is_hidden)) = subject else {
            return;
        };

        if is_hidden {
            self.offered = Some(drive_key(drive));
        }

        // Two phrasings, because they are two different facts: one is "there is
        // a drive here that your settings are hiding from you", the other is
        // "a drive has just been plugged in".
        //
        // Both are kept to the width of two lines in the notice's body. That
        // body has a fixed height — it is the box the notice shrinks into that
        // decides it, and a surface that changed size as it travelled would
        // pull itself apart on the way — so a sentence that ran to three lines
        // would be drawn outside the notice rather than inside it. The drive's
        // own name is the one part that cannot be shortened here and is allowed
        // to be long; everything around it is trimmed to the least that still
        // says which drive and what about it.
        let text = if is_hidden {
            format!("移动硬盘「{}」被过滤隐藏", drive.display_name())
        } else {
            format!("发现新设备「{}」", drive.display_name())
        };

        self.raise(
            ToastKind::Device,
            text,
            false,
            is_hidden.then_some(ToastAction::ShowAllDevices),
        );
    }

    /// Says something the first time the drive on the desk turns out to need a
    /// Ventoy component update.
    ///
    /// Kernel-only (and combined) kernel offers stay as the standing entry on
    /// the rail and the USB page (`update_tip`) — their separate 灵动通知 and
    /// setting switch were removed by request, as were signature-result toasts.
    fn announce_updates(&mut self) {
        let tip = self.update_tip();
        if tip == self.announced {
            return;
        }

        // Recorded before the switch is consulted: a notice the user switched
        // off has still been *said* as far as this is concerned, so turning the
        // switch back on must not replay a week-old offer.
        self.announced = tip;

        if matches!(tip, UpdateTip::Ventoy | UpdateTip::Both) {
            self.raise(ToastKind::Ventoy, "Ventoy 组件有新版本", false, None);
        }
    }

    /// Replaces the drive list, keeping the current target when it survives.
    ///
    /// A refresh must not move the target under the user, so the drive with
    /// the same letter stays selected whenever it is still present.
    pub fn adopt_devices(&mut self, devices: Vec<DriveInfo>) {
        let previous = self.selected_device().map(|drive| drive.letter);
        self.devices = devices;
        self.selected = match previous {
            Some(letter) => self
                .devices
                .iter()
                .position(|drive| drive.letter == letter)
                .or_else(|| (!self.devices.is_empty()).then_some(0)),
            None => (!self.devices.is_empty()).then_some(0),
        };
    }

    // --- dialogs ------------------------------------------------------------

    /// Builds the confirmation a job needs, or explains why it cannot start.
    pub fn begin(&mut self, job: JobKind) -> Vec<Effect> {
        match self.build_dialog(job) {
            Ok(dialog) => {
                self.dialog = Some(dialog);
                Vec::new()
            }
            Err(notice) => {
                self.dialog = Some(Dialog::Notice(notice));
                Vec::new()
            }
        }
    }

    fn build_dialog(&self, job: JobKind) -> Result<Dialog, Notice> {
        match job {
            JobKind::Simulate => self.simulate_dialog(),
            JobKind::BuildIso => self.iso_confirm(),
            JobKind::VentoyUpdate => self.ventoy_confirm(),
            JobKind::Restore => self.restore_confirm(),
            JobKind::Upgrade => self.upgrade_confirm(),
            JobKind::Repair => Ok(Dialog::Confirm(self.confirm_for(job))),
            JobKind::Create => self.create_confirm(),
            JobKind::LocalInstall => Ok(Dialog::Confirm(self.confirm_for(job))),
            JobKind::LocalUninstall => Ok(Dialog::Confirm(self.confirm_for(job))),
            JobKind::LocalUpgrade => Ok(Dialog::Confirm(self.confirm_for(job))),
            JobKind::LocalReboot => Ok(Dialog::Confirm(self.confirm_for(job))),
            // 自定义 never asks: nothing outside `boot.wim` is touched, and the
            // image can be downloaded again. The arm exists because the match
            // has to be total.
            JobKind::Customize => Ok(Dialog::Confirm(self.confirm_for(job))),
            JobKind::FetchKernel => self.kernel_confirm(),
        }
    }

    /// 下载内核的确认框，或者为什么现在还不能下。
    ///
    /// The two reasons are both things the page cannot fix on its own — no
    /// aria2c, no address — so they open as a notice instead of a button that
    /// would fail the moment it was pressed.
    fn kernel_confirm(&self) -> Result<Dialog, Notice> {
        if let Some(failure) = crate::kernel::blocker() {
            return Err(Notice {
                title: "还不能下载内核".to_string(),
                message: failure
                    .context
                    .detail
                    .unwrap_or_else(|| "暂时无法下载内核".to_string()),
                is_warning: true,
            });
        }
        Ok(Dialog::Confirm(self.confirm_for(JobKind::FetchKernel)))
    }

    /// The generic confirmation: title and description come from the job, and
    /// the target capsule from whatever the job is pointed at.
    fn confirm_for(&self, job: JobKind) -> Confirm {
        let (description, target, warning, extra) = match job {
            JobKind::Create => (
                format!(
                    "将把 {} 制作为 PanDa PE 启动盘，{}\n\
                     数据区卷标为 {}，证书方案为{}。",
                    self.target_text(),
                    match self.prefs.partition_mode {
                        PartitionMode::Single => "整盘一个分区",
                        PartitionMode::Double => "数据区与每个证书链各一个 EFI 分区",
                        PartitionMode::Triple => "UD 隐藏区、数据区与每个证书链各一个 EFI 分区",
                        PartitionMode::Ventoy => "写入 Ventoy 并保留数据区",
                    },
                    self.prefs.usb_label,
                    self.prefs.cert_plan.label()
                ),
                Some(self.target_text()),
                Some("此操作会清空设备上的全部分区与数据。".to_string()),
                None,
            ),
            JobKind::Upgrade => (
                "将把设备上的 PE 内核替换为本程序内置的新版本，\
                 数据区中的个人文件不会受到影响。"
                    .to_string(),
                Some(self.target_text()),
                None,
                Some("同时更新外部配置".to_string()),
            ),
            JobKind::Repair => (
                "将重写设备上的引导文件，用于修复能进入数据区但无法启动的情况。".to_string(),
                Some(self.target_text()),
                None,
                None,
            ),
            JobKind::Restore => (
                "将删除设备上的全部分区，并重新建立一个普通分区。".to_string(),
                Some(self.target_text()),
                Some("此操作会清空设备上的全部分区与数据。".to_string()),
                None,
            ),
            JobKind::LocalInstall => (
                format!(
                    "将在启动菜单中添加“{}”，启动后进入 PanDa PE。\n\
                     安装位置为 {}。",
                    self.prefs.local_menu_name,
                    self.local_install_display()
                ),
                None,
                None,
                None,
            ),
            JobKind::LocalUninstall => (
                format!("将移除启动菜单中的“{}”，并删除安装目录中的文件。", self.prefs.local_menu_name),
                Some(self.local_install_display()),
                Some("卸载后将无法从本机启动 PanDa PE。".to_string()),
                None,
            ),
            JobKind::LocalUpgrade => (
                format!(
                    "将把安装目录中的内核替换为本程序内置的新版本，\
                     启动菜单中的“{}”保持不变。",
                    self.prefs.local_menu_name
                ),
                None,
                None,
                None,
            ),
            JobKind::LocalReboot => (
                format!(
                    "将把“{}”设为下次启动项，并立即重启计算机。\n\
                     重启后将进入 PanDa PE，本次不会再回到当前系统。",
                    self.prefs.local_menu_name
                ),
                Some(format!(
                    "{} 秒后重启",
                    crate::local::REBOOT_DELAY_SECONDS
                )),
                Some("请先保存并关闭其他正在运行的程序。".to_string()),
                None,
            ),
            JobKind::VentoyUpdate => (
                "将使用内置的 Ventoy 组件更新设备上的 Ventoy，\
                 数据区中的 ISO 与个人文件不会受到影响。"
                    .to_string(),
                Some(self.target_text()),
                None,
                None,
            ),
            JobKind::BuildIso => (
                "将按当前参数生成可启动的 ISO 镜像。".to_string(),
                Some(self.prefs.iso_output.clone()),
                None,
                None,
            ),
            JobKind::Simulate => (String::new(), None, None, None),
            JobKind::FetchKernel => (
                format!(
                    "将从在线地址下载内核镜像，存到 {}。\n下载完成后就可以继续自定义。",
                    crate::kernel::target().display()
                ),
                crate::kernel::source(),
                None,
                None,
            ),
            JobKind::Customize => (
                "将以原版 boot.wim 为底本生成新的自定义内核，原版不会被修改。".to_string(),
                Some(crate::paths::custom_wim_path(&self.custom.output_name).display().to_string()),
                None,
                None,
            ),
        };

        Confirm {
            job,
            title: job.confirm_title().to_string(),
            description,
            target,
            warning,
            extra,
            extra_on: false,
            remaining: countdown_seconds(job),
        }
    }

    fn create_confirm(&self) -> Result<Dialog, Notice> {
        if !self.builtin_kernel_present {
            return Err(missing_builtin_kernel_notice());
        }
        if self.selected_device().is_none() {
            return Err(Notice {
                title: "未选择设备".to_string(),
                message: "请先在“目标设备”里选择一个要制作的 U 盘。".to_string(),
                is_warning: true,
            });
        }
        Ok(Dialog::Confirm(self.confirm_for(JobKind::Create)))
    }

    fn restore_confirm(&self) -> Result<Dialog, Notice> {
        if self.selected_device().is_none() {
            return Err(Notice {
                title: "未选择设备".to_string(),
                message: "请先在“目标设备”里选择一个要还原的 U 盘。".to_string(),
                is_warning: true,
            });
        }
        Ok(Dialog::Confirm(self.confirm_for(JobKind::Restore)))
    }

    fn upgrade_confirm(&self) -> Result<Dialog, Notice> {
        if !self.state.prepared {
            return Err(Notice {
                title: "没有可升级的启动盘".to_string(),
                message: "当前没有已制作的 PanDa PE 启动盘，请先使用“开始制作”。".to_string(),
                is_warning: true,
            });
        }
        Ok(Dialog::Confirm(self.confirm_for(JobKind::Upgrade)))
    }

    fn ventoy_confirm(&self) -> Result<Dialog, Notice> {
        let Some(device) = self.selected_device() else {
            return Err(Notice {
                title: "未选择设备".to_string(),
                message: "请先在“目标设备”里选择一个装有 Ventoy 的 U 盘。".to_string(),
                is_warning: true,
            });
        };

        // An update refuses to run when the drive has no Ventoy information on
        // it, so the tool must not be started at all in that case.
        if matches!(
            ventoy::strategy(&self.state.ventoy_bundled),
            ventoy::Strategy::OpenToolWindow
        ) {
            return Ok(Dialog::Notice(Notice {
                title: "内置的 Ventoy 版本过旧".to_string(),
                message: format!(
                    "使用命令行更新 Ventoy 需要 {} 或更高版本，\
                     当前内置的版本为 {}。\n\
                     点击“确定”将打开 Ventoy 自带的窗口，请在其中点击“升级”。",
                    ventoy::MINIMUM_CLI_VERSION,
                    if self.state.ventoy_bundled.is_empty() {
                        "未知"
                    } else {
                        &self.state.ventoy_bundled
                    }
                ),
                is_warning: false,
            }));
        }

        let mut confirm = self.confirm_for(JobKind::VentoyUpdate);
        confirm.target = Some(device.display_name());
        Ok(Dialog::Confirm(confirm))
    }

    fn iso_confirm(&self) -> Result<Dialog, Notice> {
        if !self.builtin_kernel_present {
            return Err(missing_builtin_kernel_notice());
        }
        let output = self.prefs.iso_output.trim();
        if output.is_empty() {
            return Err(Notice {
                title: "未设置输出位置".to_string(),
                message: "请先为生成的镜像选择一个输出位置。".to_string(),
                is_warning: true,
            });
        }
        if !output.to_ascii_lowercase().ends_with(".iso") {
            return Err(Notice {
                title: "输出位置无效".to_string(),
                message: "输出位置需要以 .iso 结尾。".to_string(),
                is_warning: true,
            });
        }
        if PathBuf::from(output).exists() {
            let mut confirm = self.confirm_for(JobKind::BuildIso);
            confirm.warning = Some("输出位置已存在同名文件，生成后将被覆盖。".to_string());
            return Ok(Dialog::Confirm(confirm));
        }
        Ok(Dialog::Confirm(self.confirm_for(JobKind::BuildIso)))
    }

    fn simulate_dialog(&self) -> Result<Dialog, Notice> {
        if !self.state.prepared {
            return Err(Notice {
                title: "没有可模拟的启动盘".to_string(),
                message: "当前没有已制作的 PanDa PE 启动盘，请先使用“开始制作”。".to_string(),
                is_warning: true,
            });
        }
        // An ISO can be simulated just like a drive once it exists. A Ventoy
        // drive has no ISO of its own at this point, so there is nothing to
        // check for it.
        if self.section == Section::Iso
            && !PathBuf::from(&self.prefs.iso_output).exists()
        {
            return Err(Notice {
                title: "尚未生成镜像".to_string(),
                message: "请先点击“生成 ISO”，生成后再进行模拟启动。".to_string(),
                is_warning: true,
            });
        }
        Ok(Dialog::Options(Options {
            title: "模拟启动".to_string(),
            message: "请选择要用哪种方式启动，模拟过程不会写入选中的设备。".to_string(),
            options: BootMode::OFFERED
                .iter()
                .map(|mode| (mode.label().to_string(), Outcome::Simulate(*mode)))
                .collect(),
        }))
    }

    // --- update -------------------------------------------------------------

    /// The click handler for the sidebar update tab.
    pub fn open_update(&mut self) -> Vec<Effect> {
        match self.update_tip() {
            UpdateTip::Hidden => Vec::new(),
            UpdateTip::Kernel => self.begin(JobKind::Upgrade),
            UpdateTip::Ventoy => self.begin(JobKind::VentoyUpdate),
            UpdateTip::Both => {
                self.dialog = Some(Dialog::Options(Options {
                    title: "检测到新版本".to_string(),
                    message: "PE 内核与 Ventoy 组件都有新版本，请选择要更新的内容。"
                        .to_string(),
                    options: vec![
                        ("更新 PE 内核".to_string(), Outcome::Job(JobKind::Upgrade)),
                        (
                            "更新 Ventoy 组件".to_string(),
                            Outcome::Job(JobKind::VentoyUpdate),
                        ),
                    ],
                }));
                Vec::new()
            }
        }
    }

    // --- the update loop ----------------------------------------------------

    pub fn update(&mut self, message: Message) -> Vec<Effect> {
        match message {
            // --- chrome ---------------------------------------------------
            Message::Navigate(section) => {
                self.section = section;
                // Leaving a result screen is how the user gets back to a form.
                if !matches!(self.screen, Screen::Idle | Screen::Running(_)) {
                    self.screen = Screen::Idle;
                }
                // And arriving at the page a folded notice points at answers it.
                //
                // The box that notice folded into is a claim that there is
                // something on that page to look at, and going to look is the
                // only way to take a claim like that back. It has to be done
                // here rather than by the window: the box is drawn from the
                // notice, the notice lives here, and a window that raised an
                // offer it had no way to put down would leave the box standing
                // at the head of the rail for the rest of the session — which
                // makes it worse than useless the second time it appears,
                // because it stops meaning "new".
                //
                // No distinction between a notice that is still on screen and one
                // that has folded into the box: both are the same claim about the
                // same page, and the window draws whichever of the two forms the
                // wait has reached. See `Boot::sync_notice`, which is what turns
                // this into the pill going away or the box closing.
                if self.toast.as_ref().and_then(|toast| toast.kind.docks_to()) == Some(section) {
                    self.toast = None;
                }
                Vec::new()
            }
            Message::ToggleSidebarFold => {
                self.prefs.sidebar_folded = !self.prefs.sidebar_folded;
                vec![Effect::SavePreferences]
            }
            Message::Minimize => vec![Effect::Minimize],
            Message::Close => vec![Effect::Close],

            // --- devices --------------------------------------------------
            Message::RefreshDevices => {
                self.rescan();
                Vec::new()
            }
            Message::SelectDevice(index) => {
                if index < self.devices.len() {
                    self.selected = Some(index);
                }
                Vec::new()
            }
            Message::ChangeDevice => {
                self.rescan();
                vec![Effect::Rescan]
            }

            // --- USB form -------------------------------------------------
            Message::SetCertPlan(plan) => {
                self.prefs.cert_plan = plan;
                vec![Effect::SavePreferences]
            }
            Message::SetPartitionMode(mode) => {
                self.prefs.set_partition_mode(mode);
                vec![Effect::SavePreferences]
            }
            // 自动 is always storable — it is an answer about no engine in
            // particular. A *named* engine is honoured only while this host can
            // still run it: a configuration carried from a newer machine must
            // not leave the settings page pointing at a program this one does
            // not have.
            Message::SetEngine(engine) => {
                let storable = match engine {
                    None => true,
                    Some(engine) => self.prefs.available_engines().contains(&engine),
                };

                if storable {
                    self.prefs.engine = engine;
                    vec![Effect::SavePreferences]
                } else {
                    Vec::new()
                }
            }
            Message::SetBootType(boot) => {
                self.prefs.boot_type = boot;
                vec![Effect::SavePreferences]
            }
            Message::SetFileSystem(fs_type) => {
                self.prefs.set_fs_type(fs_type);
                vec![Effect::SavePreferences]
            }
            Message::SetUsbLabel(label) => {
                self.prefs.usb_label = label;
                Vec::new()
            }

            // --- ISO form -------------------------------------------------
            Message::SetIsoLabel(label) => {
                self.prefs.iso_label = label;
                Vec::new()
            }
            Message::SetIsoOutput(path) => {
                self.prefs.iso_output = path;
                Vec::new()
            }
            Message::OpenOutputFolder => vec![Effect::Reveal(
                PathBuf::from(&self.prefs.iso_output)
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(".")),
            )],
            Message::SetIsoCert2023(on) => {
                self.prefs.iso_cert_2023 = on;
                vec![Effect::SavePreferences]
            }
            Message::SetIsoWriteChecksum(on) => {
                self.prefs.iso_write_checksum = on;
                vec![Effect::SavePreferences]
            }
            Message::SetChecksum(algorithm) => {
                self.prefs.iso_checksum = algorithm;
                vec![Effect::SavePreferences]
            }

            // --- local mode -----------------------------------------------
            Message::SetLocalMenuName(name) => {
                self.prefs.local_menu_name = name;
                Vec::new()
            }
            Message::SetLocalWait(seconds) => {
                self.prefs.local_wait_seconds = seconds.min(300);
                vec![Effect::SavePreferences]
            }
            Message::QuerySignature => vec![Effect::QuerySignature],
            Message::SignatureReported(report) => {
                // The card keeps whatever came back, including the reason it
                // could not be read. Query results live on the local-mode card
                // itself now rather than also popping a toast notification.
                self.signature = Some(report.summary());
                Vec::new()
            }
            Message::OpenExternalConfig => {
                let path = crate::paths::external_config_file();
                vec![Effect::Reveal(path)]
            }

            // --- settings -------------------------------------------------
            Message::SetTheme(mode) => {
                self.prefs.theme = mode;
                vec![Effect::SavePreferences]
            }
            Message::SetHue(hue) => {
                // Normalised here rather than by the control that sends it: the
                // slider cannot leave its range on its own, but the read-out's
                // field can be typed into, and a message is not required to have
                // come from either of them.
                self.prefs.hue = crate::tokens::normalise_hue(hue);
                vec![Effect::SavePreferences]
            }
            Message::SetCornerScale(scale) => {
                self.prefs.corner_scale = scale.clamp(0.5, 1.5);
                vec![Effect::SavePreferences]
            }
            Message::SetShowAllDevices(on) => {
                self.prefs.show_all_devices = on;
                // Widening the filter is the answer the offer was asking for, so
                // the offer goes with it: leaving a question on screen after it
                // has been answered reads as the button not having worked.
                self.toast = None;
                self.rescan();
                vec![Effect::SavePreferences, Effect::Rescan]
            }
            Message::SetEfiSize(size) => {
                self.prefs.efi_size_mib = crate::partition::clamp_efi_size_mib(size);
                vec![Effect::SavePreferences]
            }
            Message::SetNoticeCategory(kind, on) => {
                match kind {
                    ToastKind::Device => self.prefs.notice_device = on,
                    ToastKind::Ventoy => self.prefs.notice_ventoy = on,
                    ToastKind::Maker => self.prefs.notice_maker = on,
                    ToastKind::General => return Vec::new(),
                }
                // The notice being switched off is the one most likely to be on
                // screen right now, so take it down with the switch.
                if !on && self.toast.as_ref().is_some_and(|toast| toast.kind == kind) {
                    self.toast = None;
                }
                vec![Effect::SavePreferences]
            }
            Message::SetNoticeTimeout(timeout) => {
                self.prefs.notice_timeout = timeout;
                vec![Effect::SavePreferences]
            }
            Message::SetLogLevel(level) => {
                self.prefs.log_level = level;
                vec![Effect::SavePreferences]
            }
            Message::SetLogLimit(limit) => {
                self.prefs.log_limit = limit;
                vec![Effect::SavePreferences]
            }
            Message::OpenLogFolder => {
                let dir = self.store.log_dir();
                let _ = crate::paths::ensure_dir(&dir);
                vec![Effect::Reveal(dir)]
            }
            Message::RevealSavedLogDir => {
                let dir = self
                    .last_saved_log_dir
                    .clone()
                    .unwrap_or_else(|| self.store.log_dir());
                let _ = crate::paths::ensure_dir(&dir);
                vec![Effect::Reveal(dir)]
            }
            Message::OpenOfficialSite => vec![Effect::OpenUrl(crate::brand::WEBSITE_URL)],
            Message::OpenIssues => vec![Effect::OpenUrl(crate::brand::ISSUES_URL)],
            Message::OpenBilibili => vec![Effect::OpenUrl(crate::brand::BILIBILI_URL)],
            Message::OpenLicense => vec![Effect::OpenUrl(crate::brand::LICENSE_URL)],
            Message::OpenRepository => vec![Effect::OpenUrl(crate::brand::REPOSITORY_URL)],
            Message::OpenDonate => {
                if crate::brand::DONATE_URL.is_empty() {
                    Vec::new()
                } else {
                    vec![Effect::OpenUrl(crate::brand::DONATE_URL)]
                }
            }

            // --- jobs -----------------------------------------------------
            Message::Begin(job) => self.begin(job),
            Message::Confirmed => self.confirm(),
            Message::DismissDialog => {
                self.dialog = None;
                Vec::new()
            }
            Message::CountdownTick => {
                if let Some(Dialog::Confirm(confirm)) = &mut self.dialog {
                    if let Some(remaining) = &mut confirm.remaining {
                        *remaining = remaining.saturating_sub(1);
                    }
                }
                Vec::new()
            }
            Message::Choose(index) => self.choose(index),
            Message::ToggleExtraConfig => {
                if let Some(Dialog::Confirm(confirm)) = &mut self.dialog {
                    confirm.extra_on = !confirm.extra_on;
                }
                Vec::new()
            }

            // --- progress -------------------------------------------------
            Message::Progress { percent, remaining } => {
                let percent = percent.clamp(0.0, 1.0);
                if let Screen::Running(running) = &mut self.screen {
                    running.percent = percent;
                    running.remaining = remaining;
                }
                // Reported on every step (taskbar progress is always on); core
                // does not know how often the front end wants to repaint a
                // taskbar button, and deciding that is the front end's business.
                vec![Effect::Taskbar(TaskbarState::Running { percent })]
            }
            Message::Succeeded => {
                let job = self.screen.job().unwrap_or(JobKind::Create);
                self.record_success(job);
                let mut effects = self.taskbar_outcome(TaskbarState::Done);
                effects.extend(self.native_notice_effect());
                effects.push(Effect::SaveState);
                effects
            }
            Message::Failed { code, win32 } => {
                let job = self.screen.job().unwrap_or(JobKind::Create);
                self.record_failure(job, code, win32);
                let mut effects = self.taskbar_outcome(TaskbarState::Error);
                effects.extend(self.native_notice_effect());
                effects.push(Effect::SaveState);
                effects
            }

            // --- result screen --------------------------------------------
            Message::Retry => match self.screen.job() {
                Some(job) => {
                    self.screen = Screen::Idle;
                    self.begin(job)
                }
                None => Vec::new(),
            },
            Message::BackToPage => {
                self.screen = Screen::Idle;
                // The outcome has left the screen, so the bar that reported it
                // goes too — otherwise a failure would sit red on the taskbar
                // for the rest of the session, long after the user has moved on.
                vec![Effect::Taskbar(TaskbarState::Clear)]
            }
            Message::CopyErrorCode => match &self.screen {
                Screen::Failed(broken) => {
                    vec![Effect::Copy(broken.failure.clipboard_text())]
                }
                _ => Vec::new(),
            },

            Message::Customize => {
                self.dialog = None;
                let _ = self.custom.save(self.store.directory());
                self.screen = Screen::Running(Running {
                    job: JobKind::Customize,
                    percent: 0.0,
                    remaining: "正在准备…".to_string(),
                    params: self.running_params(JobKind::Customize),
                });
                vec![Effect::Run(JobKind::Customize)]
            }
            Message::EditCustom(edit) => {
                let reload_drivers = matches!(edit, crate::custom::Edit::ToggleBackupIncludeSystem);
                self.custom.apply(edit);
                let _ = self.custom.save(self.store.directory());
                if reload_drivers {
                    self.update(Message::LoadHostDrivers)
                } else {
                    Vec::new()
                }
            }
            Message::ResetCustom => {
                self.custom = crate::custom::Custom::default();
                let _ = self.custom.save(self.store.directory());
                let _ = crate::custom::restore_default_reg(self.store.directory());
                self.refresh_custom_snapshot();
                self.raise(
                    ToastKind::General,
                    "已还原自定义默认设置".to_string(),
                    false,
                    None,
                );
                Vec::new()
            }
            Message::RestoreDefaultReg => {
                let _ = crate::custom::restore_default_reg(self.store.directory());
                self.custom.disabled_regs.clear();
                let _ = self.custom.save(self.store.directory());
                self.refresh_custom_snapshot();
                self.raise(
                    ToastKind::General,
                    "已恢复内置默认注册表文件".to_string(),
                    false,
                    None,
                );
                Vec::new()
            }
            Message::RefreshCustomFiles => {
                self.refresh_custom_snapshot();
                Vec::new()
            }
            Message::SetUseCustomKernel(use_custom) => {
                if use_custom {
                    let named = self
                        .store
                        .directory()
                        .join("wim")
                        .join(crate::paths::sanitize_wim_name(&self.prefs.custom_kernel_name));
                    if !named.is_file() {
                        if let Some(first) = self.custom_wims.first() {
                            self.prefs.custom_kernel_name = first.clone();
                        } else {
                            self.raise(
                                ToastKind::General,
                                "还没有自定义内核，请先在「自定义」页生成".to_string(),
                                true,
                                None,
                            );
                            return Vec::new();
                        }
                    }
                }
                self.prefs.use_custom_kernel = use_custom;
                vec![Effect::SavePreferences]
            }
            Message::SetCustomKernelName(name) => {
                let clean = crate::paths::sanitize_wim_name(&name);
                if !self.store.directory().join("wim").join(&clean).is_file() {
                    return Vec::new();
                }
                self.prefs.custom_kernel_name = clean;
                self.prefs.use_custom_kernel = true;
                vec![Effect::SavePreferences]
            }
            Message::ToggleExternalDriver(pack_name) => {
                let mut off: Vec<String> = self
                    .prefs
                    .external_drivers_off
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                if let Some(pos) = off.iter().position(|x| *x == pack_name) {
                    off.remove(pos);
                } else {
                    off.push(pack_name);
                }
                self.prefs.external_drivers_off = off.join(";");
                vec![Effect::SavePreferences]
            }
            Message::CustomSaved(name) => {
                self.prefs.custom_kernel_name = name.clone();
                self.prefs.use_custom_kernel = true;
                self.custom.output_name = name.clone();
                self.last_custom_saved = Some(name);
                let _ = self.custom.save(self.store.directory());
                self.refresh_custom_snapshot();
                let mut effects = self.update(Message::Succeeded);
                effects.push(Effect::SavePreferences);
                effects
            }

            Message::LoadHostDrivers => {
                if self.host_drivers_loading || self.driver_backup_running {
                    return Vec::new();
                }
                self.host_drivers_loading = true;
                self.host_drivers_error = None;
                vec![Effect::LoadHostDrivers { include_system: self.custom.backup_include_system }]
            }
            Message::HostDriversLoaded(result) => {
                self.host_drivers_loading = false;
                match result {
                    Ok(list) => {
                        self.host_drivers_error = None;
                        self.host_drivers = list;
                    }
                    Err(err) => {
                        self.host_drivers.clear();
                        self.host_drivers_error = Some(err.clone());
                        self.raise(ToastKind::General, format!("读取驱动列表失败：{err}"), true, None);
                    }
                }
                Vec::new()
            }
            Message::ToggleDriverBackupClass(name) => {
                if let Some(pos) = self.backup_unselected_classes.iter().position(|c| c == &name) {
                    self.backup_unselected_classes.remove(pos);
                } else {
                    self.backup_unselected_classes.push(name);
                }
                Vec::new()
            }
            Message::SelectAllDriverClasses(select) => {
                if select {
                    self.backup_unselected_classes.clear();
                } else {
                    self.backup_unselected_classes =
                        crate::driver_backup::backup_groups(&self.host_drivers)
                            .into_iter()
                            .map(|g| g.key)
                            .collect();
                }
                Vec::new()
            }
            Message::ExportHostDrivers => {
                if self.driver_backup_running || self.host_drivers_loading {
                    return Vec::new();
                }
                let group_keys: Vec<String> = crate::driver_backup::backup_groups(&self.host_drivers)
                    .into_iter()
                    .filter(|g| !self.backup_unselected_classes.contains(&g.key))
                    .map(|g| g.key)
                    .collect();
                if group_keys.is_empty() {
                    self.raise(ToastKind::General, "请先勾选要备份的驱动分组".to_string(), true, None);
                    return Vec::new();
                }
                self.driver_backup_running = true;
                self.driver_backup_percent = 0.02;
                self.driver_backup_stage = "正在准备备份驱动…".to_string();
                let dest_dir = self.store.directory().join("drivers").join("builtin");
                vec![Effect::ExportHostDrivers {
                    group_keys,
                    drivers: self.host_drivers.clone(),
                    dest_dir,
                }]
            }
            Message::DriverBackupProgress { percent, remaining } => {
                self.driver_backup_percent = percent.clamp(0.0, 1.0);
                self.driver_backup_stage = remaining;
                vec![Effect::Taskbar(TaskbarState::Running { percent: self.driver_backup_percent })]
            }
            Message::DriverBackupDone(result) => {
                self.driver_backup_running = false;
                match result {
                    Ok(count) => {
                        self.driver_backup_percent = 1.0;
                        self.driver_backup_stage = "完成".to_string();
                        self.refresh_custom_snapshot();
                        self.raise(
                            ToastKind::General,
                            format!("已导出 {count} 个 7z 驱动包到内置目录"),
                            false,
                            None,
                        );
                    }
                    Err(err) => {
                        self.raise(ToastKind::General, format!("驱动备份失败：{err}"), true, None);
                    }
                }
                vec![Effect::Taskbar(TaskbarState::Clear)]
            }

            Message::DismissToast => {
                self.toast = None;
                Vec::new()
            }
            Message::AcceptToast => {
                let kind = self.toast.as_ref().map(|t| t.kind);
                let action = self.toast.as_ref().and_then(|t| t.action);
                let mut effects = Vec::new();
                if let Some(a) = action {
                    effects.extend(self.update(a.message()));
                }
                self.toast = None;
                let target = match kind {
                    Some(ToastKind::Device) | Some(ToastKind::Ventoy) => Some(Section::Usb),
                    Some(ToastKind::Maker) => Some(Section::About),
                    None | Some(ToastKind::General) => None,
                };
                if let Some(sec) = target {
                    effects.extend(self.update(Message::Navigate(sec)));
                }
                effects
            }
        }
    }

    /// Runs the confirmed job and switches to the running screen.
    fn confirm(&mut self) -> Vec<Effect> {
        let Some(Dialog::Confirm(confirm)) = self.dialog.take() else {
            return Vec::new();
        };
        if confirm.is_waiting() {
            // A click that lands before the countdown ends is ignored rather
            // than queued; the button is disabled in the interface anyway.
            self.dialog = Some(Dialog::Confirm(confirm));
            return Vec::new();
        }

        let job = confirm.job;
        let params = self.running_params(job);

        self.screen = Screen::Running(Running {
            job,
            percent: 0.0,
            remaining: "正在准备…".to_string(),
            params,
        });
        vec![Effect::Run(job)]
    }

    fn choose(&mut self, index: usize) -> Vec<Effect> {
        let Some(Dialog::Options(options)) = self.dialog.take() else {
            return Vec::new();
        };
        let Some((_, outcome)) = options.options.get(index) else {
            return Vec::new();
        };
        match *outcome {
            Outcome::Job(job) => self.begin(job),
            Outcome::Simulate(mode) => {
                self.screen = Screen::Idle;
                vec![Effect::Simulate(mode)]
            }
        }
    }

    /// The parameter row shown under the running headline.
    fn running_params(&self, job: JobKind) -> Vec<(String, String)> {
        let mut params = Vec::new();
        match job {
            JobKind::BuildIso => {
                params.push(("ISO 卷标".to_string(), self.prefs.iso_label.clone()));
                params.push((
                    "证书方案".to_string(),
                    if self.prefs.iso_cert_2023 {
                        "2011 + 2023".to_string()
                    } else {
                        "2011".to_string()
                    },
                ));
                if self.prefs.iso_write_checksum {
                    params.push((
                        "校验文件".to_string(),
                        self.prefs.iso_checksum.label().to_string(),
                    ));
                }
                params.push(("输出位置".to_string(), self.prefs.iso_output.clone()));
            }
            JobKind::LocalInstall | JobKind::LocalUninstall | JobKind::LocalUpgrade => {
                params.push(("菜单名称".to_string(), self.prefs.local_menu_name.clone()));
                params.push((
                    "安装位置".to_string(),
                    self.local_install_display(),
                ));
            }
            JobKind::LocalReboot => {
                params.push(("菜单名称".to_string(), self.prefs.local_menu_name.clone()));
                params.push((
                    "重启倒计时".to_string(),
                    format!("{} 秒", crate::local::REBOOT_DELAY_SECONDS),
                ));
            }
            JobKind::Customize => {
                params.push(("底本".to_string(), "内置原版 boot.wim".to_string()));
                params.push(("输出".to_string(), self.custom.clean_output_name()));
            }
            JobKind::Upgrade | JobKind::VentoyUpdate => {
                params.push(("目标设备".to_string(), self.target_text()));
            }
            _ => {
                params.push(("目标设备".to_string(), self.target_text()));
                params.push((
                    "制作模式".to_string(),
                    self.prefs.partition_mode.label().to_string(),
                ));
                params.push((
                    "文件系统".to_string(),
                    self.prefs.effective_fs().label().to_string(),
                ));
                params.push(("U 盘卷标".to_string(), self.prefs.usb_label.clone()));
            }
        }
        params
    }

    /// `金士顿 DTX (E:)`, or a placeholder before a device is chosen.
    fn target_text(&self) -> String {
        match self.selected_device() {
            Some(device) => device.display_name(),
            None => "未选择设备".to_string(),
        }
    }

    fn record_success(&mut self, job: JobKind) {
        self.state.last_job = Some(job);
        self.state.last_job_ok = true;

        let (title, description, badges) = match job {
            JobKind::BuildIso => {
                self.state.last_iso = self.prefs.iso_output.clone();
                (
                    "生成完成".to_string(),
                    format!("镜像已生成到 {}", self.prefs.iso_output),
                    {
                        let mut badges = vec![self.prefs.iso_label.clone()];
                        badges.push(if self.prefs.iso_cert_2023 {
                            "2011 + 2023".to_string()
                        } else {
                            "单证书（2011）".to_string()
                        });
                        badges
                    },
                )
            }
            JobKind::LocalInstall => (
                "安装完成".to_string(),
                format!(
                    "下次启动时可在菜单中选择“{}”。",
                    self.prefs.local_menu_name
                ),
                vec![self.prefs.local_menu_name.clone()],
            ),
            JobKind::LocalUninstall => (
                "卸载完成".to_string(),
                "启动菜单中的 PanDa PE 项已移除。".to_string(),
                Vec::new(),
            ),
            JobKind::LocalUpgrade => (
                "升级完成".to_string(),
                "安装目录中的内核已更新，启动菜单项不变。".to_string(),
                vec![self.state.bundled_kernel.clone()],
            ),
            JobKind::LocalReboot => (
                "即将重启".to_string(),
                format!(
                    "计算机将在 {} 秒后重启并进入 PanDa PE。",
                    crate::local::REBOOT_DELAY_SECONDS
                ),
                Vec::new(),
            ),
            JobKind::VentoyUpdate => (
                "更新完成".to_string(),
                "Ventoy 组件已更新到本程序内置的版本，数据区中的文件未受影响。".to_string(),
                vec![self.state.ventoy_bundled.clone()],
            ),
            JobKind::Customize => {
                let name = self
                    .last_custom_saved
                    .clone()
                    .unwrap_or_else(|| self.custom.clean_output_name());
                (
                    "自定义内核已生成".to_string(),
                    format!("已保存到 data\\wim\\{name}，并设为本次制作使用的内核。"),
                    vec![name],
                )
            }
            JobKind::Restore => (
                "已还原".to_string(),
                "设备已恢复为一个普通分区。".to_string(),
                Vec::new(),
            ),
            JobKind::Upgrade => {
                let badge = self.state.bundled_kernel.clone();
                self.state.prepared_kernel = badge.clone();
                (
                    "升级完成".to_string(),
                    "设备上的 PE 内核已更新，数据区中的文件未受影响。".to_string(),
                    vec![badge],
                )
            }
            _ => {
                let badge = self.state.bundled_kernel.clone();
                self.state.prepared = true;
                self.state.prepared_target = self
                    .selected_device()
                    .map(|drive| drive.letter_text())
                    .unwrap_or_default();
                self.state.prepared_mode = Some(self.prefs.partition_mode);
                self.state.prepared_cert = Some(self.prefs.cert_plan);
                self.state.prepared_boot_plan = Some(BootPlan::Independent);
                self.state.prepared_fs = Some(self.prefs.effective_fs());
                self.state.prepared_kernel = badge.clone();
                (
                    "制作完成".to_string(),
                    format!(
                        "{} 已经可以启动了，可以开始复制文件。",
                        self.target_text()
                    ),
                    {
                        let mut badges = vec![badge];
                        badges.push(self.prefs.cert_plan.badge().to_string());
                        badges.push(self.prefs.effective_fs().label().to_string());
                        badges
                    },
                )
            }
        };

        self.screen = Screen::Done(Finished {
            job,
            title,
            description,
            badges,
        });
    }

    fn record_failure(&mut self, job: JobKind, code: &'static str, win32: Option<u32>) {
        self.state.last_job = Some(job);
        self.state.last_job_ok = false;

        let def = error::require(code);
        let mut failure = Failure::new(def)
            .with_at(os::timestamp())
            .with_detail(format!("作业: {job}"));

        if let Some(value) = win32 {
            failure = failure.with_win32(value);
        }
        let target = match job {
            JobKind::BuildIso => Some(self.prefs.iso_output.clone()),
            JobKind::LocalInstall
            | JobKind::LocalUninstall
            | JobKind::LocalUpgrade
            | JobKind::LocalReboot => Some(self.local_install_display()),
            _ => self.selected_device().map(|drive| drive.display_name()),
        };
        if let Some(target) = target {
            failure = failure.with_target(target);
        }

        self.screen = Screen::Failed(Broken { job, failure });
    }

    /// What the shell should say about the screen that is showing now.
    ///
    /// Read *after* the outcome has been recorded, so it repeats what the
    /// window says rather than second-guessing it: a notification and the
    /// window it belongs to must never disagree about whether a job worked.
    /// Returns `None` for the screens that report nothing, which is everything
    /// that is not an outcome.
    fn outcome_notice(&self) -> Option<NativeNotice> {
        match &self.screen {
            Screen::Done(finished) => Some(NativeNotice {
                title: finished.title.clone(),
                body: finished.description.clone(),
                is_error: false,
            }),
            Screen::Failed(broken) => Some(NativeNotice {
                // The error code rides along because the notification is
                // transient: once it is gone, the code is what lets the user
                // find the entry in the log.
                title: broken.job.failure_title().to_string(),
                body: format!(
                    "{}（{}）",
                    broken.failure.def.title,
                    broken.failure.code()
                ),
                is_error: true,
            }),
            Screen::Idle | Screen::Running(_) => None,
        }
    }

    /// What the shell should be told about the screen that is showing now, as
    /// an effect. System notifications are always on (no setting switch).
    fn native_notice_effect(&self) -> Vec<Effect> {
        self.outcome_notice()
            .map(Effect::Notify)
            .into_iter()
            .collect()
    }

    /// The taskbar effect for an outcome. Taskbar progress is always on.
    fn taskbar_outcome(&self, state: TaskbarState) -> Vec<Effect> {
        vec![Effect::Taskbar(state)]
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

/// Maps a Ventoy action onto the job that carries it out.
pub fn ventoy_job(action: VentoyAction) -> JobKind {
    match action {
        VentoyAction::Upgrade => JobKind::VentoyUpdate,
        VentoyAction::Install => JobKind::Create,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_store(tag: &str) -> Store {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "pandape-session-{tag}-{}-{}",
            std::process::id(),
            os::timestamp_compact()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Store::new(dir)
    }

    fn devices() -> Vec<DriveInfo> {
        vec![
            DriveInfo {
                letter: 'E',
                root: r"E:\".to_string(),
                label: "KINGSTON".to_string(),
                file_system: "FAT32".to_string(),
                model: "金士顿 DTX".to_string(),
                physical_disk: 1,
                total_bytes: 32 * 1024 * 1024 * 1024,
                free_bytes: 28 * 1024 * 1024 * 1024,
                bus: device::BusType::Usb,
                drive_type: 2,
                media: device::MediaType::Unknown,
                disk_bytes: 0,
            },
            DriveInfo {
                letter: 'F',
                root: r"F:\".to_string(),
                label: String::new(),
                file_system: "exFAT".to_string(),
                model: String::new(),
                physical_disk: 2,
                total_bytes: 64 * 1024 * 1024 * 1024,
                free_bytes: 64 * 1024 * 1024 * 1024,
                bus: device::BusType::Usb,
                drive_type: 2,
                media: device::MediaType::Unknown,
                disk_bytes: 0,
            },
        ]
    }

    fn session(tag: &str) -> Session {
        let mut session = Session::with_store(temp_store(tag));
        session.adopt_devices(devices());
        session
    }

    fn confirm_of(session: &Session) -> &Confirm {
        match &session.dialog {
            Some(Dialog::Confirm(confirm)) => confirm,
            other => panic!("expected a confirmation dialog, got {other:?}"),
        }
    }

    // --- countdown ----------------------------------------------------------

    #[test]
    fn the_progress_screen_says_the_same_two_things_whatever_is_running() {
        assert_eq!(crate::model::MAKING_HEADLINE, "正在制作");
        assert_eq!(crate::model::MAKING_NOTE, "请勿拔出设备，也不要关闭程序");
    }

    #[test]
    fn a_destructive_job_counts_down_and_an_update_does_not() {
        assert_eq!(countdown_seconds(JobKind::Create), Some(5));
        assert_eq!(countdown_seconds(JobKind::Restore), Some(5));
        assert_eq!(countdown_seconds(JobKind::Upgrade), Some(3));
        assert_eq!(countdown_seconds(JobKind::VentoyUpdate), None);
        // A restart is not one click away either, while refreshing the kernel
        // is an ordinary in-place change.
        assert_eq!(countdown_seconds(JobKind::LocalReboot), Some(5));
        assert_eq!(countdown_seconds(JobKind::LocalUpgrade), Some(3));
    }

    #[test]
    fn the_reboot_confirmation_warns_before_it_restarts_the_machine() {
        let mut session = session("reboot-confirm");
        session.update(Message::Navigate(Section::Local));
        session.update(Message::Begin(JobKind::LocalReboot));

        let confirm = confirm_of(&session);
        assert_eq!(confirm.job, JobKind::LocalReboot);
        assert!(confirm.is_waiting());

        // The delay is quoted, so the user can see how long they have.
        assert!(
            confirm
                .target
                .as_deref()
                .is_some_and(|text| text.contains('秒')),
            "got {:?}",
            confirm.target
        );
        assert!(
            confirm.warning.is_some(),
            "a restart needs the warning strip"
        );
        assert!(!confirm.description.is_empty());
    }

    #[test]
    fn the_primary_button_stays_locked_until_the_countdown_ends() {
        let mut session = session("countdown");
        session.update(Message::Begin(JobKind::Create));

        assert!(confirm_of(&session).is_waiting());
        assert_eq!(confirm_of(&session).countdown_text(), "5 秒后可以开始");

        // Clicking early changes nothing at all.
        let effects = session.update(Message::Confirmed);
        assert!(effects.is_empty());
        assert!(matches!(session.screen, Screen::Idle));
        assert!(session.dialog.is_some(), "the dialog must stay open");

        for _ in 0..5 {
            session.update(Message::CountdownTick);
        }
        assert!(!confirm_of(&session).is_waiting());
        assert_eq!(confirm_of(&session).countdown_text(), "等待结束，现在可以开始");

        let effects = session.update(Message::Confirmed);
        assert_eq!(effects, vec![Effect::Run(JobKind::Create)]);
        assert!(session.dialog.is_none());
        assert!(matches!(session.screen, Screen::Running(_)));
    }

    #[test]
    fn a_ventoy_update_starts_without_a_countdown() {
        let mut session = session("ventoy-countdown");
        session.state.ventoy_bundled = "1.1.05".to_string();
        session.update(Message::Begin(JobKind::VentoyUpdate));
        assert!(!confirm_of(&session).is_waiting());

        let effects = session.update(Message::Confirmed);
        assert_eq!(effects, vec![Effect::Run(JobKind::VentoyUpdate)]);
    }

    // --- confirmations ------------------------------------------------------

    #[test]
    fn making_a_drive_warns_about_the_data_and_names_the_target() {
        let mut session = session("create");
        session.update(Message::Begin(JobKind::Create));
        let confirm = confirm_of(&session);
        assert_eq!(confirm.title, "开始制作");
        assert_eq!(confirm.target.as_deref(), Some("金士顿 DTX (E:)"));
        assert!(confirm.warning.as_deref().unwrap().contains("清空"));
        assert!(confirm.description.contains("PanDaPE-USB"));
    }

    #[test]
    fn an_upgrade_offers_to_refresh_the_external_configuration() {
        let mut session = session("upgrade");
        session.state.prepared = true;
        session.update(Message::Begin(JobKind::Upgrade));
        let confirm = confirm_of(&session);
        assert_eq!(confirm.extra.as_deref(), Some("同时更新外部配置"));
        assert!(!confirm.extra_on);

        session.update(Message::ToggleExtraConfig);
        assert!(confirm_of(&session).extra_on);
    }

    #[test]
    fn an_upgrade_without_a_prepared_drive_is_refused_before_anything_runs() {
        let mut session = session("upgrade-none");
        session.update(Message::Begin(JobKind::Upgrade));
        match &session.dialog {
            Some(Dialog::Notice(notice)) => {
                assert_eq!(notice.title, "没有可升级的启动盘");
                assert!(notice.is_warning);
            }
            other => panic!("expected a notice, got {other:?}"),
        }
    }

    #[test]
    fn simulating_before_anything_is_made_explains_why() {
        let mut session = session("simulate-none");
        session.update(Message::Begin(JobKind::Simulate));
        match &session.dialog {
            Some(Dialog::Notice(notice)) => assert_eq!(notice.title, "没有可模拟的启动盘"),
            other => panic!("expected a notice, got {other:?}"),
        }
    }

    #[test]
    fn simulating_offers_bios_and_uefi_x64_as_two_options() {
        let mut session = session("simulate");
        session.state.prepared = true;
        session.update(Message::Begin(JobKind::Simulate));
        let Some(Dialog::Options(options)) = &session.dialog else {
            panic!("expected the simulator chooser");
        };
        assert_eq!(options.options.len(), 2);
        assert_eq!(options.options[0].0, "BIOS");
        assert_eq!(options.options[1].0, "UEFI (x64)");

        let effects = session.update(Message::Choose(1));
        assert_eq!(effects, vec![Effect::Simulate(BootMode::Uefi64)]);
        assert!(session.dialog.is_none());
    }

    #[test]
    fn a_missing_device_blocks_the_making_dialogs() {
        let mut session = session("no-device");
        session.devices.clear();
        session.selected = None;
        session.state.prepared = true;

        session.update(Message::Begin(JobKind::Create));
        match &session.dialog {
            Some(Dialog::Notice(notice)) => assert_eq!(notice.title, "未选择设备"),
            other => panic!("expected a notice, got {other:?}"),
        }
    }

    #[test]
    fn the_iso_dialog_refuses_a_blank_or_odd_output_path() {
        let mut session = session("iso-path");
        session.prefs.iso_output = "   ".to_string();
        session.update(Message::Begin(JobKind::BuildIso));
        match &session.dialog {
            Some(Dialog::Notice(notice)) => assert_eq!(notice.title, "未设置输出位置"),
            other => panic!("expected a notice, got {other:?}"),
        }

        session.update(Message::DismissDialog);
        session.prefs.iso_output = r"D:\输出\image.bin".to_string();
        session.update(Message::Begin(JobKind::BuildIso));
        match &session.dialog {
            Some(Dialog::Notice(notice)) => assert_eq!(notice.title, "输出位置无效"),
            other => panic!("expected a notice, got {other:?}"),
        }
    }

    #[test]
    fn the_iso_dialog_warns_before_overwriting_an_existing_image() {
        let dir = temp_store("iso-overwrite");
        let target = dir.directory().join("existing.iso");
        fs::write(&target, b"placeholder").unwrap();

        let mut session = Session::with_store(dir);
        session.prefs.iso_output = target.display().to_string();
        session.update(Message::Begin(JobKind::BuildIso));

        let confirm = confirm_of(&session);
        assert!(confirm.warning.as_deref().unwrap().contains("覆盖"));
    }

    #[test]
    fn the_iso_dialog_passes_an_iso_output_path() {
        let mut session = session("iso-ok");
        session.prefs.iso_output = r"D:\输出\PanDaPE_ISO_20260913-120000.iso".to_string();
        session.update(Message::Begin(JobKind::BuildIso));
        assert_eq!(confirm_of(&session).title, "生成 ISO");
    }

    // --- the update tab -----------------------------------------------------

    fn state_for(mode: PartitionMode, kernel_stale: bool, ventoy_stale: bool) -> AppState {
        let mut state = AppState {
            prepared: true,
            prepared_mode: Some(mode),
            prepared_kernel: if kernel_stale { "0.2.0" } else { "0.3.0" }.to_string(),
            bundled_kernel: "0.3.0".to_string(),
            ..AppState::default()
        };
        if ventoy_stale {
            state.ventoy_installed = "1.0.99".to_string();
            state.ventoy_bundled = "1.1.05".to_string();
        } else {
            state.ventoy_installed = "1.1.05".to_string();
            state.ventoy_bundled = "1.1.05".to_string();
        }
        state
    }

    #[test]
    fn the_update_tab_follows_the_five_documented_combinations() {
        // 1. A partitioned drive with a stale kernel.
        let tip = UpdateTip::derive(&state_for(PartitionMode::Double, true, false));
        assert_eq!(tip, UpdateTip::Kernel);
        assert_eq!(tip.headline(), "可免格升级");
        assert_eq!(tip.detail(&state_for(PartitionMode::Double, true, false)), "PE 内核已更新");

        // 2. A partitioned drive whose only stale component is Ventoy: the tab
        //    stays away, because Ventoy is not what that drive boots from.
        let tip = UpdateTip::derive(&state_for(PartitionMode::Double, false, true));
        assert_eq!(tip, UpdateTip::Hidden);
        assert!(!tip.is_visible());

        // 3. A Ventoy drive with an old Ventoy component.
        let tip = UpdateTip::derive(&state_for(PartitionMode::Ventoy, false, true));
        assert_eq!(tip, UpdateTip::Ventoy);
        assert_eq!(tip.headline(), "可更新 Ventoy 组件");
        assert_eq!(
            tip.detail(&state_for(PartitionMode::Ventoy, false, true)),
            "Ventoy 组件有新版本"
        );

        // 4. A Ventoy drive where both are stale.
        let tip = UpdateTip::derive(&state_for(PartitionMode::Ventoy, true, true));
        assert_eq!(tip, UpdateTip::Both);
        assert_eq!(tip.headline(), "可免格升级");
        assert_eq!(tip.detail(&state_for(PartitionMode::Ventoy, true, true)), "检测到新版本");

        // 5. A Ventoy drive with a stale kernel and a current component.
        let tip = UpdateTip::derive(&state_for(PartitionMode::Ventoy, true, false));
        assert_eq!(tip, UpdateTip::Kernel);
        assert_eq!(
            tip.detail(&state_for(PartitionMode::Ventoy, true, false)),
            "PE 内核已更新"
        );
    }

    #[test]
    fn the_update_tab_stays_hidden_until_something_has_been_made() {
        let state = AppState::default();
        assert_eq!(UpdateTip::derive(&state), UpdateTip::Hidden);
    }

    #[test]
    fn the_tab_opens_a_chooser_when_both_components_are_stale() {
        let mut session = session("tip-both");
        session.state = state_for(PartitionMode::Ventoy, true, true);
        let effects = session.update(Message::Begin(JobKind::Upgrade));
        assert!(effects.is_empty());
        session.update(Message::DismissDialog);

        session.open_update();
        let Some(Dialog::Options(options)) = &session.dialog else {
            panic!("expected a chooser, got {:?}", session.dialog);
        };
        assert_eq!(options.title, "检测到新版本");
        assert_eq!(options.options.len(), 2);

        session.update(Message::Choose(0));
        assert_eq!(confirm_of(&session).job, JobKind::Upgrade);
    }

    // --- form state ---------------------------------------------------------

    #[test]
    fn switching_to_single_partition_keeps_the_remembered_file_system() {
        let mut session = session("fs-memory");
        session.update(Message::SetFileSystem(FsType::Ntfs));
        assert_eq!(session.prefs.effective_fs(), FsType::Ntfs);

        session.update(Message::SetPartitionMode(PartitionMode::Single));
        assert_eq!(session.prefs.effective_fs(), FsType::Fat32);

        session.update(Message::SetPartitionMode(PartitionMode::Double));
        assert_eq!(session.prefs.effective_fs(), FsType::Ntfs);
    }

    #[test]
    fn form_edits_are_persisted() {
        let mut session = session("persist");
        let effects = session.update(Message::SetPartitionMode(PartitionMode::Triple));
        assert_eq!(effects, vec![Effect::SavePreferences]);

        // The label is only committed when the field loses focus, so it is not
        // written on every keystroke.
        let effects = session.update(Message::SetUsbLabel("我的盘".to_string()));
        assert!(effects.is_empty());
        assert_eq!(session.prefs.usb_label, "我的盘");
    }

    #[test]
    fn an_engine_this_host_cannot_run_is_refused_rather_than_stored() {
        let mut session = session("engine");
        let usable = session.prefs.usable_engines();
        assert!(!usable.is_empty(), "the payload always offers one engine");

        // 自动 is what a profile that has never been asked holds, and it
        // resolves to something this host can actually drive.
        assert_eq!(session.prefs.engine, None);
        assert_eq!(
            session.prefs.effective_engine(),
            session.prefs.auto_engine()
        );

        // Something outside the list — a `diskpart` on a system too old for it —
        // must not become the form's answer, or the page would offer a layout
        // the job refuses.
        let unusable = Engine::ALL
            .into_iter()
            .find(|engine| !usable.contains(engine));
        if let Some(engine) = unusable {
            let before = session.prefs.engine;
            assert!(session.update(Message::SetEngine(Some(engine))).is_empty());
            assert_eq!(session.prefs.engine, before);
        }

        let engine = usable[0];
        assert_eq!(
            session.update(Message::SetEngine(Some(engine))),
            vec![Effect::SavePreferences]
        );
        assert_eq!(session.prefs.effective_engine(), engine);

        // And 自动 is always accepted, whatever the host can run.
        assert_eq!(
            session.update(Message::SetEngine(None)),
            vec![Effect::SavePreferences]
        );
        assert_eq!(session.prefs.engine, None);
        assert_eq!(
            session.prefs.effective_engine(),
            session.prefs.auto_engine()
        );
    }

    #[test]
    fn changing_devices_rescans_and_leaves_a_valid_choice() {
        let mut session = session("change-device");
        let effects = session.update(Message::ChangeDevice);
        assert_eq!(effects, vec![Effect::Rescan]);
        // The real list replaces the fixture here, so the only honest thing to
        // assert is that the selection still points at something that exists.
        assert_eq!(session.selected.is_some(), !session.devices.is_empty());
    }

    #[test]
    fn turning_on_every_device_rescans_with_the_new_filter() {
        let mut session = session("show-all");
        let effects = session.update(Message::SetShowAllDevices(true));
        assert_eq!(effects, vec![Effect::SavePreferences, Effect::Rescan]);
        assert!(session.prefs.show_all_devices);
    }

    #[test]
    fn the_corner_scale_is_clamped() {
        let mut session = session("corner");
        session.update(Message::SetCornerScale(9.0));
        assert_eq!(session.prefs.corner_scale, 1.5);
        session.update(Message::SetCornerScale(0.1));
        assert_eq!(session.prefs.corner_scale, 0.5);
    }

    #[test]
    fn the_efi_size_is_clamped_by_the_core_and_not_by_the_slider() {
        // The range is the planner's business, so it is enforced where the
        // planner's crate can see it — a message is not required to come from
        // the control that has a step and two ends.
        let mut session = session("efi-size");

        let effects = session.update(Message::SetEfiSize(300));
        assert_eq!(session.prefs.efi_size_mib, crate::partition::EFI_SIZE_MIN_MIB);
        assert_eq!(effects, vec![Effect::SavePreferences]);

        session.update(Message::SetEfiSize(9_999));
        assert_eq!(session.prefs.efi_size_mib, crate::partition::EFI_SIZE_MAX_MIB);

        session.update(Message::SetEfiSize(4_096));
        assert_eq!(session.prefs.efi_size_mib, 4_096);
    }

    #[test]
    fn the_hue_wraps_around_the_colour_circle() {
        let mut session = session("hue");
        session.update(Message::SetHue(-110.0));
        assert_eq!(session.prefs.hue, 250.0);
    }

    /// The bug the read-out's field was built alongside: the slider's far end
    /// used to hand over 360, and 360 normalises to 0 — so the thumb the user
    /// had just dragged to the right-hand end reappeared at the left one.
    #[test]
    fn the_top_of_the_hue_range_does_not_come_back_as_zero() {
        let mut session = session("hue");

        session.update(Message::SetHue(crate::tokens::HUE_MAX));
        assert_eq!(
            session.prefs.hue,
            crate::tokens::HUE_MAX,
            "the slider's far end wrapped round to the near end"
        );

        // Reached the other way — by typing 360 into the field, which the
        // store still has to have an answer for. It is the same colour as 0° on
        // a closed circle, so that is where it lands.
        session.update(Message::SetHue(360.0));
        assert_eq!(session.prefs.hue, crate::tokens::HUE_MIN);
    }

    // --- running, done and failed ------------------------------------------

    fn running(session: &mut Session, job: JobKind) {
        session.update(Message::Begin(job));
        if let Some(Dialog::Confirm(confirm)) = &mut session.dialog {
            confirm.remaining = Some(0);
        }
        session.update(Message::Confirmed);
    }

    #[test]
    fn a_successful_make_is_remembered_and_the_home_page_changes() {
        let mut session = session("success");
        assert!(session.shows_home_banner());
        assert!(!session.shows_completed_card());

        running(&mut session, JobKind::Create);
        session.update(Message::Progress {
            percent: 0.5,
            remaining: "剩余约 1 分钟".to_string(),
        });
        let effects = session.update(Message::Succeeded);
        // Three things leave the session, in order: the taskbar button fills,
        // the shell is told how it went, and the state is written down. The
        // window may well be behind something else by now, which is the whole
        // reason the first two exist.
        assert_eq!(effects.len(), 3, "got {effects:?}");
        assert_eq!(effects[0], Effect::Taskbar(TaskbarState::Done));
        match &effects[1] {
            Effect::Notify(notice) => {
                assert_eq!(notice.title, "制作完成");
                assert!(!notice.is_error, "a finished job must not look failed");
            }
            other => panic!("expected a notification, got {other:?}"),
        }
        assert_eq!(effects[2], Effect::SaveState);

        match &session.screen {
            Screen::Done(finished) => {
                assert_eq!(finished.title, "制作完成");
                assert!(finished.badges.iter().any(|b| b.contains("单证书")));
            }
            other => panic!("expected the completion screen, got {other:?}"),
        }
        assert!(session.state.prepared);
        assert_eq!(session.state.prepared_target, "E:");
        assert_eq!(session.state.prepared_mode, Some(PartitionMode::Double));
        assert!(!session.shows_home_banner());
        assert!(session.shows_completed_card());
    }

    #[test]
    fn an_upgrade_refreshes_the_kernel_version_without_dropping_the_data() {
        let mut session = session("upgrade-done");
        session.state.prepared = true;
        session.state.prepared_kernel = "0.2.0".to_string();
        session.state.bundled_kernel = "0.3.0".to_string();

        running(&mut session, JobKind::Upgrade);
        session.update(Message::Succeeded);

        assert_eq!(session.state.prepared_kernel, "0.3.0");
        assert!(session.state.prepared, "the drive stays prepared");
        assert_eq!(session.update_tip(), UpdateTip::Hidden, "the offer is gone");
    }

    #[test]
    fn every_job_that_takes_time_can_announce_its_outcome() {
        // The outcomes the interface promises a notification for: making a
        // stick, upgrading one in place, the Ventoy component upgrade, building
        // an image, restoring a drive, and the three local-mode jobs. Each has
        // to produce a message with something in it, in both directions — a
        // notification that says nothing is worse than none at all.
        for job in [
            JobKind::Create,
            JobKind::Upgrade,
            JobKind::VentoyUpdate,
            JobKind::BuildIso,
            JobKind::Restore,
            JobKind::LocalInstall,
            JobKind::LocalUpgrade,
            JobKind::LocalUninstall,
        ] {
            // Two separate sessions, so the second outcome is not read off a
            // machine that already carries the first.
            let mut finished_well = session("notice-ok");
            running(&mut finished_well, job);
            let done = finished_well.update(Message::Succeeded);
            let Effect::Notify(notice) = &done[1] else {
                panic!("{job:?} announced nothing when it finished: {done:?}");
            };
            assert!(!notice.title.is_empty(), "{job:?} finished with no headline");
            assert!(!notice.body.is_empty(), "{job:?} finished with no body");
            assert!(!notice.is_error, "{job:?} finished but was announced as a failure");

            let mut finished_badly = session("notice-err");
            running(&mut finished_badly, job);
            let failed = finished_badly.update(Message::Failed {
                code: "PD-1006",
                win32: None,
            });
            let Effect::Notify(notice) = &failed[1] else {
                panic!("{job:?} announced nothing when it failed: {failed:?}");
            };
            assert!(notice.is_error, "{job:?} failed but was announced as a success");
            assert!(!notice.body.is_empty(), "{job:?} failed with no body");
        }
    }

    #[test]
    fn progress_reaches_the_taskbar_as_well_as_the_window() {
        let mut session = session("progress-bar");
        running(&mut session, JobKind::Create);

        let effects = session.update(Message::Progress {
            percent: 0.42,
            remaining: "剩余约 2 分钟".to_string(),
        });
        assert_eq!(
            effects,
            vec![Effect::Taskbar(TaskbarState::Running { percent: 0.42 })]
        );

        // Both the window and the button are told, and they agree.
        match &session.screen {
            Screen::Running(running) => assert_eq!(running.percent, 0.42),
            other => panic!("expected a running job, got {other:?}"),
        }
    }

    #[test]
    fn a_failure_names_a_catalogue_code_and_keeps_the_state() {
        let mut session = session("failure");
        running(&mut session, JobKind::Create);
        let effects = session.update(Message::Failed {
            code: "PD-1005",
            win32: Some(0x19),
        });
        // A failed job leaves the bar red rather than clearing it, and says so
        // outside the window. The code travels with the message because the
        // notification is transient and the window is not.
        assert_eq!(effects.len(), 3, "got {effects:?}");
        assert_eq!(effects[0], Effect::Taskbar(TaskbarState::Error));
        match &effects[1] {
            Effect::Notify(notice) => {
                assert!(notice.is_error, "a failed job must look failed");
                assert!(notice.body.contains("PD-1005"), "got {}", notice.body);
            }
            other => panic!("expected a notification, got {other:?}"),
        }
        assert_eq!(effects[2], Effect::SaveState);

        match &session.screen {
            Screen::Failed(broken) => {
                assert_eq!(broken.failure.code(), "PD-1005");
                assert_eq!(broken.failure.win32_badge().as_deref(), Some("0x00000019"));
                assert_eq!(
                    broken.failure.context.target.as_deref(),
                    Some("金士顿 DTX (E:)")
                );
            }
            other => panic!("expected the failure screen, got {other:?}"),
        }
        assert!(!session.state.prepared, "a failed make does not mark the drive");
        assert!(!session.state.last_job_ok);
    }

    #[test]
    fn the_failure_screen_can_copy_its_code_and_retry_the_same_job() {
        let mut session = session("retry");
        running(&mut session, JobKind::Create);
        session.update(Message::Failed {
            code: "PD-1006",
            win32: None,
        });

        match session.update(Message::CopyErrorCode).as_slice() {
            [Effect::Copy(text)] => {
                assert!(text.contains("错误码: PD-1006"));
                assert!(text.contains("失败阶段: 格式化"));
            }
            other => panic!("expected a clipboard effect, got {other:?}"),
        }

        let effects = session.update(Message::Retry);
        assert!(effects.is_empty(), "retry reopens the dialog first");
        assert_eq!(confirm_of(&session).job, JobKind::Create);
    }

    #[test]
    fn going_back_from_a_result_screen_returns_to_the_form() {
        let mut session = session("back");
        running(&mut session, JobKind::Create);
        session.update(Message::Failed {
            code: "PD-1007",
            win32: None,
        });
        session.update(Message::BackToPage);
        assert!(matches!(session.screen, Screen::Idle));
        assert_eq!(session.section, Section::Home);
    }

    #[test]
    fn opening_log_folder_reveals_data_log_and_creates_it_on_startup() {
        let mut s = session("open-log-folder");
        let dir = s.store.log_dir();
        assert!(dir.ends_with("log"), "log dir is <data>/log, got {dir:?}");
        assert!(dir.is_dir(), "log dir is created on session start");
        assert_eq!(
            s.update(Message::OpenLogFolder),
            vec![Effect::Reveal(dir.clone())]
        );
        assert!(s.store.log_path().parent() == Some(dir.as_path()));
    }

    #[test]
    fn reveal_saved_log_dir_uses_chosen_save_dir_then_falls_back() {
        let mut s = session("reveal-saved-log");
        assert_eq!(
            s.update(Message::RevealSavedLogDir),
            vec![Effect::Reveal(s.store.log_dir())],
            "falls back to default log dir when nothing exported yet"
        );
        let chosen = s.store.directory().join("picked-out");
        s.last_saved_log_dir = Some(chosen.clone());
        assert_eq!(
            s.update(Message::RevealSavedLogDir),
            vec![Effect::Reveal(chosen)]
        );
    }

    #[test]
    fn every_link_action_opens_the_place_it_names() {
        let mut session = session("links");
        session.prefs.iso_output = r"D:\输出\PanDaPE_ISO_2026.iso".to_string();

        assert_eq!(
            session.update(Message::OpenOfficialSite),
            vec![Effect::OpenUrl(crate::brand::WEBSITE_URL)]
        );
        assert_eq!(
            session.update(Message::OpenIssues),
            vec![Effect::OpenUrl(crate::brand::ISSUES_URL)]
        );
        assert_eq!(
            session.update(Message::OpenBilibili),
            vec![Effect::OpenUrl(crate::brand::BILIBILI_URL)]
        );
        assert_eq!(
            session.update(Message::OpenLicense),
            vec![Effect::OpenUrl(crate::brand::LICENSE_URL)]
        );
        assert_eq!(
            session.update(Message::OpenRepository),
            vec![Effect::OpenUrl(crate::brand::REPOSITORY_URL)]
        );

        // The *folder*, not the image: the user is being shown where the file
        // landed, and an ISO has no shell association to open.
        assert_eq!(
            session.update(Message::OpenOutputFolder),
            vec![Effect::Reveal(PathBuf::from(r"D:\输出"))]
        );
    }

    #[test]
    fn the_donation_button_opens_the_address_or_nothing_at_all() {
        // 赞助 is offered on the About page whether or not there is an address
        // to give, and the one thing that must never happen is a button that
        // opens the shell at an empty string. So the two states are pinned
        // against each other: an address means that address, and no address
        // means no effect at all — which is what the page reads to decide
        // whether the button is pressable.
        let mut session = session("donate");
        let effects = session.update(Message::OpenDonate);

        assert_eq!(
            effects.is_empty(),
            crate::brand::DONATE_URL.is_empty(),
            "an address was published but the button still opens nothing, or the reverse"
        );

        if !effects.is_empty() {
            assert_eq!(effects, vec![Effect::OpenUrl(crate::brand::DONATE_URL)]);
        }
    }

    #[test]
    fn log_folder_button_opens_log_dir_not_config_root() {
        let mut session = session("log-folder");
        let dir = session.store.log_dir();
        assert_eq!(
            session.update(Message::OpenLogFolder),
            vec![Effect::Reveal(dir)]
        );
    }

    #[test]
    fn every_job_reports_somewhere_sensible_when_it_fails_without_detail() {
        for job in [
            JobKind::Create,
            JobKind::Upgrade,
            JobKind::Repair,
            JobKind::VentoyUpdate,
            JobKind::Restore,
            JobKind::BuildIso,
            JobKind::LocalInstall,
            JobKind::LocalUninstall,
            JobKind::LocalUpgrade,
            JobKind::LocalReboot,
            JobKind::Simulate,
        ] {
            let code = default_error_code(job);
            let def = error::require(code);
            assert!(!def.title.is_empty(), "{job} maps to a bare code {code}");
        }
    }

    #[test]
    fn the_running_screen_shows_only_the_remaining_time() {
        let mut session = session("running");
        running(&mut session, JobKind::Create);
        match &session.screen {
            Screen::Running(state) => {
                assert_eq!(state.remaining, "正在准备…");
                assert!(state.params.iter().any(|(key, _)| key == "U 盘卷标"));
                // The design dropped the byte counters, so nothing here may
                // look like one.
                assert!(!state.params.iter().any(|(key, _)| key.contains("已写入")));
            }
            other => panic!("expected the running screen, got {other:?}"),
        }
    }

    #[test]
    fn navigating_away_from_a_page_keeps_the_form_state() {
        let mut session = session("navigate");
        session.update(Message::SetPartitionMode(PartitionMode::Triple));
        session.update(Message::SetBootType(BootType::UsbZip));
        session.update(Message::Navigate(Section::Iso));
        assert_eq!(session.section, Section::Iso);
        session.update(Message::Navigate(Section::Usb));
        assert_eq!(session.prefs.boot_type, BootType::UsbZip);
        assert_eq!(session.prefs.partition_mode, PartitionMode::Triple);
    }

    #[test]
    fn a_session_round_trips_through_its_store() {
        let store = temp_store("round-trip");
        {
            let mut session = Session::with_store(store.clone());
            session.update(Message::SetTheme(ThemeMode::Dark));
            session.update(Message::SetHue(180.0));
            session.store.save_preferences(&session.prefs).unwrap();
        }
        let reloaded = Session::with_store(store);
        assert_eq!(reloaded.prefs.theme, ThemeMode::Dark);
        assert_eq!(reloaded.prefs.hue, 180.0);
    }

    #[test]
    fn the_ventoy_action_maps_onto_the_matching_job() {
        assert_eq!(ventoy_job(VentoyAction::Upgrade), JobKind::VentoyUpdate);
        assert_eq!(ventoy_job(VentoyAction::Install), JobKind::Create);
    }

    // --- what the window notices on its own ----------------------------------

    /// A USB enclosure holding a fixed disk: on the bus, but not `removable`,
    /// so `accept(false)` turns it away and it never reaches the list.
    ///
    /// This is the shape the hidden-drive offer exists for. An ordinary stick —
    /// the `devices()` fixture — is listed by default and needs no invitation.
    fn portable() -> DriveInfo {
        DriveInfo {
            letter: 'G',
            root: r"G:\".to_string(),
            label: "My Passport".to_string(),
            file_system: "NTFS".to_string(),
            model: "西数 My Passport".to_string(),
            physical_disk: 3,
            total_bytes: 2 * 1024 * 1024 * 1024 * 1024,
            free_bytes: 1024 * 1024 * 1024 * 1024,
            bus: device::BusType::Usb,
            drive_type: 3,
            media: device::MediaType::Unknown,
            disk_bytes: 0,
        }
    }

    #[test]
    fn a_hidden_portable_drive_is_offered_once_and_never_nags() {
        let mut session = Session::with_store(temp_store("hidden-drive"));
        let portable = portable();
        assert!(
            !portable.accept(false),
            "the fixture has to be something the default filter hides"
        );
        assert!(
            portable.accept(true),
            "…and something `显示所有设备` would reveal"
        );

        session.announce_arrivals(&[portable.clone()]);
        let toast = session
            .toast
            .as_ref()
            .expect("a hidden drive earns a notice");
        assert_eq!(toast.action, Some(ToastAction::ShowAllDevices));
        assert_eq!(toast.kind, ToastKind::Device);
        assert!(!toast.is_error, "it is an offer, not a failure");
        // The notice has to say which drive, or the answer is a guess.
        assert!(
            toast.text.contains('G') && toast.text.contains("My Passport"),
            "got {}",
            toast.text
        );

        // The same drive on the next scan is not news.
        session.toast = None;
        session.announce_arrivals(&[portable.clone()]);
        assert!(session.toast.is_none(), "the second scan must stay quiet");

        // Unplugging forgets it, so plugging back in is a fresh decision.
        session.announce_arrivals(&[]);
        session.announce_arrivals(&[portable.clone()]);
        assert!(session.toast.is_some(), "a replugged drive is offered again");
    }

    #[test]
    fn a_drive_the_filter_shows_is_announced_without_an_offer() {
        // 显示所有设备 on means nothing is being hidden, so there is no
        // question to ask — but a drive that has just been plugged in is still
        // worth saying, and the sentence carries no button.
        let mut session = Session::with_store(temp_store("no-offer-shown"));
        session.prefs.show_all_devices = true;

        // The first scan is what everything after it is news against.
        session.announce_arrivals(&[]);
        assert!(session.toast.is_none(), "an empty machine says nothing");

        session.announce_arrivals(&[portable()]);
        let toast = session
            .toast
            .as_ref()
            .expect("the arrival is still announced");
        assert_eq!(toast.kind, ToastKind::Device);
        assert!(
            toast.action.is_none(),
            "nothing is hidden, so there is no offer to make"
        );

        // And the other way round: answering an offer takes it off the screen.
        // The rescan that follows may raise something else — this machine's own
        // drives are not part of the fixture — so what is asserted is that the
        // sentence which asked the question is gone.
        session.raise(
            ToastKind::Device,
            "x",
            false,
            Some(ToastAction::ShowAllDevices),
        );
        session.update(Message::SetShowAllDevices(true));
        assert_ne!(
            session.toast.as_ref().map(|toast| toast.text.as_str()),
            Some("x"),
            "the answer takes the question off the screen"
        );
    }

    #[test]
    fn a_stick_the_filter_lists_is_not_offered_on_the_first_scan() {
        // Nothing has been *plugged in* yet — the drive was there before the
        // window opened — and the filter is not hiding it either, so there is
        // nothing to say. A notice here would greet every start-up with a
        // sentence about a drive the user can already see in the picker.
        let mut session = Session::with_store(temp_store("no-offer-stick"));
        let stick = devices()
            .into_iter()
            .next()
            .expect("the fixture has a stick in it");
        assert!(stick.accept(false), "a 32 GB stick is listed by default");

        session.announce_arrivals(&[stick]);
        assert!(session.toast.is_none());
    }

    #[test]
    fn a_stick_plugged_in_later_is_announced_whatever_the_filter_says() {
        // The first scan has to happen before an arrival can be one.
        let mut session = Session::with_store(temp_store("arrival"));
        session.announce_arrivals(&[]);
        assert!(session.toast.is_none(), "an empty machine says nothing");

        let stick = devices()
            .into_iter()
            .next()
            .expect("the fixture has a stick in it");
        session.announce_arrivals(&[stick.clone()]);

        let toast = session.toast.as_ref().expect("a new drive is worth saying");
        assert_eq!(toast.kind, ToastKind::Device);
        assert!(
            toast.action.is_none(),
            "a drive the picker already lists needs no invitation"
        );
        assert!(
            toast.text.contains("金士顿 DTX") && toast.text.contains('E'),
            "got {}",
            toast.text
        );

        // A rescan that finds the same drive again is not a second arrival.
        session.toast = None;
        session.announce_arrivals(&[stick]);
        assert!(session.toast.is_none());
    }

    #[test]
    fn a_drive_that_moves_to_another_physical_disk_counts_as_a_new_one() {
        // Two enclosures can wear the same letter over a session's lifetime.
        // Keyed on the letter alone, the second one would be passed off as the
        // drive that has just been unplugged.
        let mut session = Session::with_store(temp_store("arrival-key"));
        session.announce_arrivals(&[]);

        let mut first = portable();
        first.letter = 'E';
        first.physical_disk = 1;
        session.announce_arrivals(&[first]);
        assert!(session.toast.is_some());

        let mut second = portable();
        second.letter = 'E';
        second.physical_disk = 2;
        session.toast = None;
        session.announce_arrivals(&[second]);
        assert!(
            session.toast.is_some(),
            "a different drive on the same letter has still just arrived"
        );
    }

    #[test]
    fn an_internal_disk_is_never_announced() {
        // A rescan notices internal volumes too, and one of them appearing is
        // not something anybody plugged in.
        let mut session = Session::with_store(temp_store("arrival-internal"));
        session.announce_arrivals(&[]);

        let mut internal = devices()
            .into_iter()
            .next()
            .expect("the fixture has a stick in it");
        internal.bus = device::BusType::Sata;
        session.announce_arrivals(&[internal]);
        assert!(session.toast.is_none());
    }

    #[test]
    fn only_ventoy_updates_raise_a_toast_and_only_once_per_tip() {
        // Kernel-only staleness keeps its standing rail/USB offer but no longer
        // raises a kernel toast (that switch and notification were removed).
        let mut kernel_only = Session::with_store(temp_store("update-kernel-quiet"));
        kernel_only.state = state_for(PartitionMode::Double, true, false);
        assert_eq!(kernel_only.update_tip(), UpdateTip::Kernel);
        kernel_only.announce_updates();
        assert!(kernel_only.toast.is_none());

        // Ventoy staleness is announced once, and not replayed by a second scan.
        let mut session = Session::with_store(temp_store("update-notice"));
        session.state = state_for(PartitionMode::Ventoy, false, true);
        session.announce_updates();
        let toast = session.toast.as_ref().expect("a stale Ventoy component is news");
        assert_eq!(toast.kind, ToastKind::Ventoy);
        assert!(toast.kind.docks(), "an offer folds into the rail");

        session.toast = None;
        session.announce_updates();
        assert!(session.toast.is_none(), "the same offer is not made twice");

        // Up to date, then stale again: worth saying again because the tip left.
        session.state = AppState::default();
        session.announce_updates();
        assert!(session.toast.is_none(), "nothing to offer is not news");

        session.state = state_for(PartitionMode::Ventoy, false, true);
        session.announce_updates();
        assert!(session.toast.is_some());
    }

    #[test]
    fn both_components_stale_reports_ventoy_and_obeys_the_ventoy_switch() {
        let mut session = Session::with_store(temp_store("update-both"));
        session.state = state_for(PartitionMode::Ventoy, true, true);
        assert_eq!(session.update_tip(), UpdateTip::Both);
        session.announce_updates();
        assert_eq!(session.toast.as_ref().map(|t| t.kind), Some(ToastKind::Ventoy));

        let mut off = Session::with_store(temp_store("update-both-off"));
        off.state = state_for(PartitionMode::Ventoy, true, true);
        off.update(Message::SetNoticeCategory(ToastKind::Ventoy, false));
        off.announce_updates();
        assert!(off.toast.is_none());
    }

    // --- the notification switches -------------------------------------------

    #[test]
    fn general_notices_and_the_remaining_categories_always_work_without_a_master() {
        let mut session = Session::with_store(temp_store("no-master"));
        // General (risk warnings / one-off reports) has no switch and always speaks.
        session.raise(ToastKind::General, "x", false, None);
        assert!(session.toast.is_some());
        assert!(session.prefs.notice_switch(ToastKind::General));
        assert!(ToastKind::SWITCHED
            .into_iter()
            .all(|kind| session.prefs.notice_switch(kind)));
    }

    #[test]
    fn each_category_switch_silences_its_own_notices_and_nothing_else() {
        let mut session = Session::with_store(temp_store("categories"));
        session.update(Message::SetNoticeCategory(ToastKind::Device, false));

        session.raise(ToastKind::Device, "x", false, None);
        assert!(session.toast.is_none(), "the device switch is off");

        session.raise(ToastKind::Ventoy, "x", false, None);
        assert!(session.toast.is_some(), "a different category is unaffected");
    }

    #[test]
    fn switching_a_category_off_takes_its_notice_off_the_screen() {
        // The notice being switched off is the one most likely to be on screen:
        // the row is read while the pill it governs is still up.
        let mut session = Session::with_store(temp_store("categories-live"));
        session.raise(ToastKind::Device, "x", false, None);
        assert!(session.toast.is_some());

        session.update(Message::SetNoticeCategory(ToastKind::Device, false));
        assert!(session.toast.is_none());

        // A notice of another kind is left where it is.
        session.raise(ToastKind::General, "x", false, None);
        session.update(Message::SetNoticeCategory(ToastKind::Device, true));
        assert!(session.toast.is_some());
    }

    #[test]
    fn going_to_the_page_a_notice_points_at_answers_it() {
        // The box the notice folds into means "there is something on this page",
        // and going there is the only thing that can mean "seen". Without this
        // the box would stand at the head of the rail for the rest of the session
        // and be worth nothing the second time it was drawn.
        let mut session = Session::with_store(temp_store("answer-by-going"));

        session.raise(ToastKind::Device, "x", false, None);
        let docked = session
            .toast
            .as_ref()
            .and_then(|toast| toast.kind.docks_to())
            .expect("a device arrival points at a row");
        assert_eq!(docked, Section::Usb);

        // Any other page leaves it where it is, so the notice survives the trip
        // through the window on the way to the one that answers it.
        session.update(Message::Navigate(Section::Iso));
        assert!(session.toast.is_some(), "the wrong page answers nothing");

        session.update(Message::Navigate(docked));
        assert!(
            session.toast.is_none(),
            "arriving at the page the notice is about answers it"
        );
    }

    #[test]
    fn a_notice_that_points_nowhere_survives_every_page() {
        // A kind without a page (`General`) is never answered by navigation —
        // — and a rule written against the page instead of against the notice
        // would take one of these off the screen for arriving at `Section::Usb`,
        // which is not what it is about.
        let mut session = Session::with_store(temp_store("answer-nowhere"));
        for kind in ToastKind::SWITCHED {
            if kind.docks_to().is_some() {
                continue;
            }

            session.raise(kind, "x", false, None);
            assert!(session.toast.is_some(), "{kind:?} was silenced on the way up");

            for section in Section::PRODUCTION.into_iter().chain(Section::PINNED) {
                session.update(Message::Navigate(section));
                assert!(
                    session.toast.is_some(),
                    "{kind:?} was answered by {section:?}, which it is not about"
                );
            }
        }
    }

    #[test]
    fn the_signature_report_updates_the_status_card_without_a_toast() {
        let mut session = Session::with_store(temp_store("signature-kind"));

        session.update(Message::SignatureReported(Box::new(
            crate::signature::Report::problem("test"),
        )));
        assert!(session.signature.is_some(), "the card still gets the summary");
        assert!(session.toast.is_none(), "signature toasts were removed");
    }

    #[test]
    fn every_switched_kind_has_a_label_and_a_hint() {
        // The settings page is built from `SWITCHED`. A blank label or hint
        // would be a row with no name or a switch nobody could decide on.
        for kind in ToastKind::SWITCHED {
            assert!(!kind.switch_label().is_empty(), "{kind:?}");
            assert!(!kind.switch_hint().is_empty(), "{kind:?}");
        }

        // Every remaining switched category folds its standing offer away.
        assert_eq!(
            ToastKind::SWITCHED
                .into_iter()
                .filter(|kind| kind.docks())
                .collect::<Vec<_>>(),
            vec![
                ToastKind::Device,
                ToastKind::Ventoy,
                ToastKind::Maker
            ]
        );
    }

    #[test]
    fn system_notification_and_taskbar_progress_are_always_on() {
        let mut session = session("system-notices");
        running(&mut session, JobKind::Create);

        let effects = session.update(Message::Progress {
            percent: 0.5,
            remaining: String::new(),
        });
        assert!(matches!(effects.as_slice(), [Effect::Taskbar(_)]));

        let effects = session.update(Message::Succeeded);
        assert!(effects.iter().any(|effect| matches!(effect, Effect::Notify(_))));
        assert!(effects.iter().any(|effect| matches!(effect, Effect::Taskbar(_))));
    }

    #[test]
    fn accepting_device_offer_shows_all_and_switches_to_usb_mode() {
        // Filtered drive with a ShowAllDevices action.
        let mut s = session("accept-device-action");
        s.section = Section::Home;
        s.prefs.show_all_devices = false;
        s.toast = Some(Toast {
            text: "移动硬盘被过滤隐藏".to_string(),
            is_error: false,
            action: Some(ToastAction::ShowAllDevices),
            kind: ToastKind::Device,
        });
        s.update(Message::AcceptToast);
        assert!(s.prefs.show_all_devices, "enables show-all-devices");
        assert_eq!(s.section, Section::Usb, "immediately switches to U 盘制作");
        assert!(s.toast.is_none(), "clears the offer once taken");

        // Newly arrived drive without an action button still jumps to U 盘制作.
        let mut s2 = session("accept-device-plain");
        s2.section = Section::Iso;
        s2.toast = Some(Toast {
            text: "发现新设备".to_string(),
            is_error: false,
            action: None,
            kind: ToastKind::Device,
        });
        s2.update(Message::AcceptToast);
        assert_eq!(s2.section, Section::Usb);
        assert!(s2.toast.is_none());
    }

    #[test]
    fn accepting_other_toast_kinds_follows_related_tab_rule() {
        let mut s = session("accept-other-kinds");
        s.section = Section::Home;
        s.raise(ToastKind::Ventoy, "Ventoy 组件有新版本", false, None);
        s.update(Message::AcceptToast);
        assert_eq!(s.section, Section::Usb);
        assert!(s.toast.is_none());

        s.raise(ToastKind::Maker, "本程序有新版本", false, None);
        s.update(Message::AcceptToast);
        assert_eq!(s.section, Section::About);
        assert!(s.toast.is_none());

        s.section = Section::Local;
        s.raise(ToastKind::General, "日志已导出", false, None);
        s.update(Message::AcceptToast);
        assert_eq!(s.section, Section::Local, "General has no related Tab to jump to");
        assert!(s.toast.is_none());
    }

    #[test]
    fn missing_builtin_kernel_blocks_usb_and_iso_make() {
        let mut s = session("missing-builtin-blocks");
        s.builtin_kernel_present = false;
        s.update(Message::Begin(JobKind::Create));
        match s.dialog.take() {
            Some(Dialog::Notice(n)) => assert!(n.title.contains("缺少内置原版内核")),
            other => panic!("expected warning Notice, got {other:?}"),
        }
        assert_eq!(s.screen, Screen::Idle);

        s.prefs.iso_output = "D:\\out\\PanDaPE.iso".to_string();
        s.update(Message::Begin(JobKind::BuildIso));
        assert!(matches!(s.dialog, Some(Dialog::Notice(_))));
        assert_eq!(s.screen, Screen::Idle);
    }

    #[test]
    fn custom_edit_persists_and_kernel_selection_saves_preferences() {
        let mut s = session("custom-persist");
        let dir = s.store.directory().to_path_buf();
        s.update(Message::EditCustom(crate::custom::Edit::ToggleRecycle));
        assert!(!s.custom.recycle);
        let reloaded = Session::with_store(s.store.clone());
        assert!(!reloaded.custom.recycle, "custom.json should persist toggle");

        let effects = s.update(Message::SetUseCustomKernel(true));
        assert!(effects.is_empty(), "no custom wim on disk -> refuses and toasts");
        assert!(s.toast.is_some());

        std::fs::write(dir.join("wim").join("boot_custom.wim"), b"fake-wim").unwrap();
        s.refresh_custom_snapshot();
        assert_eq!(s.custom_wims, vec!["boot_custom.wim".to_string()]);
        let effects = s.update(Message::SetCustomKernelName("boot_custom".into()));
        assert_eq!(effects, vec![Effect::SavePreferences]);
        assert!(s.prefs.use_custom_kernel);
        assert_eq!(s.prefs.custom_kernel_name, "boot_custom.wim");

        let effects = s.update(Message::ToggleExternalDriver("net.7z".into()));
        assert_eq!(effects, vec![Effect::SavePreferences]);
        assert_eq!(s.prefs.external_drivers_off, "net.7z");
    }

    #[test]
    fn custom_saved_selects_new_kernel_without_marking_usb_prepared() {
        let mut s = session("custom-saved-success");
        running(&mut s, JobKind::Customize);
        let effects = s.update(Message::CustomSaved("boot_custom.wim".into()));
        assert!(effects.contains(&Effect::SavePreferences));
        assert!(s.prefs.use_custom_kernel);
        assert_eq!(s.prefs.custom_kernel_name, "boot_custom.wim");
        assert!(!s.state.prepared, "custom kernel build must not mark a USB drive prepared");
        match &s.screen {
            Screen::Done(done) => assert_eq!(done.title, "自定义内核已生成"),
            other => panic!("expected Done screen, got {other:?}"),
        }
    }
}
