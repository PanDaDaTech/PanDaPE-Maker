//! Product identity and the outbound links the UI needs.
//!
//! Keeping these in one place means the XP gate, the About page and the crash
//! reporter can never disagree about where "the official site" is.

/// Shown in the title bar, the About page and every generated banner.
pub const PRODUCT_NAME: &str = "PanDa PE";

/// Upstream product description, used by the About page.
pub const PRODUCT_TAGLINE: &str = "启动盘制作工具";

/// Semantic version of the front end. Kept in sync with the workspace version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Official site. The XP gate and the About page both send users here.
pub const WEBSITE_URL: &str = "https://pandadatech.cn";

/// Where users file issues.
pub const ISSUES_URL: &str = "https://github.com/PanDaDaTech/PanDaPE-Maker/issues";

/// Open-source licence page.
pub const LICENSE_URL: &str = "https://github.com/PanDaDaTech/PanDaPE-Maker/blob/main/LICENSE";

/// Default label written to the USB data partition.
pub const DEFAULT_USB_LABEL: &str = "PanDaPE-USB";

/// Default label written to the generated ISO.
pub const DEFAULT_ISO_LABEL: &str = "PanDaPE-ISO";

/// Menu entry created by local mode.
pub const DEFAULT_LOCAL_MENU_NAME: &str = "PanDa PE";

/// Install directory created by local mode, relative to the system drive.
///
/// The UI shows the variable form (`%SystemDrive%\PanDaTech\PE`) so the design
/// is machine independent; [`crate::local::resolve_install_dir`] turns it into
/// a real path at runtime.
pub const LOCAL_INSTALL_SUBPATH: &str = r"PanDaTech\PE";

/// Relative path used when the system drive is not writable. Expanded against
/// `%ProgramData%` at runtime.
pub const LOCAL_INSTALL_SUBPATH_FALLBACK: &str = r"PanDaTech\PE";
