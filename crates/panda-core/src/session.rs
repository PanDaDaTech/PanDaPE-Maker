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
    SetBootPlan(BootPlan),
    SetEngine(Engine),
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
    /// What the certificate tool said.
    ///
    /// A message rather than a state change because the answer comes from
    /// `Bin\tools\efi_status.exe`, and only the front end runs processes; this
    /// is where that answer comes back in. Boxed because a report is two
    /// `String`s and a `Vec` and would otherwise set the size of every message
    /// in the enum.
    SignatureReported(Box<crate::signature::Report>),
    OpenExternalConfig,

    // settings
    SetTheme(ThemeMode),
    SetHue(f32),
    SetCornerScale(f32),
    SetSidebarStyle(SidebarStyle),
    SetFoldText(FoldText),
    SetAnimate(bool),
    SetShowAllDevices(bool),
    SetLogLevel(LogLevel),
    SetLogLimit(LogLimitMb),
    /// Reveal the directory the log report and the settings file are written to.
    OpenStoreFolder,
    OpenOfficialSite,
    OpenIssues,
    OpenLicense,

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
    /// never receives one stays locked forever. `panda-app` arms the timer in
    /// `Boot::watch_countdown` for exactly as long as `Confirm::is_waiting()`.
    CountdownTick,
    /// Choose an option of a multi-way dialog.
    Choose(usize),
    ToggleExtraConfig,

    // progress reporting, produced by the runner
    Progress { percent: f32, remaining: String },

    // outcomes
    Succeeded,
    Failed { code: &'static str, win32: Option<u32> },

    // result screen
    Retry,
    BackToPage,
    CopyErrorCode,
    ExportLog,

    DismissToast,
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
    /// Write the log bundle next to the executable.
    ExportLog,
    /// Persist the preferences file.
    SavePreferences,
    /// Persist the last-run state file.
    SaveState,
    /// Re-read the drive list from Windows.
    Rescan,
    /// Ask the bundled certificate tool what this machine's EFI variables hold.
    ///
    /// An effect rather than a state change because the answer comes from a
    /// process, and core does not run processes. The tool needs administrator
    /// rights; see [`crate::signature`] for what it does when it has none.
    QuerySignature,
    /// Move the taskbar button's progress bar. See [`crate::notice`].
    ///
    /// The job runs on a worker thread and the window may well be behind
    /// something else, so the button is the only place the state shows without
    /// the user going looking for it.
    Taskbar(TaskbarState),
    /// Raise a notification outside the window, reporting how a job ended.
    Notify(NativeNotice),
    Minimize,
    Close,
}

/// A short-lived message at the bottom of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub text: String,
    pub is_error: bool,
    /// A button on the message itself, for a notice that has an answer.
    ///
    /// Most toasts only report. The one that does not is the hidden-drive
    /// offer: it tells the user a drive exists that the current filter is
    /// hiding, and the only useful thing to do with that sentence is act on it.
    pub action: Option<ToastAction>,
}

/// What the button on a toast does.
///
/// It is a value rather than a closure so that `Toast` stays comparable and
/// `panda-core` stays free of the front end: the interface turns this into the
/// session message named here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastAction {
    /// Clear the "movable media of a modest size" filter.
    ShowAllDevices,
}

impl ToastAction {
    /// The label on the toast's button.
    pub fn label(self) -> &'static str {
        match self {
            ToastAction::ShowAllDevices => "显示所有设备",
        }
    }

    /// What pressing it means, as a session message.
    pub fn message(self) -> Message {
        match self {
            ToastAction::ShowAllDevices => Message::SetShowAllDevices(true),
        }
    }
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
    pub devices: Vec<DriveInfo>,
    /// Index into `devices`, or `None` when nothing is selected.
    pub selected: Option<usize>,
    /// Result of the last signature query on the local-mode entry.
    pub signature: Option<String>,
    /// The drive letter the "this one is hidden" offer was last made for.
    ///
    /// Kept so a rescan the user asked for does not repeat a notice they have
    /// already read and decided against; unplugging the drive clears it, so
    /// plugging it back in is worth saying again.
    offered: Option<char>,
}

impl Session {
    /// Loads the two configuration files and probes the drives once.
    pub fn new() -> Self {
        let mut session = Self::from_store(Store::new(crate::paths::store_dir()));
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
        let mut prefs = store.load_preferences();
        let state = store.load_state();

        // An untouched output path is filled in from the dated scheme, which is
        // why it is not part of `Preferences::default`.
        if prefs.iso_output.trim().is_empty() {
            prefs.iso_output = prefs.default_iso_output();
        }

        Self {
            store,
            prefs,
            state,
            section: Section::Home,
            screen: Screen::Idle,
            dialog: None,
            toast: None,
            devices: Vec::new(),
            selected: None,
            signature: None,
            offered: None,
        }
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

    fn notify(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            is_error,
            action: None,
        });
    }

    // --- device list --------------------------------------------------------

    /// Rescans the drives, and says so when the filter is hiding one.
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
        self.offer_hidden_drive(&all);
    }

    /// Offers to widen the filter when a drive is being hidden by it.
    ///
    /// The default filter accepts removable media up to 256 GB, so a USB
    /// enclosure — how nearly every 移动硬盘 and USB SSD arrives, and which
    /// reports itself as a fixed disk — is not listed at all. The picker then
    /// says there is no movable device while one is sitting in the port. Saying
    /// so once per drive, with the switch that fixes it on the message itself,
    /// is the difference between a tool that is being careful and a tool that
    /// looks blind.
    ///
    /// Only USB drives are worth mentioning: an internal fixed disk that the
    /// same filter hides is one the user should *not* be pointed at.
    fn offer_hidden_drive(&mut self, all: &[DriveInfo]) {
        if self.prefs.show_all_devices {
            self.offered = None;
            return;
        }

        let Some(drive) = all
            .iter()
            .find(|drive| !drive.accept(false) && drive.is_usb())
        else {
            // Nothing hidden any more, so a later plug-in is a fresh subject.
            self.offered = None;
            return;
        };

        if self.offered == Some(drive.letter) {
            return;
        }

        self.offered = Some(drive.letter);
        self.toast = Some(Toast {
            text: format!(
                "检测到移动硬盘「{}」，当前设置只列出可移动设备",
                drive.display_name()
            ),
            is_error: false,
            action: Some(ToastAction::ShowAllDevices),
        });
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
        }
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
                        PartitionMode::Double => "分为 UD 与数据区两个分区",
                        PartitionMode::Triple => "分为 UD、EFI 与数据区三个分区",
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
            // Changing the certificate plan can take the sharing row away —
            // one chain means one volume, and there is nothing to share with.
            // The stored choice is kept; only what the job uses changes.
            Message::SetBootPlan(plan) => {
                self.prefs.boot_plan = plan;
                vec![Effect::SavePreferences]
            }
            // The engine choice is honoured only while the host can still run
            // it: a configuration carried from a newer machine must not leave
            // the form pointing at a program this one does not have, or the
            // page would offer a layout it cannot build.
            Message::SetEngine(engine) => {
                if self.prefs.available_engines().contains(&engine) {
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
                // could not be read: "证书状态: 需要管理员权限" is a fact about
                // this machine, and the alternative — leaving the line out —
                // would make a refused query look like one that found nothing.
                self.signature = Some(report.summary());

                let is_error = report.needs_admin || report.problem.is_some();
                let message = if report.needs_admin {
                    "查询证书状态需要管理员权限"
                } else if report.problem.is_some() {
                    "未能获取证书状态"
                } else if report.has_revoked() {
                    "证书已被吊销，建议重新制作启动盘"
                } else {
                    "签名状态查询完成"
                };

                self.notify(message, is_error);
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
                self.prefs.hue = hue.rem_euclid(360.0);
                vec![Effect::SavePreferences]
            }
            Message::SetCornerScale(scale) => {
                self.prefs.corner_scale = scale.clamp(0.5, 1.5);
                vec![Effect::SavePreferences]
            }
            Message::SetSidebarStyle(style) => {
                self.prefs.sidebar = style;
                vec![Effect::SavePreferences]
            }
            Message::SetFoldText(fold) => {
                self.prefs.fold_text = fold;
                vec![Effect::SavePreferences]
            }
            Message::SetAnimate(on) => {
                self.prefs.animate = on;
                vec![Effect::SavePreferences]
            }
            Message::SetShowAllDevices(on) => {
                self.prefs.show_all_devices = on;
                self.rescan();
                vec![Effect::SavePreferences, Effect::Rescan]
            }
            Message::SetLogLevel(level) => {
                self.prefs.log_level = level;
                vec![Effect::SavePreferences]
            }
            Message::SetLogLimit(limit) => {
                self.prefs.log_limit = limit;
                vec![Effect::SavePreferences]
            }
            Message::OpenStoreFolder => vec![Effect::Reveal(crate::paths::store_dir())],
            Message::OpenOfficialSite => vec![Effect::OpenUrl(crate::brand::WEBSITE_URL)],
            Message::OpenIssues => vec![Effect::OpenUrl(crate::brand::ISSUES_URL)],
            Message::OpenLicense => vec![Effect::OpenUrl(crate::brand::LICENSE_URL)],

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
                // Reported on every step, because core does not know how often
                // the front end wants to repaint a taskbar button; deciding
                // that is the front end's business.
                vec![Effect::Taskbar(TaskbarState::Running { percent })]
            }
            Message::Succeeded => {
                let job = self.screen.job().unwrap_or(JobKind::Create);
                self.record_success(job);
                let mut effects = vec![Effect::Taskbar(TaskbarState::Done)];
                if let Some(notice) = self.outcome_notice() {
                    effects.push(Effect::Notify(notice));
                }
                effects.push(Effect::SaveState);
                effects
            }
            Message::Failed { code, win32 } => {
                let job = self.screen.job().unwrap_or(JobKind::Create);
                self.record_failure(job, code, win32);
                let mut effects = vec![Effect::Taskbar(TaskbarState::Error)];
                if let Some(notice) = self.outcome_notice() {
                    effects.push(Effect::Notify(notice));
                }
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
            Message::ExportLog => {
                self.notify(
                    format!("已导出 PanDaPE_日志_{}.log", os::timestamp_compact()),
                    false,
                );
                vec![Effect::ExportLog]
            }

            Message::DismissToast => {
                self.toast = None;
                Vec::new()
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
                self.state.prepared_boot_plan = Some(self.prefs.effective_boot_plan());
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
    fn the_sharing_choice_is_kept_but_only_used_when_there_is_something_to_share() {
        let mut session = session("boot-plan");
        session.update(Message::SetPartitionMode(PartitionMode::Double));
        session.update(Message::SetCertPlan(CertPlan::MultiCert));
        assert!(session.prefs.exposes_boot_plan());

        let effects = session.update(Message::SetBootPlan(BootPlan::Shared));
        assert_eq!(effects, vec![Effect::SavePreferences]);
        assert_eq!(session.prefs.effective_boot_plan(), BootPlan::Shared);

        // One chain means one volume: the row goes away and the choice with it,
        // but the stored value is left alone so switching back restores it.
        session.update(Message::SetCertPlan(CertPlan::DefaultPca2011));
        assert!(!session.prefs.exposes_boot_plan());
        assert_eq!(session.prefs.effective_boot_plan(), BootPlan::Independent);
        assert_eq!(session.prefs.boot_plan, BootPlan::Shared);
    }

    #[test]
    fn an_engine_this_host_cannot_run_is_refused_rather_than_stored() {
        let mut session = session("engine");
        let usable = session.prefs.usable_engines();
        assert!(!usable.is_empty(), "the payload always offers one engine");

        // Something outside the list — a `Gdisk32` on a three-partition layout,
        // or a `diskpart` on a system too old for it — must not become the
        // form's answer, or the page would offer a layout the job refuses.
        let unusable = Engine::ALL
            .into_iter()
            .find(|engine| !usable.contains(engine));
        if let Some(engine) = unusable {
            let before = session.prefs.engine;
            assert!(session.update(Message::SetEngine(engine)).is_empty());
            assert_eq!(session.prefs.engine, before);
        }

        let engine = usable[0];
        assert_eq!(
            session.update(Message::SetEngine(engine)),
            vec![Effect::SavePreferences]
        );
        assert_eq!(session.prefs.effective_engine(), engine);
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
    fn the_hue_wraps_around_the_colour_circle() {
        let mut session = session("hue");
        session.update(Message::SetHue(-110.0));
        assert_eq!(session.prefs.hue, 250.0);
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
    fn exporting_the_log_confirms_with_the_file_name() {
        let mut session = session("export");
        let effects = session.update(Message::ExportLog);
        assert_eq!(effects, vec![Effect::ExportLog]);
        let toast = session.toast.expect("a toast is shown");
        assert!(toast.text.starts_with("已导出 PanDaPE_日志_"));
        assert!(!toast.is_error);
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
            session.update(Message::OpenLicense),
            vec![Effect::OpenUrl(crate::brand::LICENSE_URL)]
        );

        // The *folder*, not the image: the user is being shown where the file
        // landed, and an ISO has no shell association to open.
        assert_eq!(
            session.update(Message::OpenOutputFolder),
            vec![Effect::Reveal(PathBuf::from(r"D:\输出"))]
        );
    }

    #[test]
    fn opening_the_store_folder_reveals_where_the_log_went() {
        // The log tab's second button. The store is portable-first, so the path
        // is whatever `store_dir` resolves to on this machine — the assertion
        // is that the message reveals *that* path and nothing else, because a
        // hard-coded `Bin\logs` would send the user to a folder that never
        // receives the report.
        let mut session = session("store-folder");
        assert_eq!(
            session.update(Message::OpenStoreFolder),
            vec![Effect::Reveal(crate::paths::store_dir())]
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

    // --- the hidden-drive offer ---------------------------------------------

    /// A USB enclosure holding a fixed disk: on the bus, but not `removable`,
    /// so `accept(false)` turns it away and it never reaches the list.
    ///
    /// This is the shape the offer exists for. An ordinary stick — the
    /// `devices()` fixture — is listed by default and needs no invitation.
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

        session.offer_hidden_drive(&[portable.clone()]);
        let toast = session
            .toast
            .as_ref()
            .expect("a hidden drive earns a notice");
        assert_eq!(toast.action, Some(ToastAction::ShowAllDevices));
        assert!(!toast.is_error, "it is an offer, not a failure");
        // The notice has to say which drive, or the answer is a guess.
        assert!(
            toast.text.contains('G') && toast.text.contains("My Passport"),
            "got {}",
            toast.text
        );

        // The same drive on the next scan is not news.
        session.toast = None;
        session.offer_hidden_drive(&[portable.clone()]);
        assert!(session.toast.is_none(), "the second scan must stay quiet");

        // Unplugging forgets it, so plugging back in is a fresh decision.
        session.offer_hidden_drive(&[]);
        session.offer_hidden_drive(&[portable.clone()]);
        assert!(session.toast.is_some(), "a replugged drive is offered again");
    }

    #[test]
    fn nothing_is_offered_when_every_device_is_already_shown() {
        let mut session = Session::with_store(temp_store("no-offer-shown"));
        session.update(Message::SetShowAllDevices(true));

        session.offer_hidden_drive(&[portable()]);
        assert!(
            session.toast.is_none(),
            "with 显示所有设备 on, nothing is being hidden"
        );
    }

    #[test]
    fn an_ordinary_stick_is_never_offered() {
        let mut session = Session::with_store(temp_store("no-offer-stick"));
        let stick = devices()
            .into_iter()
            .next()
            .expect("the fixture has a stick in it");
        assert!(stick.accept(false), "a 32 GB stick is listed by default");

        session.offer_hidden_drive(&[stick]);
        assert!(session.toast.is_none());
    }
}
