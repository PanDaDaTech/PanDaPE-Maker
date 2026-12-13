//! Persistent preferences and last-run state.
//!
//! Two files are kept apart on purpose:
//!
//! * `config.json` — what the user chose. Portable first: written next to the
//!   executable when that directory is writable, otherwise under
//!   `%APPDATA%\PanDaPE`.
//! * `state.json` — what the tool last did (which drive was prepared, which
//!   kernel version went onto it). This drives the "已完成" card and the
//!   in-place upgrade offer, so it must never be conflated with preferences.
//!
//! Both are written atomically: a temporary file is fully flushed and then
//! renamed over the target, so an interrupted write cannot leave a truncated
//! configuration behind. `config.bak.json` keeps the previous good copy.

use crate::json::{self, Object, Value};
use crate::model::{
    BootPlan, BootType, CertPlan, ChecksumAlgorithm, Engine, FsType, JobKind, LogLevel,
    LogLimitMb, NoticeTimeout, PartitionMode, SidebarStyle, ThemeMode, ToastKind,
};
use crate::tokens::{DEFAULT_HUE, MAX_CORNER_SCALE};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Everything the settings page can change, plus the form defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Preferences {
    // --- appearance -------------------------------------------------------
    pub theme: ThemeMode,
    pub hue: f32,
    pub corner_scale: f32,

    // --- interface --------------------------------------------------------
    pub sidebar: SidebarStyle,
    /// Whether the rail opens folded.
    ///
    /// Folded means narrower, not nameless: the labels move from beside their
    /// tiles to under them, and the rail gives up width rather than identity.
    /// There is no third form — the `折叠后文本` setting that used to choose
    /// between a labelled and an icon-only rail is gone, and this is the only
    /// folded shape there is.
    pub sidebar_folded: bool,
    pub animate: bool,

    // --- devices ----------------------------------------------------------
    /// When off, only removable devices up to 256 GB are listed.
    pub show_all_devices: bool,
    /// Size of the drive's first EFI partition, in MiB.
    ///
    /// Ships at [`crate::partition::EFI_SIZE_MIB`], which is the floor the
    /// interface enforces rather than a preference: the boot manager, the store,
    /// the fonts and a full copy of `boot.wim` go on that volume, and a volume
    /// that turns out to be too small cannot be grown later without remaking the
    /// drive. Anything up to [`crate::partition::EFI_SIZE_MAX_MIB`] is honoured.
    ///
    /// Only the *first* volume follows this. Later volumes on a shared-kernel
    /// drive hold the store and nothing else, and their fixed 64 MiB is how an
    /// upgrade recognises such a drive — see
    /// [`crate::partition::SHARED_EFI_SIZE_MIB`].
    pub efi_size_mib: u32,

    // --- notifications ----------------------------------------------------
    /// Whether the shell raises a notification of its own when a job ends.
    ///
    /// The job takes minutes and the window is not in front for all of them, so
    /// this is the only way the outcome reaches a user who has switched to
    /// something else. Off is for people who would rather come back and look.
    pub native_notices: bool,
    /// Whether the taskbar button carries a progress bar while a job runs.
    pub taskbar_progress: bool,
    /// Whether the in-window 灵动通知 are shown at all.
    ///
    /// The per-category switches below are only consulted while this is on: it
    /// is the one switch that means "do not interrupt me", and leaving five
    /// narrower ones to be turned off one at a time would be a strange way to
    /// say it.
    pub island_notices: bool,
    /// A USB drive has just been plugged in.
    pub notice_device: bool,
    /// The kernel on the prepared drive is older than the bundled one.
    pub notice_kernel: bool,
    /// The Ventoy component on the drive is older than the bundled one.
    pub notice_ventoy: bool,
    /// The maker itself has a newer version. See `ToastKind::Maker`: nothing
    /// produces this notice yet, and the switch is here so the row exists when
    /// something does.
    pub notice_maker: bool,
    /// What the certificate tool said after a signature query.
    pub notice_signature: bool,
    /// How long a 灵动通知 stays before it folds away.
    pub notice_timeout: NoticeTimeout,

    // --- logging ----------------------------------------------------------
    pub log_level: LogLevel,
    pub log_limit: LogLimitMb,

    // --- USB page defaults ------------------------------------------------
    pub cert_plan: CertPlan,
    pub partition_mode: PartitionMode,
    pub boot_type: BootType,
    /// Which program does the partitioning, or `None` for 自动.
    ///
    /// `None` is the shipped default and means "whichever engine this host can
    /// drive", answered by [`Preferences::auto_engine`] against the running
    /// Windows and the payload. It is deliberately an `Option` rather than a
    /// fourth `Engine` variant: nothing in the partitioning code should ever
    /// have to ask what 自动 means, and an `Option` makes that impossible to
    /// forget — every job reads [`Preferences::effective_engine`], which cannot
    /// return `None`.
    pub engine: Option<Engine>,
    /// Whether each EFI volume carries its own copy of the kernel or shares
    /// the first one. Only meaningful where there is more than one volume.
    pub boot_plan: BootPlan,
    pub fs_type: FsType,
    /// Remembers the file system chosen for the two- and three-partition
    /// layouts, so switching to single-partition and back does not lose it.
    pub fs_memory: FsType,
    pub usb_label: String,

    // --- ISO page defaults ------------------------------------------------
    pub iso_label: String,
    pub iso_output: String,
    pub iso_cert_2023: bool,
    pub iso_write_checksum: bool,
    pub iso_checksum: ChecksumAlgorithm,

    // --- local mode -------------------------------------------------------
    pub local_menu_name: String,
    pub local_wait_seconds: u32,

    // --- window -----------------------------------------------------------
    pub window_width: f32,
    pub window_height: f32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Auto,
            hue: DEFAULT_HUE,
            corner_scale: 1.0,

            sidebar: SidebarStyle::Card,
            // The approved design opens with the rail already folded.
            sidebar_folded: true,
            animate: true,

            show_all_devices: false,
            efi_size_mib: crate::partition::EFI_SIZE_MIB,

            // Everything speaks until the user says otherwise: a notification
            // that has to be switched on is one nobody ever sees, and the
            // window's own notices are the only place a device that just
            // arrived is ever mentioned.
            native_notices: true,
            taskbar_progress: true,
            island_notices: true,
            notice_device: true,
            notice_kernel: true,
            notice_ventoy: true,
            notice_maker: true,
            notice_signature: true,
            // The design's ten seconds: long enough to read a sentence and
            // decide, short enough that it is gone before it is in the way.
            notice_timeout: NoticeTimeout::TenSeconds,

            log_level: LogLevel::Info,
            log_limit: LogLimitMb::Mb10,

            cert_plan: CertPlan::DefaultPca2011,
            partition_mode: PartitionMode::Double,
            boot_type: BootType::UsbHdd,
            // 自动, which is the default the brief asks for: a first run has no
            // opinion to hold, and the tool that works here is exactly what
            // `auto_engine` answers. A named engine is only ever stored once
            // somebody has picked one.
            engine: None,
            boot_plan: BootPlan::Independent,
            fs_type: FsType::Fat32,
            fs_memory: FsType::Ntfs,
            usb_label: crate::brand::DEFAULT_USB_LABEL.to_string(),

            iso_label: crate::brand::DEFAULT_ISO_LABEL.to_string(),
            iso_output: String::new(),
            iso_cert_2023: false,
            iso_write_checksum: true,
            iso_checksum: ChecksumAlgorithm::Sha256,

            local_menu_name: crate::brand::DEFAULT_LOCAL_MENU_NAME.to_string(),
            local_wait_seconds: 5,

            window_width: crate::tokens::metrics::WINDOW_W,
            window_height: crate::tokens::metrics::WINDOW_H,
        }
    }
}

impl Preferences {
    /// The file system actually used for the current partition mode.
    ///
    /// The design pins a single-partition drive to FAT32 because the firmware
    /// only reads that file system for the boot path, and Ventoy manages its own
    /// layout. The other two modes use whatever the user picked.
    pub fn effective_fs(&self) -> FsType {
        match self.partition_mode {
            PartitionMode::Single => FsType::Fat32,
            PartitionMode::Ventoy => FsType::ExFat,
            PartitionMode::Double | PartitionMode::Triple => self.fs_type,
        }
    }

    /// Whether the file-system row is offered at all.
    pub fn exposes_file_system(&self) -> bool {
        !self.partition_mode.uses_internal_layout()
    }

    /// Whether the boot-type row is offered at all.
    pub fn exposes_boot_type(&self) -> bool {
        self.partition_mode.exposes_boot_mode()
    }

    /// The engines this host can actually drive, in preference order.
    ///
    /// Two things decide it: whether the system is new enough for `diskpart`'s
    /// `shrink`, and whether the payload ships the program at all. A host can
    /// qualify on version and still have no `diskpart` — a stripped-down PE
    /// image, for instance — so both are checked.
    pub fn available_engines(&self) -> Vec<Engine> {
        let tools = crate::partition::ToolPaths::bundled();
        Engine::available_on(crate::os::detect())
            .into_iter()
            .filter(|engine| engine.is_present(&tools))
            .collect()
    }

    /// The engine 自动 means on this machine.
    ///
    /// The first of [`Preferences::usable_engines`], which is
    /// [`Engine::available_on`]'s own preference order: the version of Windows
    /// decides which engines *could* run, `is_present` decides which of those
    /// are actually here, and the layout on screen decides which of those can
    /// build it. `Diskoa` is the fallback for a host with nothing usable at all
    /// — an incomplete payload — because it is the one engine that needs
    /// nothing from Windows.
    pub fn auto_engine(&self) -> Engine {
        self.usable_engines()
            .first()
            .copied()
            .unwrap_or(Engine::Diskoa)
    }

    /// The engine a job will actually run.
    ///
    /// The stored choice is honoured whenever it is still offerable, so a
    /// configuration carried from another machine never silently changes
    /// engine; 自动 — and a stored engine this host can no longer run — resolve
    /// to [`Preferences::auto_engine`].
    pub fn effective_engine(&self) -> Engine {
        match self.engine {
            Some(chosen) if self.usable_engines().contains(&chosen) => chosen,
            _ => self.auto_engine(),
        }
    }

    /// The engines the settings page offers by name, after 自动.
    ///
    /// Broader than [`Preferences::usable_engines`] by exactly one condition:
    /// the layout. The settings row is not about the layout on screen — it is
    /// about this machine, which is why it lists every engine the host could
    /// drive — and a choice this list allows but the current layout cannot use
    /// is simply not honoured while that layout is up. The row's hint says which
    /// engine that leaves, so the difference is never a silent one.
    pub fn engine_choices(&self) -> Vec<Engine> {
        self.available_engines()
    }

    /// The engines worth offering for the layout on screen.
    ///
    /// Same list as [`Preferences::available_engines`], less the ones that
    /// cannot build this particular layout.
    pub fn usable_engines(&self) -> Vec<Engine> {
        self.available_engines()
            .into_iter()
            .filter(|engine| engine.supports(self.partition_mode))
            .collect()
    }

    /// Whether the kernel-sharing row is offered at all.
    ///
    /// It only means something when there is a second EFI volume to leave the
    /// kernel off: one certificate, or a layout whose boot files live inside
    /// the data partition, makes the question moot.
    ///
    /// Two system tools have to be there as well. Sharing works by rewriting
    /// the second volume's store, and a store names its kernel by volume —
    /// `ramdisk=[C:]\efi\boot\boot.wim` — which `bcdedit` can only be told
    /// through a drive letter that `diskpart` lends it. A host without either
    /// gets the independent plan, which asks nothing of the host beyond the
    /// payload, rather than an option that fails halfway through making a
    /// drive. The reference writer checks for `bcdedit` in exactly the same
    /// place, for exactly this reason.
    pub fn exposes_boot_plan(&self) -> bool {
        if !self.partition_mode.has_efi_volume() || self.cert_plan.chains().len() < 2 {
            return false;
        }
        crate::paths::find_system_tool(crate::paths::diskpart_executable()).is_some()
            && crate::paths::find_system_tool(crate::paths::bcdedit_executable()).is_some()
    }

    /// The sharing plan a job will actually use.
    pub fn effective_boot_plan(&self) -> BootPlan {
        if self.exposes_boot_plan() {
            self.boot_plan
        } else {
            BootPlan::Independent
        }
    }

    /// Whether a kind of 灵动通知 is allowed to speak.
    ///
    /// The master switch is checked here rather than at each call site, because
    /// it means "do not interrupt me": leaving five narrower switches to be
    /// turned off one at a time would be a strange way to say it. The
    /// categories with no switch of their own — the one-off reports — are
    /// governed by the master switch alone, which is what it is for.
    pub fn notice_enabled(&self, kind: ToastKind) -> bool {
        self.island_notices && self.notice_switch(kind)
    }

    /// One category's own switch, with the master switch left out of it.
    ///
    /// The settings page reads this rather than [`Preferences::notice_enabled`],
    /// and the difference is the whole reason it exists: a switch that answers
    /// with the master switch folded in jumps straight back the instant it is
    /// pressed while the master is off, which reads as a control that does not
    /// work. What the user set is what the switch shows; what the master switch
    /// then does about it is the master switch's business.
    ///
    /// `General` has no switch of its own and never reaches that page, so it
    /// answers `true` — the same answer [`Preferences::notice_enabled`] gives.
    pub fn notice_switch(&self, kind: ToastKind) -> bool {
        match kind {
            ToastKind::Device => self.notice_device,
            ToastKind::Kernel => self.notice_kernel,
            ToastKind::Ventoy => self.notice_ventoy,
            ToastKind::Maker => self.notice_maker,
            ToastKind::Signature => self.notice_signature,
            ToastKind::General => true,
        }
    }

    /// Default output path for a generated image.
    ///
    /// `D:\输出\PanDaPE-ISO-20260919.iso` — the label, the date, nothing else.
    /// It used to be `PanDaPE_ISO_20260919-000653.iso`, where the trailing
    /// clock time read as a random suffix; the underscores are gone with it, so
    /// the file name now matches the ISO label the interface shows in the very
    /// next field instead of a mangled variant of it.
    pub fn default_iso_output(&self) -> String {
        format!(
            r"D:\输出\{}-{}.iso",
            crate::brand::DEFAULT_ISO_LABEL,
            crate::os::timestamp_date()
        )
    }

    /// Applies the design's rule that switching into a restricted mode must not
    /// destroy the user's earlier choice: the remembered value is restored when
    /// the mode allows it again.
    pub fn set_partition_mode(&mut self, mode: PartitionMode) {
        let previous = self.partition_mode;
        // Remember the file system before the restriction kicks in.
        if matches!(previous, PartitionMode::Double | PartitionMode::Triple) {
            self.fs_memory = self.fs_type;
        }
        self.partition_mode = mode;
        if matches!(mode, PartitionMode::Double | PartitionMode::Triple) && self.fs_type != self.fs_memory
        {
            self.fs_type = self.fs_memory;
        }
    }

    pub fn set_fs_type(&mut self, fs: FsType) {
        self.fs_type = fs;
        if matches!(self.partition_mode, PartitionMode::Double | PartitionMode::Triple) {
            self.fs_memory = fs;
        }
    }

    // --- serialisation ----------------------------------------------------

    pub fn to_object(&self) -> Object {
        let mut object = Object::new();
        object.insert("theme".into(), Value::String(mode_name(self.theme).into()));
        object.insert("hue".into(), Value::Number(self.hue as f64));
        object.insert("cornerScale".into(), Value::Number(self.corner_scale as f64));
        object.insert("sidebarStyle".into(), Value::String(sidebar_name(self.sidebar).into()));
        object.insert("sidebarFolded".into(), Value::Bool(self.sidebar_folded));
        object.insert("animate".into(), Value::Bool(self.animate));
        object.insert("showAllDevices".into(), Value::Bool(self.show_all_devices));
        object.insert("efiSizeMib".into(), Value::Number(self.efi_size_mib as f64));
        object.insert("nativeNotices".into(), Value::Bool(self.native_notices));
        object.insert("taskbarProgress".into(), Value::Bool(self.taskbar_progress));
        object.insert("islandNotices".into(), Value::Bool(self.island_notices));
        object.insert("noticeDevice".into(), Value::Bool(self.notice_device));
        object.insert("noticeKernel".into(), Value::Bool(self.notice_kernel));
        object.insert("noticeVentoy".into(), Value::Bool(self.notice_ventoy));
        object.insert("noticeMaker".into(), Value::Bool(self.notice_maker));
        object.insert("noticeSignature".into(), Value::Bool(self.notice_signature));
        object.insert(
            "noticeTimeout".into(),
            Value::String(self.notice_timeout.stored().into()),
        );
        object.insert("logLevel".into(), Value::String(log_level_name(self.log_level).into()));
        object.insert(
            "logLimitMb".into(),
            Value::Number(self.log_limit.megabytes() as f64),
        );
        object.insert("certPlan".into(), Value::String(cert_name(self.cert_plan).into()));
        object.insert(
            "partitionMode".into(),
            Value::String(partition_name(self.partition_mode).into()),
        );
        object.insert("bootType".into(), Value::String(boot_name(self.boot_type).into()));
        // `auto` for 自动, so a configuration written by this build reads back as
        // the choice it was rather than as whatever happened to be first on the
        // machine that loaded it.
        object.insert("engine".into(), Value::String(engine_name(self.engine).into()));
        object.insert(
            "bootPlan".into(),
            Value::String(boot_plan_name(self.boot_plan).into()),
        );
        object.insert("fsType".into(), Value::String(fs_name(self.fs_type).into()));
        object.insert("fsMemory".into(), Value::String(fs_name(self.fs_memory).into()));
        object.insert("usbLabel".into(), Value::String(self.usb_label.clone()));
        object.insert("isoLabel".into(), Value::String(self.iso_label.clone()));
        object.insert("isoOutput".into(), Value::String(self.iso_output.clone()));
        object.insert("isoCert2023".into(), Value::Bool(self.iso_cert_2023));
        object.insert("isoWriteChecksum".into(), Value::Bool(self.iso_write_checksum));
        object.insert(
            "isoChecksum".into(),
            Value::String(self.iso_checksum.label().to_lowercase()),
        );
        object.insert("localMenuName".into(), Value::String(self.local_menu_name.clone()));
        object.insert(
            "localWaitSeconds".into(),
            Value::Number(self.local_wait_seconds as f64),
        );
        object.insert("windowWidth".into(), Value::Number(self.window_width as f64));
        object.insert("windowHeight".into(), Value::Number(self.window_height as f64));
        object
    }

    /// Reads a preferences object, falling back to the default for any key that
    /// is missing or unrecognised.
    pub fn from_object(object: &Object) -> Self {
        let mut prefs = Preferences::default();
        let text = |key: &str| object.get(key).and_then(Value::as_str);
        let flag = |key: &str| object.get(key).and_then(Value::as_bool);

        if let Some(value) = text("theme") {
            prefs.theme = match value {
                "auto" => ThemeMode::Auto,
                "dark" => ThemeMode::Dark,
                "light" => ThemeMode::Light,
                _ => prefs.theme,
            };
        }
        if let Some(value) = object.get("hue").and_then(Value::as_f32) {
            // The same door as the slider and the read-out's field use, so a
            // hand-edited `"hue": 900` lands on the 180° the circle puts it at
            // rather than on a value the control cannot draw.
            prefs.hue = crate::tokens::normalise_hue(value);
        }
        if let Some(value) = object.get("cornerScale").and_then(Value::as_f32) {
            // The design's corner range is 0–24px against a 16px base, so the
            // scale runs 0–1.5. Clamping to a *narrower* range than the slider
            // offers would silently rewrite a setting the page had just accepted.
            prefs.corner_scale = value.clamp(0.0, MAX_CORNER_SCALE);
        }
        if let Some(value) = text("sidebarStyle") {
            prefs.sidebar = match value {
                "plain" => SidebarStyle::Plain,
                _ => SidebarStyle::Card,
            };
        }
        if let Some(value) = flag("sidebarFolded") {
            prefs.sidebar_folded = value;
        }
        if let Some(value) = flag("animate") {
            prefs.animate = value;
        }
        if let Some(value) = flag("showAllDevices") {
            prefs.show_all_devices = value;
        }
        if let Some(value) = flag("nativeNotices") {
            prefs.native_notices = value;
        }
        if let Some(value) = flag("taskbarProgress") {
            prefs.taskbar_progress = value;
        }
        if let Some(value) = flag("islandNotices") {
            prefs.island_notices = value;
        }
        if let Some(value) = flag("noticeDevice") {
            prefs.notice_device = value;
        }
        if let Some(value) = flag("noticeKernel") {
            prefs.notice_kernel = value;
        }
        if let Some(value) = flag("noticeVentoy") {
            prefs.notice_ventoy = value;
        }
        if let Some(value) = flag("noticeMaker") {
            prefs.notice_maker = value;
        }
        if let Some(value) = flag("noticeSignature") {
            prefs.notice_signature = value;
        }
        if let Some(value) = text("noticeTimeout").and_then(NoticeTimeout::parse) {
            prefs.notice_timeout = value;
        }
        if let Some(value) = text("logLevel") {
            prefs.log_level = match value {
                "error" => LogLevel::Error,
                "warn" => LogLevel::Warn,
                "debug" => LogLevel::Debug,
                "trace" => LogLevel::Trace,
                _ => LogLevel::Info,
            };
        }
        if let Some(value) = object.get("logLimitMb").and_then(Value::as_u64) {
            prefs.log_limit = LogLimitMb::from_megabytes(value);
        }
        if let Some(value) = text("certPlan") {
            prefs.cert_plan = match value {
                "ca2023" => CertPlan::NewCa2023,
                "multi" => CertPlan::MultiCert,
                _ => CertPlan::DefaultPca2011,
            };
        }
        if let Some(value) = text("partitionMode") {
            prefs.partition_mode = match value {
                "single" => PartitionMode::Single,
                "triple" => PartitionMode::Triple,
                "ventoy" => PartitionMode::Ventoy,
                _ => PartitionMode::Double,
            };
        }
        if let Some(value) = text("bootType") {
            prefs.boot_type = match value {
                "usbzip" => BootType::UsbZip,
                "chs" => BootType::Chs,
                "zipchs" => BootType::ZipChs,
                _ => BootType::UsbHdd,
            };
        }
        if let Some(value) = text("engine") {
            // `auto`, and anything this build does not recognise, is 自动: a
            // configuration from a newer build must not be read as a choice
            // this one cannot honour.
            prefs.engine = match value {
                "diskoa" => Some(Engine::Diskoa),
                "diskpart" => Some(Engine::Diskpart),
                // 两个已经不存在的引擎：它们写过盘的配置读回来时落到现在的
                // 默认上，而不是变成「自动」——用户当时确实挑过一个内置方案。
                "pecmd" | "gdisk32" => Some(Engine::Diskoa),
                _ => None,
            };
        }
        if let Some(value) = text("bootPlan") {
            prefs.boot_plan = match value {
                "shared" => BootPlan::Shared,
                _ => BootPlan::Independent,
            };
        }
        if let Some(value) = text("fsType").and_then(parse_fs) {
            prefs.fs_type = value;
        }
        if let Some(value) = text("fsMemory").and_then(parse_fs) {
            prefs.fs_memory = value;
        }
        if let Some(value) = text("usbLabel") {
            prefs.usb_label = sanitise_label(value, crate::brand::DEFAULT_USB_LABEL);
        }
        if let Some(value) = text("isoLabel") {
            prefs.iso_label = sanitise_label(value, crate::brand::DEFAULT_ISO_LABEL);
        }
        if let Some(value) = text("isoOutput") {
            prefs.iso_output = value.to_string();
        }
        if let Some(value) = flag("isoCert2023") {
            prefs.iso_cert_2023 = value;
        }
        if let Some(value) = flag("isoWriteChecksum") {
            prefs.iso_write_checksum = value;
        }
        if let Some(value) = text("isoChecksum") {
            prefs.iso_checksum = match value {
                "sha1" => ChecksumAlgorithm::Sha1,
                "md5" => ChecksumAlgorithm::Md5,
                _ => ChecksumAlgorithm::Sha256,
            };
        }
        if let Some(value) = text("localMenuName") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                prefs.local_menu_name = trimmed.chars().take(64).collect();
            }
        }
        if let Some(value) = object.get("localWaitSeconds").and_then(Value::as_u64) {
            prefs.local_wait_seconds = value.clamp(0, 300) as u32;
        }
        // Clamped rather than taken as read: the file is a text file, and the
        // plan divides the disk up by this number — a hand-edited 8 would ask
        // for an EFI volume no boot manager fits in, and 4 000 000 would ask for
        // more room than the drive has and fail much later, with a `diskpart`
        // error instead of a setting.
        if let Some(value) = object.get("efiSizeMib").and_then(Value::as_u64) {
            prefs.efi_size_mib = crate::partition::clamp_efi_size_mib(value as u32);
        }
        if let Some(value) = object.get("windowWidth").and_then(Value::as_f32) {
            prefs.window_width = value.clamp(crate::tokens::metrics::WINDOW_MIN_W, 10_000.0);
        }
        if let Some(value) = object.get("windowHeight").and_then(Value::as_f32) {
            prefs.window_height = value.clamp(crate::tokens::metrics::WINDOW_MIN_H, 10_000.0);
        }

        prefs
    }

    pub fn to_json(&self) -> String {
        json::write_object(&self.to_object())
    }

    pub fn from_json(text: &str) -> Self {
        Self::from_object(&json::read_object(text))
    }
}

/// What the tool did last, used by the "已完成" card and the upgrade offer.
#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    /// True once a drive has been prepared successfully.
    pub prepared: bool,
    /// Drive letter of the prepared device, e.g. `E:`.
    pub prepared_target: String,
    /// Which layout was written.
    pub prepared_mode: Option<PartitionMode>,
    /// Which certificate combination was written.
    pub prepared_cert: Option<CertPlan>,
    /// Whether each EFI volume was given its own copy of the kernel. An
    /// upgrade needs this to know whether a volume beyond the first is
    /// supposed to carry one.
    pub prepared_boot_plan: Option<BootPlan>,
    /// Which file system the data partition was formatted with.
    pub prepared_fs: Option<FsType>,
    /// Kernel version currently on the device.
    pub prepared_kernel: String,
    /// Version of the bundled kernel.
    pub bundled_kernel: String,
    /// Ventoy version on the device, when it is a Ventoy drive.
    pub ventoy_installed: String,
    /// Ventoy version shipped with this build.
    pub ventoy_bundled: String,
    /// Last job and whether it succeeded, for the home page summary.
    pub last_job: Option<JobKind>,
    pub last_job_ok: bool,
    /// Last generated image.
    pub last_iso: String,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            prepared: false,
            prepared_target: String::new(),
            prepared_mode: None,
            prepared_cert: None,
            prepared_boot_plan: None,
            prepared_fs: None,
            prepared_kernel: String::new(),
            bundled_kernel: crate::brand::VERSION.to_string(),
            ventoy_installed: String::new(),
            ventoy_bundled: String::new(),
            last_job: None,
            last_job_ok: true,
            last_iso: String::new(),
        }
    }
}

impl AppState {
    /// Whether a kernel upgrade should be offered.
    pub fn kernel_outdated(&self) -> bool {
        self.prepared
            && !self.prepared_kernel.is_empty()
            && !self.bundled_kernel.is_empty()
            && crate::ventoy::compare_versions(&self.prepared_kernel, &self.bundled_kernel)
                == std::cmp::Ordering::Less
    }

    /// Whether the on-device Ventoy is older than the bundled one.
    pub fn ventoy_outdated(&self) -> bool {
        !self.ventoy_installed.is_empty()
            && !self.ventoy_bundled.is_empty()
            && crate::ventoy::compare_versions(&self.ventoy_installed, &self.ventoy_bundled)
                == std::cmp::Ordering::Less
    }

    pub fn is_ventoy_drive(&self) -> bool {
        matches!(self.prepared_mode, Some(PartitionMode::Ventoy))
    }

    pub fn to_object(&self) -> Object {
        let mut object = Object::new();
        object.insert("prepared".into(), Value::Bool(self.prepared));
        object.insert("preparedTarget".into(), Value::String(self.prepared_target.clone()));
        object.insert(
            "preparedMode".into(),
            Value::String(
                self.prepared_mode
                    .map(|m| partition_name(m).to_string())
                    .unwrap_or_default(),
            ),
        );
        object.insert("preparedKernel".into(), Value::String(self.prepared_kernel.clone()));
        object.insert(
            "preparedCert".into(),
            Value::String(self.prepared_cert.map(cert_name).unwrap_or_default().to_string()),
        );
        object.insert(
            "preparedBootPlan".into(),
            Value::String(
                self.prepared_boot_plan
                    .map(boot_plan_name)
                    .unwrap_or_default()
                    .to_string(),
            ),
        );
        object.insert(
            "preparedFs".into(),
            Value::String(self.prepared_fs.map(fs_name).unwrap_or_default().to_string()),
        );
        object.insert("bundledKernel".into(), Value::String(self.bundled_kernel.clone()));
        object.insert("ventoyInstalled".into(), Value::String(self.ventoy_installed.clone()));
        object.insert("ventoyBundled".into(), Value::String(self.ventoy_bundled.clone()));
        object.insert(
            "lastJob".into(),
            Value::String(self.last_job.map(|j| job_name(j).to_string()).unwrap_or_default()),
        );
        object.insert("lastJobOk".into(), Value::Bool(self.last_job_ok));
        object.insert("lastIso".into(), Value::String(self.last_iso.clone()));
        object
    }

    pub fn from_object(object: &Object) -> Self {
        let mut state = AppState::default();
        let text = |key: &str| object.get(key).and_then(Value::as_str).unwrap_or_default();

        state.prepared = object.get("prepared").and_then(Value::as_bool).unwrap_or(false);
        state.prepared_target = text("preparedTarget").to_string();
        state.prepared_mode = match text("preparedMode") {
            "single" => Some(PartitionMode::Single),
            "double" => Some(PartitionMode::Double),
            "triple" => Some(PartitionMode::Triple),
            "ventoy" => Some(PartitionMode::Ventoy),
            _ => None,
        };
        state.prepared_kernel = text("preparedKernel").to_string();
        state.prepared_cert = match text("preparedCert") {
            "pca2011" => Some(CertPlan::DefaultPca2011),
            "ca2023" => Some(CertPlan::NewCa2023),
            "multi" => Some(CertPlan::MultiCert),
            _ => None,
        };
        state.prepared_boot_plan = match text("preparedBootPlan") {
            "independent" => Some(BootPlan::Independent),
            "shared" => Some(BootPlan::Shared),
            _ => None,
        };
        state.prepared_fs = parse_fs(text("preparedFs"));
        state.bundled_kernel = {
            let value = text("bundledKernel");
            if value.is_empty() {
                crate::brand::VERSION.to_string()
            } else {
                value.to_string()
            }
        };
        state.ventoy_installed = text("ventoyInstalled").to_string();
        state.ventoy_bundled = text("ventoyBundled").to_string();
        state.last_job = match text("lastJob") {
            "create" => Some(JobKind::Create),
            "upgrade" => Some(JobKind::Upgrade),
            "repair" => Some(JobKind::Repair),
            "ventoyUpdate" => Some(JobKind::VentoyUpdate),
            "restore" => Some(JobKind::Restore),
            "buildIso" => Some(JobKind::BuildIso),
            "localInstall" => Some(JobKind::LocalInstall),
            "localUninstall" => Some(JobKind::LocalUninstall),
            "localUpgrade" => Some(JobKind::LocalUpgrade),
            "localReboot" => Some(JobKind::LocalReboot),
            "simulate" => Some(JobKind::Simulate),
            _ => None,
        };
        state.last_job_ok = object.get("lastJobOk").and_then(Value::as_bool).unwrap_or(true);
        state.last_iso = text("lastIso").to_string();
        state
    }

    pub fn to_json(&self) -> String {
        json::write_object(&self.to_object())
    }

    pub fn from_json(text: &str) -> Self {
        Self::from_object(&json::read_object(text))
    }
}

/// Reads and writes the two files.
#[derive(Debug, Clone)]
pub struct Store {
    directory: PathBuf,
}

impl Store {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn config_path(&self) -> PathBuf {
        self.directory.join("config.json")
    }

    pub fn backup_path(&self) -> PathBuf {
        self.directory.join("config.bak.json")
    }

    pub fn state_path(&self) -> PathBuf {
        self.directory.join("state.json")
    }

    pub fn log_path(&self) -> PathBuf {
        self.directory.join("PanDaPE.log")
    }

    pub fn load_preferences(&self) -> Preferences {
        match fs::read_to_string(self.config_path()) {
            Ok(text) => Preferences::from_json(&text),
            Err(_) => match fs::read_to_string(self.backup_path()) {
                Ok(text) => Preferences::from_json(&text),
                Err(_) => Preferences::default(),
            },
        }
    }

    pub fn load_state(&self) -> AppState {
        match fs::read_to_string(self.state_path()) {
            Ok(text) => AppState::from_json(&text),
            Err(_) => AppState::default(),
        }
    }

    pub fn save_preferences(&self, preferences: &Preferences) -> std::io::Result<()> {
        // Keep the previous good configuration so a later corrupt write is
        // recoverable.
        if self.config_path().exists() {
            let _ = fs::copy(self.config_path(), self.backup_path());
        }
        atomic_write(&self.config_path(), &preferences.to_json())
    }

    pub fn save_state(&self, state: &AppState) -> std::io::Result<()> {
        atomic_write(&self.state_path(), &state.to_json())
    }
}

/// Writes `contents` via a temporary file that is flushed and then renamed over
/// the destination, so readers never observe a partial file.
pub fn atomic_write(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut temporary = path.to_path_buf();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config".to_string());
    temporary.set_file_name(format!("{name}.tmp"));

    {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }

    // `fs::rename` maps to `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)` on
    // Windows, which replaces the destination in one step.
    match fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

// --- enum <-> string --------------------------------------------------------

fn mode_name(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Auto => "auto",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    }
}

fn sidebar_name(style: SidebarStyle) -> &'static str {
    match style {
        SidebarStyle::Card => "card",
        SidebarStyle::Plain => "plain",
    }
}

fn log_level_name(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Error => "error",
        LogLevel::Warn => "warn",
        LogLevel::Info => "info",
        LogLevel::Debug => "debug",
        LogLevel::Trace => "trace",
    }
}

fn cert_name(plan: CertPlan) -> &'static str {
    match plan {
        CertPlan::DefaultPca2011 => "pca2011",
        CertPlan::NewCa2023 => "ca2023",
        CertPlan::MultiCert => "multi",
    }
}

fn partition_name(mode: PartitionMode) -> &'static str {
    match mode {
        PartitionMode::Single => "single",
        PartitionMode::Double => "double",
        PartitionMode::Triple => "triple",
        PartitionMode::Ventoy => "ventoy",
    }
}

fn boot_name(boot: BootType) -> &'static str {
    match boot {
        BootType::UsbHdd => "usbhdd",
        BootType::UsbZip => "usbzip",
        BootType::Chs => "chs",
        BootType::ZipChs => "zipchs",
    }
}

fn engine_name(engine: Option<Engine>) -> &'static str {
    match engine {
        None => "auto",
        Some(Engine::Diskpart) => "diskpart",
        Some(Engine::Diskoa) => "diskoa",
    }
}

fn boot_plan_name(plan: BootPlan) -> &'static str {
    match plan {
        BootPlan::Independent => "independent",
        BootPlan::Shared => "shared",
    }
}

fn fs_name(fs_type: FsType) -> &'static str {
    match fs_type {
        FsType::Fat32 => "fat32",
        FsType::Ntfs => "ntfs",
        FsType::ExFat => "exfat",
    }
}

fn parse_fs(value: &str) -> Option<FsType> {
    match value {
        "fat32" => Some(FsType::Fat32),
        "ntfs" => Some(FsType::Ntfs),
        "exfat" => Some(FsType::ExFat),
        _ => None,
    }
}

fn job_name(job: JobKind) -> &'static str {
    match job {
        JobKind::Create => "create",
        JobKind::Upgrade => "upgrade",
        JobKind::Repair => "repair",
        JobKind::VentoyUpdate => "ventoyUpdate",
        JobKind::Restore => "restore",
        JobKind::BuildIso => "buildIso",
        JobKind::LocalInstall => "localInstall",
        JobKind::LocalUninstall => "localUninstall",
        JobKind::LocalUpgrade => "localUpgrade",
        JobKind::LocalReboot => "localReboot",
        JobKind::Customize => "customize",
        JobKind::FetchKernel => "fetchKernel",
        JobKind::Simulate => "simulate",
    }
}

/// Keeps volume labels inside the rules every file system agrees on, and never
/// returns an empty label.
fn sanitise_label(value: &str, fallback: &str) -> String {
    let cleaned: String = value
        .trim()
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(32)
        .collect();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "pandape-test-{tag}-{}-{}",
            std::process::id(),
            crate::os::timestamp_compact()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_match_the_approved_design() {
        let prefs = Preferences::default();
        // The design has 跟随系统 selected out of the box, and so does the web
        // theme this follows (`DEFAULT_THEME = AUTO_MODE`).
        assert_eq!(prefs.theme, ThemeMode::Auto);
        // The purple the picker's ticked swatch defines; see `DEFAULT_HUE`.
        assert_eq!(prefs.hue, crate::tokens::DEFAULT_HUE);
        assert_eq!(prefs.hue, 300.0);
        assert_eq!(prefs.partition_mode, PartitionMode::Double);
        assert_eq!(prefs.cert_plan, CertPlan::DefaultPca2011);
        assert_eq!(prefs.boot_type, BootType::UsbHdd);
        assert_eq!(prefs.usb_label, "PanDaPE-USB");
        assert_eq!(prefs.iso_label, "PanDaPE-ISO");
        assert!(!prefs.iso_cert_2023, "2023 certificate starts disabled");
        assert!(prefs.iso_write_checksum, "checksum generation starts enabled");
        assert_eq!(prefs.iso_checksum, ChecksumAlgorithm::Sha256);
        assert_eq!(prefs.local_menu_name, "PanDa PE");
        assert_eq!(prefs.local_wait_seconds, 5);
        assert!(!prefs.show_all_devices);
        // The EFI volume ships at the floor the interface enforces, not at some
        // smaller number the user could then be refused for keeping.
        assert_eq!(prefs.efi_size_mib, crate::partition::EFI_SIZE_MIB);
        assert_eq!(prefs.efi_size_mib, crate::partition::EFI_SIZE_MIN_MIB);
        assert_eq!(prefs.log_level, LogLevel::Info);
        assert_eq!(prefs.log_limit, LogLimitMb::Mb10);
        assert!(prefs.sidebar_folded, "the rail opens folded");
        // Every notification speaks to begin with, and the fold waits the
        // design's ten seconds.
        assert!(prefs.native_notices);
        assert!(prefs.taskbar_progress);
        assert!(prefs.island_notices);
        assert!(prefs.notice_device);
        assert!(prefs.notice_kernel);
        assert!(prefs.notice_ventoy);
        assert!(prefs.notice_maker);
        assert!(prefs.notice_signature);
        assert_eq!(prefs.notice_timeout, NoticeTimeout::TenSeconds);
        assert_eq!(prefs.window_width, 1020.0);
        assert_eq!(prefs.window_height, 716.0);
    }

    #[test]
    fn every_engine_choice_survives_a_save_including_auto() {
        // 自动 is stored as `auto` rather than left out, so a profile that has
        // never chosen an engine reads back as 自动 on a machine whose first
        // available engine is another one. A default that is also "the key is
        // absent" cannot be told from a file written before the key existed.
        for engine in [None, Some(Engine::Diskpart), Some(Engine::Diskoa)] {
            let prefs = Preferences {
                engine,
                ..Preferences::default()
            };
            assert_eq!(Preferences::from_json(&prefs.to_json()).engine, engine);
        }

        // And an engine this build has never heard of — a profile written by a
        // later version — is read as 自动 rather than as whatever `_` catches.
        let object = Preferences::default().to_object();
        let mut object = object;
        object.insert("engine".into(), Value::String("bcdedit".into()));
        assert_eq!(Preferences::from_object(&object).engine, None);
    }

    #[test]
    fn auto_means_the_first_engine_this_host_can_drive() {
        let prefs = Preferences {
            engine: None,
            ..Preferences::default()
        };

        // Nothing is stored, so the answer is the host's own list, in its own
        // order — and it is never empty, because the job code has no way to
        // deal with "no engine".
        assert_eq!(prefs.effective_engine(), prefs.auto_engine());
        assert_eq!(
            prefs.auto_engine(),
            prefs.usable_engines().first().copied().unwrap_or(Engine::Diskoa)
        );

        // The settings row lists a superset of what a job can use: it is about
        // the machine rather than about the layout on screen.
        for engine in prefs.usable_engines() {
            assert!(
                prefs.engine_choices().contains(&engine),
                "{engine:?} is usable but not offered"
            );
        }
    }

    #[test]
    fn preferences_round_trip_through_json() {
        let prefs = Preferences {
            theme: ThemeMode::Dark,
            hue: 180.0,
            partition_mode: PartitionMode::Triple,
            cert_plan: CertPlan::MultiCert,
            fs_type: FsType::Ntfs,
            usb_label: "我的启动盘".to_string(),
            iso_cert_2023: true,
            local_wait_seconds: 12,
            show_all_devices: true,
            ..Preferences::default()
        };

        let restored = Preferences::from_json(&prefs.to_json());
        assert_eq!(restored, prefs);
    }

    #[test]
    fn every_appearance_mode_survives_a_save() {
        // 跟随系统 is the default and the only mode that is an intent rather
        // than a palette, so it is the one a serialiser written for the two
        // fixed modes would silently drop.
        for theme in ThemeMode::ALL {
            let prefs = Preferences {
                theme,
                ..Preferences::default()
            };
            assert_eq!(Preferences::from_json(&prefs.to_json()).theme, theme);
        }
    }

    #[test]
    fn every_notification_switch_and_timeout_survives_a_save() {
        // The defaults are all "on", so a serialiser that dropped a key would
        // still pass a round trip written from `Preferences::default()`. Every
        // one is therefore flipped before saving.
        let prefs = Preferences {
            native_notices: false,
            taskbar_progress: false,
            island_notices: false,
            notice_device: false,
            notice_kernel: false,
            notice_ventoy: false,
            notice_maker: false,
            notice_signature: false,
            notice_timeout: NoticeTimeout::Never,
            ..Preferences::default()
        };

        let restored = Preferences::from_json(&prefs.to_json());
        assert_eq!(restored, prefs);

        // And each timeout step individually, for the same reason.
        for timeout in NoticeTimeout::ALL {
            let prefs = Preferences {
                notice_timeout: timeout,
                ..Preferences::default()
            };
            assert_eq!(Preferences::from_json(&prefs.to_json()).notice_timeout, timeout);
        }
    }

    #[test]
    fn state_round_trips_through_json() {
        let state = AppState {
            prepared: true,
            prepared_target: "E:".to_string(),
            prepared_mode: Some(PartitionMode::Ventoy),
            prepared_kernel: "0.2.0".to_string(),
            bundled_kernel: "0.3.0".to_string(),
            ventoy_installed: "1.0.99".to_string(),
            ventoy_bundled: "1.1.05".to_string(),
            last_job: Some(JobKind::Create),
            last_job_ok: true,
            ..AppState::default()
        };

        let restored = AppState::from_json(&state.to_json());
        assert_eq!(restored, state);
    }

    #[test]
    fn unknown_or_corrupt_config_falls_back_to_defaults() {
        assert_eq!(Preferences::from_json(""), Preferences::default());
        assert_eq!(
            Preferences::from_json(r#"{"theme":"neon","hue":900}"#),
            Preferences {
                hue: 180.0, // 900 mod 360
                ..Preferences::default()
            }
        );
    }

    #[test]
    fn out_of_range_numbers_are_clamped() {
        let prefs = Preferences::from_json(
            r#"{"cornerScale": 99, "localWaitSeconds": 100000, "windowWidth": 10}"#,
        );
        assert_eq!(prefs.corner_scale, crate::tokens::MAX_CORNER_SCALE);
        assert_eq!(prefs.local_wait_seconds, 300);
        assert_eq!(prefs.window_width, crate::tokens::metrics::WINDOW_MIN_W);

        // The loader must not clamp more tightly than the slider on the settings
        // page can set, or the page would accept a value and quietly change it
        // back on the next launch. The slider reaches square corners.
        assert_eq!(
            Preferences::from_json(r#"{"cornerScale": 0}"#).corner_scale,
            0.0
        );
    }

    #[test]
    fn the_efi_partition_size_survives_a_round_trip_and_a_hand_edit() {
        // A chosen size is remembered like any other setting.
        let prefs = Preferences {
            efi_size_mib: 4096,
            ..Preferences::default()
        };
        assert_eq!(
            Preferences::from_json(&prefs.to_json()).efi_size_mib,
            4096
        );

        // And a file edited by hand cannot get a size past the clamp: the plan
        // divides the disk up by this number, so `8` would ask for an EFI volume
        // no boot manager fits in and `4 000 000` for more room than the drive
        // has — which would fail much later, as a partition error rather than as
        // a setting.
        let low = Preferences::from_json(r#"{"efiSizeMib": 8}"#).efi_size_mib;
        assert_eq!(low, crate::partition::EFI_SIZE_MIN_MIB);
        let high = Preferences::from_json(r#"{"efiSizeMib": 4000000}"#).efi_size_mib;
        assert_eq!(high, crate::partition::EFI_SIZE_MAX_MIB);
    }

    #[test]
    fn labels_are_sanitised_and_never_empty() {
        assert_eq!(sanitise_label("  ", "fallback"), "fallback");
        assert_eq!(sanitise_label(r"bad:/name", "fallback"), "badname");
        assert_eq!(sanitise_label("ok", "fallback"), "ok");
    }

    #[test]
    fn single_partition_forces_fat32_and_ventoy_forces_exfat() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.partition_mode, PartitionMode::Double);
        prefs.set_fs_type(FsType::Ntfs);
        assert_eq!(prefs.effective_fs(), FsType::Ntfs);
        assert!(prefs.exposes_file_system());

        prefs.set_partition_mode(PartitionMode::Single);
        assert_eq!(prefs.effective_fs(), FsType::Fat32);
        assert!(prefs.exposes_file_system());

        prefs.set_partition_mode(PartitionMode::Ventoy);
        assert_eq!(prefs.effective_fs(), FsType::ExFat);
        assert!(!prefs.exposes_file_system(), "Ventoy hides the file system row");
        assert!(!prefs.exposes_boot_type());
    }

    #[test]
    fn the_remembered_file_system_survives_a_trip_through_single_partition() {
        let mut prefs = Preferences::default();
        prefs.set_partition_mode(PartitionMode::Double);
        prefs.set_fs_type(FsType::Ntfs);

        prefs.set_partition_mode(PartitionMode::Single);
        assert_eq!(prefs.effective_fs(), FsType::Fat32);

        prefs.set_partition_mode(PartitionMode::Double);
        assert_eq!(
            prefs.effective_fs(),
            FsType::Ntfs,
            "the user's choice must come back"
        );
    }

    #[test]
    fn only_the_three_partition_layout_exposes_the_boot_type() {
        let mut prefs = Preferences::default();
        assert!(!prefs.exposes_boot_type());
        prefs.set_partition_mode(PartitionMode::Triple);
        assert!(prefs.exposes_boot_type());
        prefs.set_partition_mode(PartitionMode::Ventoy);
        assert!(!prefs.exposes_boot_type());
    }

    #[test]
    fn a_prepared_but_stale_kernel_is_reported_as_outdated() {
        let mut state = AppState::default();
        assert!(!state.kernel_outdated(), "nothing prepared yet");

        state.prepared = true;
        state.prepared_kernel = "0.2.0".to_string();
        state.bundled_kernel = "0.3.0".to_string();
        assert!(state.kernel_outdated());

        state.prepared_kernel = "0.3.0".to_string();
        assert!(!state.kernel_outdated(), "same version is not outdated");

        state.prepared_kernel = "0.4.0".to_string();
        assert!(!state.kernel_outdated(), "newer on device is not outdated");
    }

    #[test]
    fn only_a_ventoy_drive_reports_ventoy_freshness() {
        let mut state = AppState {
            ventoy_installed: "1.0.99".to_string(),
            ventoy_bundled: "1.1.05".to_string(),
            ..AppState::default()
        };
        assert!(state.ventoy_outdated());
        assert!(!state.is_ventoy_drive());

        state.prepared = true;
        state.prepared_mode = Some(PartitionMode::Ventoy);
        assert!(state.is_ventoy_drive());
    }

    #[test]
    fn store_writes_atomically_and_recovers_from_a_lost_primary_file() {
        let dir = temp_dir("store");
        let store = Store::new(&dir);

        let mut prefs = Preferences {
            hue: 200.0,
            ..Preferences::default()
        };
        store.save_preferences(&prefs).unwrap();
        assert!(store.config_path().exists());
        assert!(!dir.join("config.json.tmp").exists(), "temp file must not linger");

        // Second save creates the backup.
        prefs.hue = 210.0;
        store.save_preferences(&prefs).unwrap();
        assert!(store.backup_path().exists());
        assert_eq!(store.load_preferences().hue, 210.0);

        // Losing the primary file still yields the previous good values.
        fs::remove_file(store.config_path()).unwrap();
        assert_eq!(store.load_preferences().hue, 200.0);

        fs::remove_file(store.backup_path()).unwrap();
        assert_eq!(store.load_preferences(), Preferences::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_survives_a_round_trip_through_the_store() {
        let dir = temp_dir("state");
        let store = Store::new(&dir);

        assert_eq!(store.load_state(), AppState::default());

        let state = AppState {
            prepared: true,
            prepared_target: "F:".to_string(),
            ..AppState::default()
        };
        store.save_state(&state).unwrap();
        assert_eq!(store.load_state(), state);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_iso_output_uses_the_dated_naming_scheme() {
        let prefs = Preferences::default();
        let path = prefs.default_iso_output();
        assert!(path.starts_with(r"D:\输出\PanDaPE-ISO-"), "got {path}");
        assert!(path.ends_with(".iso"));
        // `PanDaPE` `-` `ISO` `-` the date: two hyphens and no underscore. The
        // old scheme had two underscores and a clock time after the date.
        assert_eq!(path.matches('-').count(), 2, "got {path}");
        assert!(!path.contains('_'), "got {path}");

        let date = path
            .rsplit('-')
            .next()
            .and_then(|tail| tail.strip_suffix(".iso"))
            .expect("a date before the extension");
        assert_eq!(date.len(), 8, "got {path}");
        assert!(date.chars().all(|c| c.is_ascii_digit()), "got {path}");
    }
}
