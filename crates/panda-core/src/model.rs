//! Shared vocabulary for the whole application.
//!
//! Every user-visible option lives here as an enum with its label and its
//! explanatory hint, so the front end never hard-codes a string that the core
//! also needs to reason about. The hints are copied verbatim from the approved
//! interface design.

/// How the USB drive is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PartitionMode {
    /// One partition for everything.
    Single,
    /// The data partition plus one EFI volume per signing chain.
    Double,
    /// The two-partition shape behind a hidden UD area for legacy BIOS boards.
    Triple,
    /// Ventoy layout: a 32 MiB `VTOYEFI` partition plus the data partition.
    Ventoy,
}

impl PartitionMode {
    pub const ALL: [PartitionMode; 4] = [
        PartitionMode::Single,
        PartitionMode::Double,
        PartitionMode::Triple,
        PartitionMode::Ventoy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PartitionMode::Single => "单分区",
            PartitionMode::Double => "双分区",
            PartitionMode::Triple => "三分区",
            PartitionMode::Ventoy => "Ventoy",
        }
    }

    /// Explanation shown under the segmented control; changes with the choice.
    pub fn hint(self) -> &'static str {
        match self {
            PartitionMode::Single => "单分区：整盘一个分区，结构最简单，兼容性一般",
            PartitionMode::Double => "双分区: 数据区 + 每个证书链一个 EFI 分区，UEFI 启动最稳",
            PartitionMode::Triple => "三分区: 双分区 + UD 隐藏区，UEFI 与老主板 BIOS 都能启动",
            PartitionMode::Ventoy => "Ventoy：可放多个 ISO 直接启动，无需重复制作",
        }
    }

    /// Ventoy manages its own layout, so the file-system and boot-mode rows are
    /// not offered in that mode.
    pub fn uses_internal_layout(self) -> bool {
        matches!(self, PartitionMode::Ventoy)
    }

    /// Only the three-partition layout exposes the legacy boot-mode selector:
    /// it is the one with a `fbinst` UD area for the BIOS to start from.
    pub fn exposes_boot_mode(self) -> bool {
        matches!(self, PartitionMode::Triple)
    }

    /// Whether the boot files live on a volume of their own.
    ///
    /// `Single` keeps them inside the data partition (the firmware reads
    /// `\EFI\BOOT` from there), so it is the one layout that has no EFI volume
    /// to create, hide and activate.
    pub fn has_efi_volume(self) -> bool {
        matches!(self, PartitionMode::Double | PartitionMode::Triple)
    }
}

/// File system written to the data partition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FsType {
    Fat32,
    Ntfs,
    ExFat,
}

impl FsType {
    pub const ALL: [FsType; 3] = [FsType::Fat32, FsType::Ntfs, FsType::ExFat];

    pub fn label(self) -> &'static str {
        match self {
            FsType::Fat32 => "FAT32",
            FsType::Ntfs => "NTFS",
            FsType::ExFat => "exFAT",
        }
    }

    /// `diskpart` spelling.
    pub fn diskpart_name(self) -> &'static str {
        match self {
            FsType::Fat32 => "fat32",
            FsType::Ntfs => "ntfs",
            FsType::ExFat => "exfat",
        }
    }
}

/// Legacy BIOS boot emulation type, only meaningful for the triple layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BootType {
    /// USB-HDD, the modern default.
    UsbHdd,
    /// USB-ZIP, for very old boards that only boot in ZIP mode.
    UsbZip,
    /// CHS translation.
    Chs,
    /// USB-ZIP with CHS translation.
    ZipChs,
}

impl BootType {
    pub const ALL: [BootType; 4] = [
        BootType::UsbHdd,
        BootType::UsbZip,
        BootType::Chs,
        BootType::ZipChs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BootType::UsbHdd => "USB-HDD",
            BootType::UsbZip => "USB-ZIP",
            BootType::Chs => "CHS",
            BootType::ZipChs => "ZIP-CHS",
        }
    }
}

/// Which EFI signing certificate is written into the boot files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CertPlan {
    /// PCA 2011 only. The default, and what most firmware trusts.
    DefaultPca2011,
    /// CA 2023 only, for machines whose firmware dropped the 2011 chain.
    NewCa2023,
    /// Both chains side by side.
    MultiCert,
}

impl CertPlan {
    pub const ALL: [CertPlan; 3] = [
        CertPlan::DefaultPca2011,
        CertPlan::NewCa2023,
        CertPlan::MultiCert,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CertPlan::DefaultPca2011 => "使用默认证书",
            CertPlan::NewCa2023 => "使用新证书",
            CertPlan::MultiCert => "多证书支持",
        }
    }

    /// Two-line explanation, mirrored under the segmented control.
    pub fn hint(self) -> &'static str {
        match self {
            CertPlan::DefaultPca2011 => {
                "使用默认的 PCA 2011 证书方案，兼容大部分电脑启动。\n\
                 若遇到新电脑启动失败，可以使用本工具或 U 盘数据区提供的 EFI 证书更换工具更换新证书。"
            }
            CertPlan::NewCa2023 => {
                "使用 CA 2023 证书，若默认证书启动失败可使用该方案，不兼容旧主板。\n\
                 若遇到旧主板启动失败，可以使用本工具或在 U 盘数据区提供的 EFI 证书更换工具更换默认证书。"
            }
            CertPlan::MultiCert => {
                "PCA 2011 + CA 2023 双证书同盘，新旧电脑通吃。\n\
                 两条证书链各占一个 EFI 分区，由固件启动时直接选择，不需要在菜单里挑。"
            }
        }
    }

    /// Badge shown on the completion screen.
    pub fn badge(self) -> &'static str {
        match self {
            CertPlan::DefaultPca2011 => "单证书（2011）",
            CertPlan::NewCa2023 => "单证书（2023）",
            CertPlan::MultiCert => "多证书（2011 + 2023）",
        }
    }

    /// The 2023 chain is present either on its own or alongside 2011.
    pub fn includes_2023(self) -> bool {
        matches!(self, CertPlan::NewCa2023 | CertPlan::MultiCert)
    }

    /// The 2011 chain is present either on its own or alongside 2023.
    pub fn includes_2011(self) -> bool {
        matches!(self, CertPlan::DefaultPca2011 | CertPlan::MultiCert)
    }

    /// The chains this choice writes, in the order the EFI volumes take them.
    ///
    /// The order is fixed rather than following the user's "lead" chain: the
    /// PCA 2011 volume always comes first, so a drive built with one setting
    /// and re-made with another does not swap its partitions around.
    pub fn chains(self) -> Vec<bool> {
        let mut chains = Vec::new();
        if self.includes_2011() {
            chains.push(false);
        }
        if self.includes_2023() {
            chains.push(true);
        }
        chains
    }
}

/// Which program carries out the partitioning.
///
/// All three produce the same layout; they differ in what the host system can
/// offer. `Diskpart` is the modern one and the only one that can shrink an
/// existing volume, `Pecmd` is the payload's own script host and works back to
/// Windows 7, and `Gdisk32` is the last resort on systems where neither of the
/// other two is usable. The order of [`Engine::ALL`] is the order they are
/// preferred in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Engine {
    Diskpart,
    Pecmd,
    Gdisk32,
}

impl Engine {
    pub const ALL: [Engine; 3] = [Engine::Diskpart, Engine::Pecmd, Engine::Gdisk32];

    pub fn label(self) -> &'static str {
        match self {
            Engine::Diskpart => "diskpart",
            Engine::Pecmd => "PECMD",
            Engine::Gdisk32 => "Gdisk32",
        }
    }

    /// What the choice means, in the row under the dropdown.
    pub fn hint(self) -> &'static str {
        match self {
            Engine::Diskpart => "系统自带 diskpart，Win10 1703 及以上可用，最稳",
            Engine::Pecmd => "内置 PECMD 分区与格式化，Win7 及以上都能用",
            Engine::Gdisk32 => "内置 Gdisk32，最后的兜底方案，老系统上更可靠",
        }
    }

    /// Whether this engine can run on `version` at all.
    ///
    /// `diskpart` only became able to shrink a mounted volume in the 1703
    /// release of Windows 10, and the layout needs that to carve the EFI
    /// volumes out of the data partition; before it, the two payload engines
    /// take over. This is the version half of the decision — whether the
    /// program is actually on disk is [`Engine::is_present`].
    pub fn runs_on(self, version: crate::os::WindowsVersion) -> bool {
        match self {
            Engine::Diskpart => version.major >= 10 && version.build >= DISKPART_MIN_BUILD,
            Engine::Pecmd | Engine::Gdisk32 => true,
        }
    }

    /// The engines worth offering on `version`, in preference order.
    pub fn available_on(version: crate::os::WindowsVersion) -> Vec<Engine> {
        Engine::ALL
            .into_iter()
            .filter(|engine| engine.runs_on(version))
            .collect()
    }

    /// Whether the program this engine drives is on disk.
    ///
    /// A host can be new enough for `diskpart` and still not carry it — a
    /// stripped-down PE image, for instance — so the file is checked as well
    /// as the version. `diskpart` is a system tool and is looked up the way
    /// Windows looks it up; a bare `Path::exists` on the name would answer for
    /// the current directory instead.
    ///
    /// The writer this program follows probes a **marker file** instead —
    /// `Bin\2` for its `PECMD` engine and `Bin\3` for its `Gdisk32` one — so a
    /// distribution can ship the marker without the program and still count as
    /// supporting the engine. That is a packaging answer to a packaging
    /// question, and this build answers the same question by looking for the
    /// program itself: both engines' executables sit in `Bin\tools` and are
    /// packaged from there, so a marker beside them could only ever disagree
    /// with the thing it is standing in for.
    pub fn is_present(self, tools: &crate::partition::ToolPaths) -> bool {
        match self {
            Engine::Diskpart => crate::paths::find_system_tool(&tools.diskpart).is_some(),
            Engine::Pecmd => tools.pecmd.is_file(),
            Engine::Gdisk32 => tools.gdisk32.is_file(),
        }
    }

    /// Whether this engine can lay out `mode` at all.
    ///
    /// `Gdisk32` places partitions by taking successive free space and has no
    /// way to say where one starts, so it cannot keep the ten megabytes at the
    /// front of the disk that `fbinst`'s UD area needs in the three-partition
    /// layout. That layout is therefore offered with the other two engines
    /// only, rather than with a sequence that would produce a drive whose
    /// legacy BIOS path has nowhere to live.
    pub fn supports(self, mode: PartitionMode) -> bool {
        match self {
            Engine::Gdisk32 => mode != PartitionMode::Triple,
            Engine::Diskpart | Engine::Pecmd => true,
        }
    }

    /// The first engine that both suits the host and is on disk.
    pub fn preferred_for(
        version: crate::os::WindowsVersion,
        tools: &crate::partition::ToolPaths,
    ) -> Option<Engine> {
        Engine::available_on(version)
            .into_iter()
            .find(|engine| engine.is_present(tools))
    }
}

/// `15063` is the build number of Windows 10 version 1703, the first release
/// whose `diskpart` can `shrink` a volume that is in use.
pub const DISKPART_MIN_BUILD: u32 = 15_063;

/// Whether the second EFI volume carries its own copy of the kernel.
///
/// A prepared drive boots one PE image from each EFI volume, and that image is
/// the bulk of what goes on one. Writing the same image twice is therefore the
/// single largest cost of the two-volume layout — worth paying only when the
/// two volumes may end up on different machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BootPlan {
    /// Each EFI volume holds a complete boot tree, kernel included.
    Independent,
    /// The kernel lives on the first volume only, and the second volume's
    /// store is pointed at it. Saves a full copy of `boot.wim`.
    Shared,
}

impl BootPlan {
    pub const ALL: [BootPlan; 2] = [BootPlan::Independent, BootPlan::Shared];

    pub fn label(self) -> &'static str {
        match self {
            BootPlan::Independent => "独立内核",
            BootPlan::Shared => "共享内核",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            BootPlan::Independent => "每个 EFI 分区各放一份完整内核，互不依赖，可单独使用",
            BootPlan::Shared => "内核只放一份，2023 分区指向 2011 分区，省下一份内核空间",
        }
    }

    /// Whether a volume beyond the first still needs the kernel written to it.
    pub fn writes_kernel_to_every_volume(self) -> bool {
        matches!(self, BootPlan::Independent)
    }
}

/// Hash written next to a generated image when verification is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChecksumAlgorithm {
    Sha256,
    Sha1,
    Md5,
}

impl ChecksumAlgorithm {
    pub const ALL: [ChecksumAlgorithm; 3] = [
        ChecksumAlgorithm::Sha256,
        ChecksumAlgorithm::Sha1,
        ChecksumAlgorithm::Md5,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ChecksumAlgorithm::Sha256 => "SHA256",
            ChecksumAlgorithm::Sha1 => "SHA1",
            ChecksumAlgorithm::Md5 => "MD5",
        }
    }

    /// Hash algorithm name accepted by `certutil -hashfile`.
    pub fn certutil_name(self) -> &'static str {
        self.label()
    }

    /// Extension of the side-car file written next to the image.
    pub fn extension(self) -> &'static str {
        match self {
            ChecksumAlgorithm::Sha256 => "sha256",
            ChecksumAlgorithm::Sha1 => "sha1",
            ChecksumAlgorithm::Md5 => "md5",
        }
    }
}

/// A long-running operation the user can start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobKind {
    /// Fresh制作.
    Create,
    /// In-place kernel upgrade that keeps the data partition.
    Upgrade,
    /// Rewrite the boot files only.
    Repair,
    /// Ventoy component upgrade.
    VentoyUpdate,
    /// Restore the drive to a single ordinary partition.
    Restore,
    /// Build an ISO.
    BuildIso,
    /// Register a local-mode boot entry.
    LocalInstall,
    /// Remove the local-mode boot entry.
    LocalUninstall,
    /// Refresh the kernel of an installation that is already registered.
    LocalUpgrade,
    /// Hand the next boot over to the registered entry, then restart.
    LocalReboot,
    /// Boot the prepared drive in QEMU.
    Simulate,
    /// Fetch a kernel image from the configured address.
    ///
    /// 自定义 cannot start without one, so the page offers to fetch it rather
    /// than sending the user off to find a WIM by hand.
    FetchKernel,
    /// Write the 自定义 choices into an existing `boot.wim`.
    ///
    /// Unlike every other kind this one does not touch a drive: it mounts the
    /// kernel image, changes it, and commits it back. The image *is* rewritten,
    /// which is why it still goes through the same progress screen.
    Customize,
}

impl JobKind {
    /// Title of the confirmation dialog.
    pub fn confirm_title(self) -> &'static str {
        match self {
            JobKind::Create => "开始制作",
            JobKind::Upgrade => "免格升级",
            JobKind::Repair => "修复引导",
            JobKind::VentoyUpdate => "更新 Ventoy 组件",
            JobKind::Restore => "还原磁盘",
            JobKind::BuildIso => "生成 ISO",
            JobKind::LocalInstall => "安装到本地",
            JobKind::LocalUninstall => "卸载本地模式",
            JobKind::LocalUpgrade => "升级本地模式",
            JobKind::LocalReboot => "重启进入 PE",
            JobKind::Simulate => "模拟启动",
            JobKind::Customize => "写入内核",
            JobKind::FetchKernel => "下载内核",
        }
    }

    /// Caption above the progress bar while the job runs.
    pub fn progress_title(self) -> &'static str {
        match self {
            JobKind::Create => "正在制作启动盘",
            JobKind::Upgrade => "正在免格升级",
            JobKind::Repair => "正在修复引导",
            JobKind::VentoyUpdate => "正在更新 Ventoy 组件",
            JobKind::Restore => "正在还原磁盘",
            JobKind::BuildIso => "正在生成 ISO",
            JobKind::LocalInstall => "正在安装到本地",
            JobKind::LocalUninstall => "正在卸载本地模式",
            JobKind::LocalUpgrade => "正在升级本地模式",
            JobKind::LocalReboot => "正在安排下次启动",
            JobKind::Simulate => "正在启动模拟器",
            JobKind::Customize => "正在写入内核",
            JobKind::FetchKernel => "正在下载内核",
        }
    }

    /// Failure headline shown by the error screen.
    pub fn failure_title(self) -> &'static str {
        match self {
            JobKind::BuildIso => "生成失败",
            JobKind::Customize => "写入失败",
            JobKind::FetchKernel => "下载失败",
            _ => "制作失败",
        }
    }

    /// Whether the confirmation dialog counts down before the primary button
    /// unlocks. The two Ventoy dialogs deliberately do not.
    pub fn uses_countdown(self) -> bool {
        !matches!(
            self,
            JobKind::VentoyUpdate | JobKind::Customize | JobKind::FetchKernel
        )
    }

    /// Whether the action rewrites user data and therefore needs the red button.
    pub fn is_destructive(self) -> bool {
        matches!(
            self,
            JobKind::Create | JobKind::Restore | JobKind::LocalUninstall
        )
    }
}

/// Headline of the immersive progress screen.
///
/// It does not vary by job: the screen is only ever reached one way, and the
/// type of the job is already spelled out by the card underneath. Naming it a
/// second time up here would only give the two lines a chance to disagree.
pub const MAKING_HEADLINE: &str = "正在制作";

/// The one promise the progress screen makes, under the headline.
///
/// Written for the drive jobs; an ISO build has nothing to unplug, but it does
/// have a program that must stay open, so the sentence still holds.
pub const MAKING_NOTE: &str = "请勿拔出设备，也不要关闭程序";

/// Top-level navigation target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    Home,
    Usb,
    Iso,
    Local,
    Settings,
    About,
}

impl Section {
    /// Production group, shown above the pinned group.
    pub const PRODUCTION: [Section; 4] = [
        Section::Home,
        Section::Usb,
        Section::Iso,
        Section::Local,
    ];

    /// Pinned group at the bottom of the sidebar.
    pub const PINNED: [Section; 2] = [Section::Settings, Section::About];

    /// The heading over the production group. Only drawn when the rail is wide
    /// enough to show labels.
    pub const PRODUCTION_LABEL: &'static str = "制作";

    /// A space goes between a Chinese glyph and a Latin one, which is why these
    /// read "U 盘制作" rather than "U盘制作".
    pub fn label(self) -> &'static str {
        match self {
            Section::Home => "主页",
            Section::Usb => "U 盘制作",
            Section::Iso => "ISO 制作",
            Section::Local => "本地模式",
            Section::Settings => "设置",
            Section::About => "关于",
        }
    }

    /// Line under the page title. Empty for the pages that do not have one.
    ///
    /// The home page used to carry a sentence describing the built-in boot
    /// components; the design review removed it, so the header there is the
    /// title alone.
    pub fn subtitle(self) -> &'static str {
        match self {
            Section::Home => "",
            Section::Usb => "选择目标设备与制作参数即可",
            Section::Iso => "不写物理设备，直接生成可引导 ISO",
            Section::Local => "把 PE 装到本机硬盘，走系统引导方式，不涉及 EFI 证书",
            Section::Settings => "",
            Section::About => "",
        }
    }
}

/// The groups the settings page is divided into.
///
/// The page is a tab strip over four cards rather than one long column: the
/// eight settings on it are about four unrelated things, and a single scroll
/// made the page look longer than the product is complicated.
///
/// The order here is the tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SettingsGroup {
    /// How the program behaves rather than how it looks: what it is allowed to
    /// run, and what it is allowed to say. First in the strip, because it is
    /// the one page whose rows change what a *job* does.
    #[default]
    General,
    /// How the window looks *and* how it is laid out.
    ///
    /// One tab rather than two. 外观 and 界面 held six rows between them about a
    /// single subject, and they were never visited separately: somebody changing
    /// the accent has an opinion about the sidebar too. Merging them is also
    /// what retired the 界面 tab's one setting — 折叠后文本, which chose whether the
    /// folded rail kept its labels. The folded rail keeps them now, always.
    Appearance,
    Device,
    /// Which of the two notification mechanisms are allowed to speak, and how
    /// long a 灵动通知 stays on screen before it folds away.
    Notification,
    Logging,
}

impl SettingsGroup {
    /// Every group, in tab order.
    pub const ALL: [SettingsGroup; 5] = [
        SettingsGroup::General,
        SettingsGroup::Appearance,
        SettingsGroup::Device,
        SettingsGroup::Notification,
        SettingsGroup::Logging,
    ];

    /// Tab title.
    pub const fn label(self) -> &'static str {
        match self {
            SettingsGroup::General => "通用",
            SettingsGroup::Appearance => "外观",
            SettingsGroup::Device => "设备",
            SettingsGroup::Notification => "通知",
            SettingsGroup::Logging => "日志",
        }
    }
}

/// How long a 灵动通知 stays before it folds away.
///
/// Only the *fold* is timed. What happens at the end of it is the notice's own
/// business — a report disappears, an offer docks into the rail — so this is a
/// delay and not a lifetime, and `Never` is how a user who dislikes things
/// moving on their own turns the whole mechanism off without turning the
/// notices off with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoticeTimeout {
    /// Fold after five seconds.
    FiveSeconds,
    /// Fold after ten seconds. The design's figure, and the one every timed
    /// notice in the brief was specified against.
    #[default]
    TenSeconds,
    /// Stay put until dismissed by hand.
    Never,
}

impl NoticeTimeout {
    /// Every step, in the order the settings page shows them.
    pub const ALL: [NoticeTimeout; 3] = [
        NoticeTimeout::FiveSeconds,
        NoticeTimeout::TenSeconds,
        NoticeTimeout::Never,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            NoticeTimeout::FiveSeconds => "5 秒",
            NoticeTimeout::TenSeconds => "10 秒",
            NoticeTimeout::Never => "不自动收起",
        }
    }

    /// The wait, in seconds, or `None` when there is not to be one.
    pub const fn seconds(self) -> Option<f32> {
        match self {
            NoticeTimeout::FiveSeconds => Some(5.0),
            NoticeTimeout::TenSeconds => Some(10.0),
            NoticeTimeout::Never => None,
        }
    }

    /// The stored spelling. Seconds rather than an index, so a configuration
    /// written by a later build that adds a step still reads as *a* wait rather
    /// than as the wrong one.
    pub const fn stored(self) -> &'static str {
        match self {
            NoticeTimeout::FiveSeconds => "5",
            NoticeTimeout::TenSeconds => "10",
            NoticeTimeout::Never => "never",
        }
    }

    pub fn parse(value: &str) -> Option<NoticeTimeout> {
        match value {
            "5" => Some(NoticeTimeout::FiveSeconds),
            "10" => Some(NoticeTimeout::TenSeconds),
            "never" => Some(NoticeTimeout::Never),
            _ => None,
        }
    }
}

/// What a 灵动通知 — the pill that unfolds over the window and then folds down
/// into the top of the rail — is about.
///
/// The kind is what makes one more than a sentence. It decides three things:
/// which switch on the settings page governs it, whether it folds into the rail
/// or simply closes, and what the folded form says where there is only room for
/// a word or two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToastKind {
    /// A USB drive has just been plugged in.
    Device,
    /// The kernel on the prepared drive is older than the bundled one.
    Kernel,
    /// The Ventoy component on the drive is older than the bundled one.
    Ventoy,
    /// The maker itself has a newer version.
    ///
    /// Nothing raises this yet and nothing can: there is no version of "the
    /// maker" to compare against anywhere on the machine, and the brief was
    /// explicit that the switch should exist before the source does. It is
    /// listed with the others rather than left for later because the settings
    /// page is built from [`ToastKind::SWITCHED`], and a row appended afterwards
    /// would arrive in the middle of the tab.
    Maker,
    /// What the certificate tool said about the machine's EFI variables.
    Signature,
    /// Everything else the window has to say for itself: a copy, an export, a
    /// simulator that would not start. These have no switch of their own — the
    /// master one is what silences them.
    General,
}

impl ToastKind {
    /// The categories that have a switch of their own, in the order the
    /// settings page lists them.
    pub const SWITCHED: [ToastKind; 5] = [
        ToastKind::Device,
        ToastKind::Kernel,
        ToastKind::Ventoy,
        ToastKind::Maker,
        ToastKind::Signature,
    ];

    /// Whether the notice folds away when its time is up.
    ///
    /// A report has said everything it has to say and goes away. An *offer* —
    /// a drive that has just arrived, a component on the drive that is out of
    /// date — is still worth something after ten seconds, and where a standing
    /// offer belongs is on the row for the page it is about: see
    /// [`ToastKind::docks_to`].
    pub const fn docks(self) -> bool {
        matches!(
            self,
            ToastKind::Device | ToastKind::Kernel | ToastKind::Ventoy | ToastKind::Maker
        )
    }

    /// The switch's own label on the settings page.
    pub const fn switch_label(self) -> &'static str {
        match self {
            ToastKind::Device => "接入设备时提示",
            ToastKind::Kernel => "PE 内核新版本",
            ToastKind::Ventoy => "Ventoy 组件新版本",
            ToastKind::Maker => "制作工具新版本",
            ToastKind::Signature => "签名检测结果",
            ToastKind::General => "其它提示",
        }
    }

    /// What the switch does, in one line, for the row's hint.
    pub const fn switch_hint(self) -> &'static str {
        match self {
            ToastKind::Device => "U 盘或移动硬盘接入时提示",
            ToastKind::Kernel => "U 盘上的内核比内置版本旧时提示",
            ToastKind::Ventoy => "U 盘上的 Ventoy 组件有新版本时提示",
            ToastKind::Maker => "本程序有新版本时提示",
            ToastKind::Signature => "本地模式的证书状态查询结果",
            ToastKind::General => "复制、导出与模拟器等其他一次性提示",
        }
    }

    /// The navigation row a notice leaves its mark on once it has folded away.
    ///
    /// Folding a notice is not answering it, so the offer has to stay reachable.
    /// The rail's answer to "where did it go" is a card at its head holding the
    /// notice in its folded form — a glyph and the two or three words naming what
    /// the news is about — and this is the row that card stands for: clicking it
    /// goes to the page the offer is about, which is also what retires it.
    ///
    /// `None` for the two kinds that never fold, so this and [`ToastKind::docks`]
    /// are one answer to one question — see the test that pins them together.
    pub const fn docks_to(self) -> Option<Section> {
        match self {
            // All three are about what is on the drive in front of you, which is
            // the page that lists it.
            ToastKind::Device | ToastKind::Kernel | ToastKind::Ventoy => Some(Section::Usb),
            // The tool's own new version is the version on the About page.
            ToastKind::Maker => Some(Section::About),
            ToastKind::Signature | ToastKind::General => None,
        }
    }

    /// What a folded notice calls itself in the rail's head card.
    ///
    /// Shorter than [`ToastKind::switch_label`] and for a different reader: that
    /// one is a sentence about a switch, this one has to sit next to a 24px
    /// glyph in a 190px rail, and its job is to say *what the news is about* so
    /// that a click is worth making. The sentence the user actually read — which
    /// drive, which version — was on the notice itself; the card carries the
    /// same sentence as its hover tooltip.
    pub const fn folded_label(self) -> &'static str {
        match self {
            ToastKind::Device => "接入设备",
            ToastKind::Kernel => "PE 内核更新",
            ToastKind::Ventoy => "Ventoy 更新",
            ToastKind::Maker => "工具更新",
            ToastKind::Signature => "签名结果",
            ToastKind::General => "提示",
        }
    }
}

/// Which appearance the interface is drawn in.
///
/// [`ThemeMode::Auto`] is an *intent*, never a palette: the window always paints
/// one of the other two, and `Auto` means "whichever the desktop is currently
/// asking for". Storing the intent rather than the answer is what lets the
/// preference keep working after the system theme changes, which is the whole
/// point of the option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    /// Follow the desktop, and keep following it.
    #[default]
    Auto,
    Light,
    Dark,
}

impl ThemeMode {
    /// Every mode, in the order the design lists them.
    pub const ALL: [ThemeMode; 3] = [ThemeMode::Auto, ThemeMode::Light, ThemeMode::Dark];

    /// Segmented-control label.
    pub const fn label(self) -> &'static str {
        match self {
            ThemeMode::Auto => "跟随系统",
            ThemeMode::Light => "浅色",
            ThemeMode::Dark => "深色",
        }
    }

    /// Which palette to paint `system_prefers_dark` under this intent.
    ///
    /// The desktop's answer is passed in rather than read here so the core needs
    /// no registry to be tested — the front end is the only place with one.
    pub fn resolve(self, system_prefers_dark: bool) -> ThemeMode {
        match self {
            ThemeMode::Auto if system_prefers_dark => ThemeMode::Dark,
            ThemeMode::Auto => ThemeMode::Light,
            fixed => fixed,
        }
    }
}

/// Log verbosity written to the rotating log file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub const ALL: [LogLevel; 5] = [
        LogLevel::Error,
        LogLevel::Warn,
        LogLevel::Info,
        LogLevel::Debug,
        LogLevel::Trace,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LogLevel::Error => "仅错误",
            LogLevel::Warn => "警告",
            LogLevel::Info => "详细",
            LogLevel::Debug => "调试",
            LogLevel::Trace => "跟踪",
        }
    }
}

/// Size cap for the rotating log file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLimitMb {
    Mb5,
    Mb10,
    Mb20,
    Mb50,
}

impl LogLimitMb {
    pub const ALL: [LogLimitMb; 4] = [
        LogLimitMb::Mb5,
        LogLimitMb::Mb10,
        LogLimitMb::Mb20,
        LogLimitMb::Mb50,
    ];

    pub fn megabytes(self) -> u64 {
        match self {
            LogLimitMb::Mb5 => 5,
            LogLimitMb::Mb10 => 10,
            LogLimitMb::Mb20 => 20,
            LogLimitMb::Mb50 => 50,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LogLimitMb::Mb5 => "5 MB",
            LogLimitMb::Mb10 => "10 MB",
            LogLimitMb::Mb20 => "20 MB",
            LogLimitMb::Mb50 => "50 MB",
        }
    }

    pub fn from_megabytes(value: u64) -> LogLimitMb {
        match value {
            5 => LogLimitMb::Mb5,
            20 => LogLimitMb::Mb20,
            50 => LogLimitMb::Mb50,
            _ => LogLimitMb::Mb10,
        }
    }
}

/// Sidebar presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarStyle {
    /// Rounded card with an inset margin.
    #[default]
    Card,
    /// Flat panel that runs to the window edge.
    Plain,
}

/// Which of the four workspace screens is on show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// A page is on show and no job is active.
    #[default]
    Idle,
    /// A job is running.
    Running,
    /// A job finished successfully.
    Done,
    /// A job failed.
    Failed,
}

// --- Display ---------------------------------------------------------------
//
// Every option renders as the exact text the interface shows, so the front end
// can hand an enum straight to a dropdown or a label instead of keeping a second
// copy of the wording.

macro_rules! displayed_as_label {
    ($($type:ty),* $(,)?) => {
        $(
            impl std::fmt::Display for $type {
                fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    formatter.write_str(self.label())
                }
            }
        )*
    };
}

displayed_as_label!(
    PartitionMode,
    FsType,
    BootType,
    CertPlan,
    Engine,
    BootPlan,
    ChecksumAlgorithm,
    Section,
    LogLevel,
    LogLimitMb,
);

impl std::fmt::Display for ThemeMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.label())
    }
}

impl std::fmt::Display for SidebarStyle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            SidebarStyle::Card => "卡片",
            SidebarStyle::Plain => "通栏",
        })
    }
}

impl std::fmt::Display for JobKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.confirm_title())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mirrored_theme_modes_ignore_the_desktop() {
        // Choosing 浅色 or 深色 has to stay put even when the desktop disagrees;
        // that is what distinguishes the two fixed modes from 跟随系统.
        for system_dark in [false, true] {
            assert_eq!(ThemeMode::Light.resolve(system_dark), ThemeMode::Light);
            assert_eq!(ThemeMode::Dark.resolve(system_dark), ThemeMode::Dark);
        }
    }

    #[test]
    fn auto_follows_the_desktop_both_ways() {
        assert_eq!(ThemeMode::Auto.resolve(true), ThemeMode::Dark);
        assert_eq!(ThemeMode::Auto.resolve(false), ThemeMode::Light);

        // `Auto` is never the answer, only the question: a resolved mode is the
        // only thing the palette table is ever built from.
        for system_dark in [false, true] {
            assert_ne!(ThemeMode::Auto.resolve(system_dark), ThemeMode::Auto);
        }
    }

    #[test]
    fn every_theme_mode_is_reachable_from_the_settings_strip() {
        // The tab is built from `ALL`, so a mode missing from it would be a
        // stored value the page could never get back to.
        assert_eq!(ThemeMode::default(), ThemeMode::Auto);
        assert!(ThemeMode::ALL.contains(&ThemeMode::default()));
        assert_eq!(
            ThemeMode::ALL.map(ThemeMode::label),
            ["跟随系统", "浅色", "深色"]
        );
    }

    #[test]
    fn the_engine_list_follows_the_host_build() {
        use crate::os::WindowsVersion;

        // Windows 10 from 1703 onwards: all three, `diskpart` first.
        for build in [15_063, 19_041, 22_621] {
            let version = WindowsVersion::new(10, 0, build);
            assert_eq!(
                Engine::available_on(version),
                vec![Engine::Diskpart, Engine::Pecmd, Engine::Gdisk32],
                "build {build}"
            );
        }

        // Windows 10 1607 and earlier, and everything back to Windows 7: no
        // `diskpart`, because the layout has to shrink a mounted volume.
        for version in [
            WindowsVersion::new(10, 0, 14_393), // 1607
            WindowsVersion::new(10, 0, 10_586), // 1511
            WindowsVersion::new(6, 3, 9_600),   // 8.1
            WindowsVersion::new(6, 1, 7_601),   // 7
        ] {
            assert_eq!(
                Engine::available_on(version),
                vec![Engine::Pecmd, Engine::Gdisk32],
                "{version:?}"
            );
        }

        // A machine with no engine at all never happens, and `ALL` is what the
        // dropdown is built from, so the two must not drift apart.
        assert_eq!(Engine::ALL.len(), 3);
        assert_eq!(Engine::ALL[0], Engine::Diskpart);
    }

    #[test]
    fn an_engine_is_offered_only_when_its_program_is_really_there() {
        use crate::partition::ToolPaths;
        use std::path::PathBuf;

        // `diskpart` and `bcdedit` are the host's, and are named rather than
        // pathed. Asking whether the *name* exists is not the same question as
        // asking whether the program does — it answers for the current
        // directory — so the search has to be the one Windows would make.
        let bundled = ToolPaths::bundled();
        assert!(
            Engine::Diskpart.is_present(&bundled),
            "diskpart.exe is part of Windows"
        );

        let absent = ToolPaths {
            diskpart: PathBuf::from("no-such-diskpart-7b2e.exe"),
            pecmd: PathBuf::from(r"C:\no-such-directory\PECMD.EXE"),
            gdisk32: PathBuf::from(r"C:\no-such-directory\gdisk32.exe"),
            bcdedit: PathBuf::from("no-such-bcdedit-7b2e.exe"),
            ..ToolPaths::bundled()
        };
        // A stripped-down image that carries neither the program nor the
        // tool: nothing is offered, rather than a program that would fail to
        // start halfway through laying out a disk.
        for engine in [Engine::Diskpart, Engine::Pecmd, Engine::Gdisk32] {
            assert!(!engine.is_present(&absent), "{engine:?} claimed to be there");
        }
        assert_eq!(Engine::preferred_for(crate::os::detect(), &absent), None);
        assert!(
            Engine::preferred_for(crate::os::detect(), &bundled).is_some(),
            "this machine has to be able to build a disk with something"
        );
    }

    #[test]
    fn a_certificate_choice_writes_its_chains_in_a_fixed_order() {
        // 2011 first, always — so a drive made with one setting and re-made
        // with another keeps its EFI volumes in the same order.
        assert_eq!(CertPlan::DefaultPca2011.chains(), vec![false]);
        assert_eq!(CertPlan::NewCa2023.chains(), vec![true]);
        assert_eq!(CertPlan::MultiCert.chains(), vec![false, true]);
    }

    #[test]
    fn the_layout_decides_whether_there_is_an_efi_volume() {
        // `Single` keeps the boot files inside the data partition; the other
        // two put them on volumes of their own. Ventoy is not ours to lay out.
        assert!(!PartitionMode::Single.has_efi_volume());
        assert!(PartitionMode::Double.has_efi_volume());
        assert!(PartitionMode::Triple.has_efi_volume());
        assert!(!PartitionMode::Ventoy.has_efi_volume());
        assert!(PartitionMode::Ventoy.uses_internal_layout());
    }

    #[test]
    fn the_notice_timeout_steps_are_all_reachable_and_round_trip() {
        // The settings page is built from `ALL`, and the stored spelling is what
        // a configuration file carries, so the two have to agree: a step that
        // could not be read back would silently become 10 seconds on restart.
        assert_eq!(NoticeTimeout::default(), NoticeTimeout::TenSeconds);
        assert!(NoticeTimeout::ALL.contains(&NoticeTimeout::default()));

        for step in NoticeTimeout::ALL {
            assert_eq!(NoticeTimeout::parse(step.stored()), Some(step));
        }

        assert_eq!(NoticeTimeout::FiveSeconds.seconds(), Some(5.0));
        assert_eq!(NoticeTimeout::TenSeconds.seconds(), Some(10.0));
        // Not zero: "never" means no clock is armed at all, which is a different
        // thing from a clock that fires immediately.
        assert_eq!(NoticeTimeout::Never.seconds(), None);
    }

    #[test]
    fn every_kind_that_folds_names_the_row_it_folds_onto() {
        // One question, one answer: a kind that folds has to have somewhere to
        // fold *to*, or the window would have it leave the screen at the end of
        // its wait and say nothing about where it went. The two used to be
        // independent — `docks` and a caption for the strip — which is how the
        // caption could go unread for as long as the strip did.
        for kind in [
            ToastKind::Device,
            ToastKind::Kernel,
            ToastKind::Ventoy,
            ToastKind::Maker,
            ToastKind::Signature,
            ToastKind::General,
        ] {
            assert_eq!(
                kind.docks(),
                kind.docks_to().is_some(),
                "{kind:?} folds but has nowhere to fold to, or the reverse"
            );
        }

        // And the rows it names are rows that exist: a section outside the two
        // groups the rail draws would be an offer that folds into a box and
        // then has nowhere to send anyone. The box itself is always drawn — it
        // is in the head of the rail, not on a row — so what this is really
        // checking is that pressing it goes somewhere.
        for kind in ToastKind::SWITCHED {
            if let Some(section) = kind.docks_to() {
                assert!(
                    Section::PRODUCTION.contains(&section) || Section::PINNED.contains(&section),
                    "{kind:?} points at a row the rail does not draw"
                );
            }
        }

        // The two components and the drive are all about what is plugged in.
        assert_eq!(ToastKind::Device.docks_to(), Some(Section::Usb));
        assert_eq!(ToastKind::Kernel.docks_to(), Some(Section::Usb));
        assert_eq!(ToastKind::Ventoy.docks_to(), Some(Section::Usb));
    }

    #[test]
    fn the_settings_strip_lists_every_group_once_with_general_first() {
        // Five tabs, each labelled once. The page is driven by `ALL`, so a
        // duplicate would show two tabs that open the same card.
        assert_eq!(SettingsGroup::ALL.len(), 5);
        assert_eq!(
            SettingsGroup::ALL.map(SettingsGroup::label),
            ["通用", "外观", "设备", "通知", "日志"]
        );
        assert!(SettingsGroup::ALL.contains(&SettingsGroup::Notification));

        // 外观 and 界面 are one tab, and it is the *merged* one: six rows about
        // what the window looks like and how it is laid out. Written as an
        // assertion rather than left implicit because the merge is the kind of
        // thing a later change re-splits by accident, and a sixth tab would then
        // appear with half the rows in each.
        assert!(
            !SettingsGroup::ALL
                .iter()
                .any(|group| group.label() == "界面"),
            "the 界面 tab is back"
        );

        // 通用 leads, and it is what the page opens on: the row it was built for
        // — 制作方案 — decides what a job runs, and a tab that is not first is a
        // tab nobody finds.
        assert_eq!(SettingsGroup::ALL[0], SettingsGroup::General);
        assert_eq!(SettingsGroup::default(), SettingsGroup::General);
    }

    #[test]
    fn a_folded_notice_names_what_its_news_is_about() {
        // The rail's head card is 190px wide with a glyph in it, so the label
        // has to be a phrase and not a sentence. Every kind has one, the kinds
        // that fold included — the card is only ever drawn for those.
        for kind in ToastKind::SWITCHED {
            let label = kind.folded_label();
            assert!(!label.is_empty(), "{kind:?} has no folded label");
            assert!(
                label.chars().count() <= 10,
                "{kind:?}'s folded label is a sentence: {label}"
            );
        }
        assert_eq!(ToastKind::Device.folded_label(), "接入设备");
        assert_eq!(ToastKind::General.folded_label(), "提示");
    }
}
