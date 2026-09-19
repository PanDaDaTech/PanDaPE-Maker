//! The parts of the window that only Win32 can arrange.
//!
//! iced describes a window declaratively and stops there: `window::Settings`
//! has no `maximizable` field, and `decorations: false` only removes the
//! *painted* caption — the window still carries `WS_MAXIMIZEBOX`. That single
//! style bit is what let `Win+↑`, a drag to the top of the screen and the
//! system menu maximise a window that was designed to have exactly one size,
//! and nothing in the view can take it away.
//!
//! Two adjustments are needed, and both have to happen after the window
//! exists:
//!
//! * **Maximising is removed for good.** The style bit goes, and the window
//!   procedure is subclassed so a `WM_SYSCOMMAND`/`SC_MAXIMIZE` that arrives
//!   anyway is dropped. The style bit is what Windows' own commands consult,
//!   which is why it is the first half; the subclass covers the rest.
//! * **Windows 11 rounds the frame.** `DwmSetWindowAttribute` with
//!   `DWMWA_WINDOW_CORNER_PREFERENCE` is a request only Windows 11 honours —
//!   every earlier version answers `E_INVALIDARG`, which is exactly the
//!   "rounded on 11, square everywhere else" the design asks for, so this
//!   needs no version check.
//!
//! The module is deliberately thin: every decision that can be a pure function
//! is one, so the behaviour is testable without a window.

use core::ffi::c_void;
use core::sync::atomic::{AtomicIsize, Ordering};

/// What [`adopt`] managed to arrange.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Applied {
    /// A top-level window belonging to this process was found.
    pub window_found: bool,
    /// `WS_MAXIMIZEBOX` is gone and the window procedure is guarded.
    pub maximise_disabled: bool,
    /// The DWM accepted the rounded-corner request. Windows 11 only.
    pub rounded_corners: bool,
}

/// The window procedure this one replaced, so messages can be passed on.
static ORIGINAL_PROC: AtomicIsize = AtomicIsize::new(0);

// --- style arithmetic (pure, so it can be tested anywhere) ------------------

/// `WS_MAXIMIZEBOX`.
pub const WS_MAXIMIZEBOX: isize = 0x0001_0000;

/// The style with the maximise box removed.
pub fn without_maximize_box(style: isize) -> isize {
    style & !WS_MAXIMIZEBOX
}

/// Whether a message is a request to maximise.
///
/// `WM_SYSCOMMAND` carries the command in the low four bits of `wparam`, which
/// the documentation asks callers to mask off before comparing.
pub fn is_maximize_command(message: u32, wparam: usize) -> bool {
    const WM_SYSCOMMAND: u32 = 0x0112;
    const SC_MAXIMIZE: usize = 0xF030;
    const SC_MASK: usize = 0xFFF0;

    message == WM_SYSCOMMAND && (wparam & SC_MASK) == SC_MAXIMIZE
}

// --- Win32 ------------------------------------------------------------------

/// A Win32 window handle.
///
/// Spelled out rather than imported so this module keeps its zero-dependency
/// rule; public because [`main_window`] hands one to the front end.
pub type Hwnd = *mut c_void;
type WindowProc = extern "system" fn(Hwnd, u32, usize, isize) -> isize;

#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(callback: extern "system" fn(Hwnd, isize) -> i32, param: isize) -> i32;
    fn GetWindowThreadProcessId(window: Hwnd, process: *mut u32) -> u32;
    fn GetCurrentProcessId() -> u32;
    fn IsWindowVisible(window: Hwnd) -> i32;
    fn GetWindowRect(window: Hwnd, rect: *mut Rect) -> i32;
    fn GetWindowLongPtrW(window: Hwnd, index: i32) -> isize;
    fn SetWindowLongPtrW(window: Hwnd, index: i32, value: isize) -> isize;
    fn SetWindowPos(
        window: Hwnd,
        after: Hwnd,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn CallWindowProcW(
        previous: isize,
        window: Hwnd,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
}

// `dwmapi` ships with every supported system, but the call is only needed on
// Windows 11, so the entry point is resolved by hand rather than linked: the
// GNU self-contained toolchain used for the Windows 7 build has no import
// library for it, and a hard import would then fail the link (or, worse, the
// load) on a machine that never needed it.
#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

type DwmSetWindowAttributeFn =
    extern "system" fn(Hwnd, u32, *const c_void, u32) -> i32;

/// Cached `DwmSetWindowAttribute`, or zero when it cannot be resolved.
static DWM_SET_WINDOW_ATTRIBUTE: AtomicIsize = AtomicIsize::new(0);

/// `DwmSetWindowAttribute` from `dwmapi.dll`, loaded on first use.
fn dwm_set_window_attribute() -> Option<DwmSetWindowAttributeFn> {
    /// Resolved once and then reused; a null result is not cached, because a
    /// failure here is a missing DLL rather than a permanent condition.
    fn resolve() -> Option<DwmSetWindowAttributeFn> {
        let module_name = crate::wide::to_wide("dwmapi.dll");

        // SAFETY: `module_name` is a NUL-terminated UTF-16 buffer that outlives
        // the call. `GetProcAddress` is given a NUL-terminated byte string. The
        // returned pointer is a `DwmSetWindowAttribute` and is transmuted back
        // to that signature.
        unsafe {
            let module = LoadLibraryW(module_name.as_ptr());
            if module.is_null() {
                return None;
            }

            let address = GetProcAddress(
                module,
                b"DwmSetWindowAttribute\0".as_ptr() as *const u8,
            );
            if address.is_null() {
                return None;
            }

            // The library is intentionally never released: the pointer has to
            // stay valid for the lifetime of the process.
            Some(core::mem::transmute::<
                *mut c_void,
                DwmSetWindowAttributeFn,
            >(address))
        }
    }

    let cached = DWM_SET_WINDOW_ATTRIBUTE.load(Ordering::Relaxed);
    if cached != 0 {
        // SAFETY: only ever stored by `resolve` below, from a real
        // `DwmSetWindowAttribute`.
        return Some(unsafe {
            core::mem::transmute::<isize, DwmSetWindowAttributeFn>(cached)
        });
    }

    let resolved = resolve();
    if let Some(function) = resolved {
        DWM_SET_WINDOW_ATTRIBUTE.store(function as isize, Ordering::Relaxed);
    }
    resolved
}

/// `GWL_STYLE`.
const GWL_STYLE: i32 = -16;
/// `GWLP_WNDPROC`.
const GWLP_WNDPROC: i32 = -4;

/// `DWMWA_WINDOW_CORNER_PREFERENCE`.
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
/// `DWMWCP_ROUND`.
const DWMWCP_ROUND: i32 = 2;

/// `SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED`.
const REFRAME: u32 = 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020;

/// `WM_NCLBUTTONDBLCLK` — the double click that maximises a titled window.
const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;

/// Largest visible top-level window owned by this process.
///
/// Looking the window up by owner rather than by title keeps this working
/// whatever the product happens to be called. There is only ever one
/// candidate: the application window dwarfs the helper windows that winit and
/// the input stack create.
///
/// Public because it is also how the front end finds the button to draw a
/// progress bar on: `ITaskbarList3` takes a window handle, and iced does not
/// hand one out. See [`adopt`] for the other caller.
pub fn main_window() -> Hwnd {
    /// Smallest width that can plausibly be the application window.
    const MIN_WIDTH: i32 = 400;

    static mut BEST: isize = 0;
    static mut BEST_AREA: i64 = 0;

    extern "system" fn visit(window: Hwnd, _: isize) -> i32 {
        // SAFETY: `visit` runs on this thread, inside `EnumWindows`, and the
        // two statics are written nowhere else while it does.
        unsafe {
            let mut owner = 0u32;
            GetWindowThreadProcessId(window, &mut owner);
            if owner != GetCurrentProcessId() || IsWindowVisible(window) == 0 {
                return 1;
            }

            let mut rect = Rect::default();
            if GetWindowRect(window, &mut rect) == 0 {
                return 1;
            }

            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width < MIN_WIDTH || height <= 0 {
                return 1;
            }

            let area = i64::from(width) * i64::from(height);
            if area > BEST_AREA {
                BEST_AREA = area;
                BEST = window as isize;
            }
        }
        1
    }

    // SAFETY: both statics are reset before the enumeration and read after it.
    unsafe {
        BEST = 0;
        BEST_AREA = 0;
        EnumWindows(visit, 0);
        BEST as Hwnd
    }
}

/// Drops every request to maximise.
///
/// `WM_SYSCOMMAND`/`SC_MAXIMIZE` is swallowed; everything else — including the
/// non-client button messages winit sends to start a drag — is passed on
/// untouched.
extern "system" fn guarded_proc(
    window: Hwnd,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if is_maximize_command(message, wparam) || message == WM_NCLBUTTONDBLCLK {
        return 0;
    }

    let previous = ORIGINAL_PROC.load(Ordering::Relaxed);
    if previous == 0 {
        return 0;
    }

    // SAFETY: `previous` is the window procedure this one replaced, and is
    // still the live handler for every message that reaches this point.
    unsafe { CallWindowProcW(previous, window, message, wparam, lparam) }
}

/// Takes the maximise box away and asks DWM for rounded corners.
///
/// Called once the window exists. Safe to call again: both halves are
/// idempotent, and a second call reports what the first one already arranged.
pub fn adopt() -> Applied {
    let window = main_window();
    if window.is_null() {
        return Applied::default();
    }

    let mut applied = Applied {
        window_found: true,
        ..Applied::default()
    };

    // SAFETY: `window` is a live top-level window owned by this process, and
    // every call below is given the arguments its documentation asks for.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_STYLE);
        SetWindowLongPtrW(window, GWL_STYLE, without_maximize_box(style));

        let previous = GetWindowLongPtrW(window, GWLP_WNDPROC);
        if previous != 0 && previous != guarded_proc as WindowProc as isize {
            ORIGINAL_PROC.store(previous, Ordering::Relaxed);
            SetWindowLongPtrW(window, GWLP_WNDPROC, guarded_proc as WindowProc as isize);
        }
        applied.maximise_disabled = true;

        let corner = DWMWCP_ROUND;
        applied.rounded_corners = dwm_set_window_attribute().is_some_and(
            |set_attribute| {
                set_attribute(
                    window,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &corner as *const i32 as *const c_void,
                    core::mem::size_of::<i32>() as u32,
                ) == 0
            },
        );

        // The corner preference is a property of the frame, so DWM has to be
        // told the frame changed before it takes effect.
        SetWindowPos(window, core::ptr::null_mut(), 0, 0, 0, 0, REFRAME);
    }

    applied
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_maximize_box_is_the_only_style_bit_touched() {
        let style = 0x16CF_0000_isize;
        let stripped = without_maximize_box(style);
        assert_eq!(stripped & WS_MAXIMIZEBOX, 0);
        assert_eq!(style & !stripped, WS_MAXIMIZEBOX);
    }

    #[test]
    fn stripping_is_idempotent_and_keeps_a_plain_window_alone() {
        assert_eq!(without_maximize_box(0x00CF_0000), 0x00CE_0000);
        assert_eq!(
            without_maximize_box(without_maximize_box(0x00CF_0000)),
            0x00CE_0000
        );
        assert_eq!(without_maximize_box(0), 0);
    }

    #[test]
    fn only_the_maximize_command_is_matched() {
        const WM_SYSCOMMAND: u32 = 0x0112;
        const SC_MAXIMIZE: usize = 0xF030;
        const SC_RESTORE: usize = 0xF120;
        const SC_MINIMIZE: usize = 0xF020;

        assert!(is_maximize_command(WM_SYSCOMMAND, SC_MAXIMIZE));
        // The low four bits are a hint the system may set.
        assert!(is_maximize_command(WM_SYSCOMMAND, SC_MAXIMIZE | 0x0003));
        assert!(!is_maximize_command(WM_SYSCOMMAND, SC_RESTORE));
        assert!(!is_maximize_command(WM_SYSCOMMAND, SC_MINIMIZE));
        assert!(!is_maximize_command(0x0001, SC_MAXIMIZE));
    }
}
