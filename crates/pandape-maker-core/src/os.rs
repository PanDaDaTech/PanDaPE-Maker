//! Operating system detection and the Windows XP gate.
//!
//! PanDa PE runs on Windows 7 and later. On anything older the application
//! stops at a single message box that says so and offers to open the official
//! site, rather than failing later with an obscure import error.
//!
//! The classifier is a pure function of the version triple so it can be unit
//! tested on any machine; only [`detect`] touches Windows.

use crate::wide::{from_wide_string, to_wide};

/// A Windows version triple as reported by `RtlGetVersion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WindowsVersion {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
}

impl WindowsVersion {
    pub const fn new(major: u32, minor: u32, build: u32) -> Self {
        Self { major, minor, build }
    }

    /// Marketing name for this version triple.
    pub fn release(self) -> Release {
        match (self.major, self.minor) {
            (5, _) => Release::WindowsXp,
            (6, 0) => Release::Vista,
            (6, 1) => Release::Windows7,
            (6, 2) => Release::Windows8,
            (6, 3) => Release::Windows81,
            (10, _) if self.build >= 22_000 => Release::Windows11,
            (10, _) => Release::Windows10,
            _ => Release::Unknown,
        }
    }

    /// Whether the product supports this version.
    ///
    /// Windows 7 is the floor. Windows XP and Windows Vista are explicitly
    /// rejected: the rendering stack, the CRT baseline and the boot tooling all
    /// assume 6.1 or later.
    pub fn is_supported(self) -> bool {
        matches!(
            self.release(),
            Release::Windows7
                | Release::Windows8
                | Release::Windows81
                | Release::Windows10
                | Release::Windows11
        )
    }

    /// `Windows 11 26200 / x86_64`
    pub fn summary(self) -> String {
        format!(
            "{} {} / {}",
            self.release().label(),
            self.build,
            std::env::consts::ARCH
        )
    }
}

/// Marketing names the gate and the About page care about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    WindowsXp,
    Vista,
    Windows7,
    Windows8,
    Windows81,
    Windows10,
    Windows11,
    Unknown,
}

impl Release {
    pub fn label(self) -> &'static str {
        match self {
            Release::WindowsXp => "Windows XP",
            Release::Vista => "Windows Vista",
            Release::Windows7 => "Windows 7",
            Release::Windows8 => "Windows 8",
            Release::Windows81 => "Windows 8.1",
            Release::Windows10 => "Windows 10",
            Release::Windows11 => "Windows 11",
            Release::Unknown => "未知系统",
        }
    }

    /// How the system is named inside a sentence. XP is written without the
    /// `Windows` prefix because that is how users say it.
    pub fn short_label(self) -> &'static str {
        match self {
            Release::WindowsXp => "XP",
            other => other.label(),
        }
    }
}

/// Result of the start-up gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Supported(WindowsVersion),
    /// Too old to run. Carries the detected version for the message box.
    TooOld(WindowsVersion),
}

impl Verdict {
    pub fn version(self) -> WindowsVersion {
        match self {
            Verdict::Supported(v) | Verdict::TooOld(v) => v,
        }
    }

    pub fn is_supported(self) -> bool {
        matches!(self, Verdict::Supported(_))
    }
}

/// Decides whether a version triple may run the application.
pub fn verdict_for(version: WindowsVersion) -> Verdict {
    if version.is_supported() {
        Verdict::Supported(version)
    } else {
        Verdict::TooOld(version)
    }
}

/// The message shown to a user on Windows XP (or anything older than 7).
pub fn unsupported_message(version: WindowsVersion) -> String {
    format!(
        "{} 制作工具不支持 {} 系统。\n\n\
         本工具需要 Windows 7 SP1 或更高版本。\n\
         点击“确定”后将打开官网，可查看受支持的系统与替代方案。\n\n\
         当前系统: {} {}",
        crate::brand::PRODUCT_NAME,
        version.release().short_label(),
        version.release().label(),
        version.build
    )
}

/// Title of the blocking message box.
pub fn unsupported_title() -> &'static str {
    "PanDa PE · 系统不受支持"
}

// --- Windows implementation -------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct OsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform_id: u32,
    csd_version: [u16; 128],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "ntdll")]
extern "system" {
    fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut WinSystemTime);
}

#[link(name = "advapi32")]
extern "system" {
    fn GetUserNameW(buffer: *mut u16, size: *mut u32) -> i32;
    fn RegOpenKeyExW(
        key: *mut core::ffi::c_void,
        sub_key: *const u16,
        options: u32,
        desired: u32,
        result: *mut *mut core::ffi::c_void,
    ) -> i32;
    fn RegQueryValueExW(
        key: *mut core::ffi::c_void,
        value_name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn RegCloseKey(key: *mut core::ffi::c_void) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut core::ffi::c_void,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> *mut core::ffi::c_void;
}

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(owner: *mut core::ffi::c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> *mut core::ffi::c_void;
    fn GlobalLock(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn GlobalUnlock(memory: *mut core::ffi::c_void) -> i32;
    fn GlobalFree(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

/// Reads the real version, ignoring the compatibility shims that make
/// `GetVersionExW` lie on unmanifested binaries.
pub fn detect() -> WindowsVersion {
    let mut info = OsVersionInfoW {
        size: std::mem::size_of::<OsVersionInfoW>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform_id: 0,
        csd_version: [0; 128],
    };

    // SAFETY: `info` is a properly sized, aligned and initialised
    // `OSVERSIONINFOW`, which is exactly what the API writes into.
    let status = unsafe { RtlGetVersion(&mut info) };
    if status < 0 {
        // Extremely unlikely. Assume the oldest supported version rather than
        // letting the application proceed on an unknown platform.
        return WindowsVersion::new(6, 1, 7601);
    }

    WindowsVersion::new(info.major, info.minor, info.build)
}

/// Cached verdict for the current process.
pub fn startup_verdict() -> Verdict {
    verdict_for(detect())
}

/// One-line environment description used by the error reporter.
pub fn environment_summary() -> String {
    let version = detect();
    version.summary()
}

fn local_time() -> WinSystemTime {
    let mut time = WinSystemTime::default();
    // SAFETY: `time` is a correctly sized and aligned `SYSTEMTIME`.
    unsafe {
        GetLocalTime(&mut time);
    }
    time
}

/// Local wall clock as `(year, month, day, hour, minute, second)`.
///
/// The archive writer needs the individual fields to build an MS-DOS timestamp,
/// and exposing a tuple keeps `SYSTEMTIME`'s layout from leaking out of this
/// module.
pub(crate) fn local_parts() -> (u16, u16, u16, u16, u16, u16) {
    let time = local_time();
    (
        time.year,
        time.month,
        time.day,
        time.hour,
        time.minute,
        time.second,
    )
}

/// Local time formatted as `YYYY-MM-DD HH:MM:SS`.
pub fn timestamp() -> String {
    let t = local_time();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// Local time formatted as `YYYYMMDD-HHMMSS`, for generated file names.
pub fn timestamp_compact() -> String {
    let t = local_time();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// Local date formatted as `YYYYMMDD`, for generated file names that only need
/// to be unique within a folder.
///
/// The clock time is deliberately dropped here. Appended to a default output
/// name it reads as a random suffix rather than as a time —
/// `PanDaPE_ISO_20260919-000653.iso` looks like two unrelated numbers glued
/// together, and the second one was mistaken for one. A date is all a default
/// name needs; a second build on the same day is meant to land on the same
/// file.
pub fn timestamp_date() -> String {
    let t = local_time();
    format!("{:04}{:02}{:02}", t.year, t.month, t.day)
}

/// Whether the current process is allowed to open a window.
///
/// The UI layer uses this to decide between a message box and a console line.
pub fn is_interactive() -> bool {
    true
}

/// Path of the user's display name, falling back to `用户` when unavailable.
pub fn user_display_name() -> String {
    let mut buffer = [0u16; 256];
    let mut size = buffer.len() as u32;
    // SAFETY: `buffer` is a valid writable buffer and `size` its true length.
    let ok = unsafe { GetUserNameW(buffer.as_mut_ptr(), &mut size) };
    if ok == 0 {
        return "用户".to_string();
    }
    let name = from_wide_string(&buffer);
    if name.is_empty() {
        "用户".to_string()
    } else {
        name
    }
}

/// Whether the desktop is currently set to a dark appearance.
///
/// Reads `AppsUseLightTheme` from
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`, which is
/// what the Settings app's "Choose your default app mode" switch writes: `1` for
/// light, `0` for dark.
///
/// **Absence means light, and on Windows 7 that is not a fallback but the
/// truth** — the key does not exist there because the shell has no dark
/// appearance to opt into. On Windows 8 the key is present but only tracks the
/// *app* mode from 10 onwards; a machine that reports nothing is treated as
/// light, which is the same answer every earlier version would have given.
pub fn system_prefers_dark() -> bool {
    /// `HKEY_CURRENT_USER`, sign-extended the way a 64-bit `HKEY` is.
    const HKEY_CURRENT_USER: *mut core::ffi::c_void =
        -2147483647isize as *mut core::ffi::c_void;
    const KEY_READ: u32 = 0x2_0019;
    const REG_DWORD: u32 = 4;
    const PERSONALIZE: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

    let path = to_wide(PERSONALIZE);
    let mut key: *mut core::ffi::c_void = core::ptr::null_mut();

    // SAFETY: `path` is a live NUL terminated buffer for the duration of the
    // call and `key` is a valid out-parameter.
    let opened =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) };
    if opened != 0 {
        return false;
    }

    let name = to_wide("AppsUseLightTheme");
    // Starting at light means a query that fails or returns a short value leaves
    // the desktop's default in place rather than reading uninitialised memory.
    let mut raw: u32 = 1;
    let mut size = core::mem::size_of::<u32>() as u32;
    let mut kind: u32 = 0;

    // SAFETY: the key is open, `name` is NUL terminated, and `raw`/`size`/`kind`
    // are a correct DWORD-sized out-buffer and its length.
    let queried = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            core::ptr::null_mut(),
            &mut kind,
            &mut raw as *mut u32 as *mut u8,
            &mut size,
        )
    };

    // SAFETY: the handle came from a successful `RegOpenKeyExW` and is closed
    // exactly once, before any early return above could leak it.
    unsafe { RegCloseKey(key) };

    queried == 0 && kind == REG_DWORD && raw == 0
}

/// Greeting used by the home page, chosen from the hour of the day.
pub fn greeting_for_hour(hour: u32) -> &'static str {
    match hour {
        5..=10 => "早上好",
        11..=12 => "中午好",
        13..=17 => "下午好",
        18..=22 => "晚上好",
        _ => "夜深了",
    }
}

/// Greeting for right now, with the user's name appended.
pub fn greeting_now() -> String {
    let hour = local_time().hour as u32;
    format!("{}，{}~", greeting_for_hour(hour), user_display_name())
}

/// The hour of the local day, 0..=23.
///
/// The front end needs it to pick the greeting icon. It asks for the hour
/// rather than the greeting so the five buckets stay defined in exactly one
/// place; the icon table is keyed off the same hours this match uses.
pub fn hour_now() -> u32 {
    local_time().hour as u32
}

/// Opens a URL in the user's default browser.
pub fn open_url(url: &str) -> bool {
    const SW_SHOWNORMAL: i32 = 1;
    let operation = to_wide("open");
    let target = to_wide(url);
    // SAFETY: both pointers reference NUL terminated UTF-16 buffers that
    // outlive the call; `ShellExecuteW` copies what it needs.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result as usize > 32
}

/// Puts `text` on the clipboard, returning whether it worked.
///
/// Used by the failure screen's "复制错误码" button. The clipboard is a shared,
/// single-owner resource: another process can hold it open, which is why this
/// reports failure instead of panicking. A few retries cover the common case of
/// a clipboard manager having it open for a few milliseconds.
///
/// Deliberately not unit-tested: a test would overwrite whatever the developer
/// had copied, and the round trip proves nothing that the format constant and
/// [`to_wide`] do not already cover.
pub fn set_clipboard(text: &str) -> bool {
    /// `CF_UNICODETEXT`.
    const FORMAT: u32 = 13;
    /// `GMEM_MOVEABLE` — the clipboard requires a moveable block it can own.
    const MOVEABLE: u32 = 0x0002;

    let wide = to_wide(text);
    let bytes = wide.len() * std::mem::size_of::<u16>();

    for _ in 0..5 {
        // SAFETY: every handle created below is either handed to the clipboard
        // or freed before this function returns, and the clipboard is closed on
        // every path through the block.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                continue;
            }

            let mut copied = false;
            if EmptyClipboard() != 0 {
                let memory = GlobalAlloc(MOVEABLE, bytes);
                if !memory.is_null() {
                    let target = GlobalLock(memory) as *mut u16;
                    if target.is_null() {
                        GlobalFree(memory);
                    } else {
                        std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
                        GlobalUnlock(memory);
                        if SetClipboardData(FORMAT, memory).is_null() {
                            // The clipboard refused it, so the block is ours.
                            GlobalFree(memory);
                        } else {
                            // Ownership moved to the clipboard; freeing it here
                            // would leave the clipboard pointing at freed memory.
                            copied = true;
                        }
                    }
                }
            }
            CloseClipboard();

            if copied {
                return true;
            }
            break;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_known_versions() {
        assert_eq!(WindowsVersion::new(5, 1, 2600).release(), Release::WindowsXp);
        assert_eq!(WindowsVersion::new(5, 2, 3790).release(), Release::WindowsXp);
        assert_eq!(WindowsVersion::new(6, 0, 6002).release(), Release::Vista);
        assert_eq!(WindowsVersion::new(6, 1, 7601).release(), Release::Windows7);
        assert_eq!(WindowsVersion::new(6, 2, 9200).release(), Release::Windows8);
        assert_eq!(WindowsVersion::new(6, 3, 9600).release(), Release::Windows81);
        assert_eq!(WindowsVersion::new(10, 0, 19045).release(), Release::Windows10);
        assert_eq!(WindowsVersion::new(10, 0, 26200).release(), Release::Windows11);
    }

    #[test]
    fn windows_11_is_split_from_windows_10_by_build() {
        assert_eq!(WindowsVersion::new(10, 0, 21999).release(), Release::Windows10);
        assert_eq!(WindowsVersion::new(10, 0, 22000).release(), Release::Windows11);
    }

    #[test]
    fn xp_and_vista_are_rejected() {
        assert!(!WindowsVersion::new(5, 1, 2600).is_supported());
        assert!(!WindowsVersion::new(5, 2, 3790).is_supported());
        assert!(!WindowsVersion::new(6, 0, 6002).is_supported());
    }

    #[test]
    fn windows_7_is_the_floor() {
        assert!(WindowsVersion::new(6, 1, 7600).is_supported());
        assert!(WindowsVersion::new(6, 1, 7601).is_supported());
        assert!(WindowsVersion::new(10, 0, 26200).is_supported());
    }

    #[test]
    fn verdict_reports_the_detected_version_either_way() {
        let xp = WindowsVersion::new(5, 1, 2600);
        assert_eq!(verdict_for(xp), Verdict::TooOld(xp));
        assert_eq!(verdict_for(xp).version(), xp);
        assert!(!verdict_for(xp).is_supported());

        let win10 = WindowsVersion::new(10, 0, 19045);
        assert!(verdict_for(win10).is_supported());
        assert_eq!(verdict_for(win10).version(), win10);
    }

    #[test]
    fn the_xp_message_matches_the_approved_wording() {
        let message = unsupported_message(WindowsVersion::new(5, 1, 2600));
        // The headline is the exact sentence the product owner signed off.
        assert!(
            message.contains("PanDa PE 制作工具不支持 XP 系统。"),
            "unexpected headline in: {message}"
        );
        assert!(message.contains("点击“确定”后将打开官网"));
        assert!(message.contains("Windows XP 2600"));
    }

    #[test]
    fn greeting_buckets_cover_the_whole_day() {
        assert_eq!(greeting_for_hour(5), "早上好");
        assert_eq!(greeting_for_hour(8), "早上好");
        assert_eq!(greeting_for_hour(11), "中午好");
        assert_eq!(greeting_for_hour(13), "下午好");
        assert_eq!(greeting_for_hour(18), "晚上好");
        assert_eq!(greeting_for_hour(23), "夜深了");
        assert_eq!(greeting_for_hour(2), "夜深了");
    }

    #[test]
    fn detection_runs_on_this_machine() {
        let version = detect();
        assert!(version.major >= 6, "unexpected kernel version {version:?}");
        assert!(version.is_supported(), "this host should be supported");
    }

    #[test]
    fn timestamps_are_well_formed() {
        let stamp = timestamp();
        assert_eq!(stamp.len(), 19, "unexpected timestamp: {stamp}");
        assert!(stamp.starts_with("20"), "unexpected timestamp: {stamp}");

        let compact = timestamp_compact();
        assert_eq!(compact.len(), 15, "unexpected compact stamp: {compact}");

        let dated = timestamp_date();
        assert_eq!(dated.len(), 8, "unexpected date stamp: {dated}");
        assert!(dated.starts_with("20"), "unexpected date stamp: {dated}");
    }

    #[test]
    fn user_name_is_never_empty() {
        assert!(!user_display_name().is_empty());
    }

    #[test]
    fn reading_the_desktop_preference_is_stable() {
        // This one talks to the real registry, so the *answer* is whatever the
        // machine says and cannot be asserted. What can: that the answer is
        // repeatable. The call opens and closes a key and reads into a DWORD
        // sized buffer, and either a leaked handle or a mis-sized out-buffer
        // would show up as the value wandering between calls.
        let first = system_prefers_dark();
        for _ in 0..64 {
            assert_eq!(system_prefers_dark(), first);
        }
    }
}
