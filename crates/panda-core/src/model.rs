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
    /// UD + data partition.
    Double,
    /// UD + EFI + data partition.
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
            PartitionMode::Double => "双分区: UD + 数据区，启动兼容性最好",
            PartitionMode::Triple => "三分区: UD + EFI + 数据区，UEFI 与 BIOS 都能启动",
            PartitionMode::Ventoy => "Ventoy：可放多个 ISO 直接启动，无需重复制作",
        }
    }

    /// Ventoy manages its own layout, so the file-system and boot-mode rows are
    /// not offered in that mode.
    pub fn uses_internal_layout(self) -> bool {
        matches!(self, PartitionMode::Ventoy)
    }

    /// Only the three-partition layout exposes the legacy boot-mode selector.
    pub fn exposes_boot_mode(self) -> bool {
        matches!(self, PartitionMode::Triple)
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
                 两条证书链写在同一个 EFI 分区里，启动时由菜单选择，不需要为它多分一个区。"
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
        }
    }

    /// Failure headline shown by the error screen.
    pub fn failure_title(self) -> &'static str {
        match self {
            JobKind::BuildIso => "生成失败",
            _ => "制作失败",
        }
    }

    /// Whether the confirmation dialog counts down before the primary button
    /// unlocks. The two Ventoy dialogs deliberately do not.
    pub fn uses_countdown(self) -> bool {
        !matches!(self, JobKind::VentoyUpdate)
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
    #[default]
    Appearance,
    Interface,
    Device,
    Logging,
}

impl SettingsGroup {
    /// Every group, in tab order.
    pub const ALL: [SettingsGroup; 4] = [
        SettingsGroup::Appearance,
        SettingsGroup::Interface,
        SettingsGroup::Device,
        SettingsGroup::Logging,
    ];

    /// Tab title.
    pub const fn label(self) -> &'static str {
        match self {
            SettingsGroup::Appearance => "外观",
            SettingsGroup::Interface => "界面",
            SettingsGroup::Device => "设备",
            SettingsGroup::Logging => "日志",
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

/// What the collapsed sidebar shows under each icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FoldText {
    /// Icon on top, label underneath. The default.
    #[default]
    Show,
    /// Icon only; the current section name moves to the bottom of the rail.
    Hide,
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

impl std::fmt::Display for FoldText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            FoldText::Show => "显示",
            FoldText::Hide => "隐藏",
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
}
