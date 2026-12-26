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
//! That subclass then earns its keep a second time. Devices being plugged in
//! and pulled out are announced by `WM_DEVICECHANGE`, which Windows broadcasts
//! to every top-level window — there is nothing to subscribe to, and no way to
//! ask for it from `DeviceIoControl`. iced owns the window procedure, so the
//! broadcast is invisible to the application; the hook is the one place it can
//! be caught. It raises a flag and says nothing else, because a window
//! procedure runs on the message thread and may not touch the session.
//!
//! One more thing is answered here, before the window exists rather than
//! after: **how big it opens**. The design size assumes a desktop, and
//! [`work_area`] plus [`fit_to`] are what keep the window inside a laptop
//! screen or a VM instead of opening taller than the display.
//!
//! The module is deliberately thin: every decision that can be a pure function
//! is one, so the behaviour is testable without a window.

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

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

/// Whether something has been plugged in or pulled out since this was last
/// asked.
///
/// A flag rather than a queue: the answer to either event is the same — look at
/// the drives again — so two arrivals in the same frame are one rescan, and an
/// event nobody got round to reading before the next one is not lost.
static DEVICE_CHANGE: AtomicBool = AtomicBool::new(false);

/// Takes the pending device-change flag, if there is one.
///
/// Swapping rather than reading is what makes this the whole handshake: the
/// caller either has a reason to rescan or has not, and either way there is
/// nothing left over for the next caller to find twice.
pub fn device_change_seen() -> bool {
    DEVICE_CHANGE.swap(false, Ordering::Relaxed)
}

// --- style arithmetic (pure, so it can be tested anywhere) ------------------

/// `WS_MAXIMIZEBOX`.
pub const WS_MAXIMIZEBOX: isize = 0x0001_0000;

/// `WS_CAPTION` (`WS_BORDER | WS_DLGFRAME`).
pub const WS_CAPTION: isize = 0x00C0_0000;

/// The style with the maximise box removed.
pub fn without_maximize_box(style: isize) -> isize {
    style & !WS_MAXIMIZEBOX
}

/// The style of a frameless window: neither maximise box nor caption bits.
pub fn frameless_style(style: isize) -> isize {
    without_maximize_box(style) & !WS_CAPTION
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

/// `WM_DEVICECHANGE`.
const WM_DEVICECHANGE: u32 = 0x0219;

/// `DBT_DEVNODES_CHANGED` — a device arrived or was removed.
///
/// The one `WM_DEVICECHANGE` code that needs no registration: Windows broadcasts
/// it to every top-level window, so it costs nothing to receive. The ones that
/// say *what* arrived — `DBT_DEVICEARRIVAL` with a volume or an interface —
/// are only delivered to a window that has called `RegisterDeviceNotification`
/// for the right class, and the answer here is "look at the drives again"
/// rather than "this particular volume arrived", so the cheap one is enough.
///
/// It is also broader in the useful direction: a card reader with nothing in it,
/// a phone switching between MTP modes, and a drive being pulled out all raise
/// it, and the rescan that follows tells the truth about all three.
fn is_device_change(message: u32, wparam: usize) -> bool {
    const DBT_DEVNODES_CHANGED: usize = 0x0007;

    message == WM_DEVICECHANGE && wparam == DBT_DEVNODES_CHANGED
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
    fn SystemParametersInfoW(action: u32, param: u32, value: *mut c_void, win_ini: u32) -> i32;
    fn GetDC(window: Hwnd) -> Hdc;
    fn ReleaseDC(window: Hwnd, dc: Hdc) -> i32;
}

/// A device context. Only ever passed back to [`ReleaseDC`] here.
type Hdc = *mut c_void;

#[link(name = "gdi32")]
extern "system" {
    fn GetDeviceCaps(dc: Hdc, index: i32) -> i32;
}

/// `SPI_GETWORKAREA` — the desktop minus the taskbar.
const SPI_GETWORKAREA: u32 = 0x0030;
/// `LOGPIXELSX` — dots per inch on the display, asked of the screen DC.
const LOGPIXELSX: i32 = 88;
/// The DPI every measurement in this program is written against.
const REFERENCE_DPI: i32 = 96;

/// The primary monitor's work area, in **logical** pixels — the unit
/// `window::Settings` speaks.
///
/// Without this the window opens at its design size whatever the screen:
/// 1020×716 logical is 1275×895 physical at 125%, which is taller than a
/// 768-line display, so on a VM the window comes up with its bottom edge below
/// the taskbar. `None` when Win32 cannot answer, and the caller then keeps the
/// design size.
pub fn work_area() -> Option<(f32, f32)> {
    let mut rect = Rect::default();
    // SAFETY: `rect` is a live, correctly typed `RECT` for the duration of the
    // call, which is what `SPI_GETWORKAREA` writes into.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            &mut rect as *mut Rect as *mut c_void,
            0,
        )
    };
    if ok == 0 {
        return None;
    }

    let width = (rect.right - rect.left) as f32;
    let height = (rect.bottom - rect.top) as f32;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }

    let scale = system_scale();
    Some((width / scale, height / scale))
}

/// The system DPI as a multiplier, read off the screen's device context.
///
/// `GetDpiForSystem` would be cleaner but only exists from Windows 10 1607;
/// this program also ships for 7, and the device-context answer has been there
/// since 2000 — which is why this is `gdi32` rather than the newer entry point.
fn system_scale() -> f32 {
    // SAFETY: a null window asks for the screen DC, which `ReleaseDC` is then
    // given back. Both handles are only used inside this block.
    unsafe {
        let dc = GetDC(core::ptr::null_mut());
        if dc.is_null() {
            return 1.0;
        }
        let dpi = GetDeviceCaps(dc, LOGPIXELSX);
        ReleaseDC(core::ptr::null_mut(), dc);
        if dpi > 0 {
            dpi as f32 / REFERENCE_DPI as f32
        } else {
            1.0
        }
    }
}

/// How big to open the window, and how small it is allowed to get.
///
/// The design size when the screen has room for it *and* a margin around it —
/// a window that touches every edge reads as maximised, and this one cannot be
/// maximised on purpose. On a smaller screen the window takes the available
/// space minus that margin, and if even the minimum does not fit, the minimum
/// comes down to what the screen has: refusing to open smaller than a size the
/// display cannot hold is how the window ends up taller than the desktop.
pub fn fit_to(design: f32, min: f32, available: f32) -> f32 {
    const MARGIN: f32 = 48.0;
    const SHARE: f32 = 0.94;

    if available >= design + MARGIN {
        design
    } else if available * SHARE >= min {
        (available * SHARE).round()
    } else if available >= min {
        min
    } else {
        available.floor().max(320.0)
    }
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

/// Marks the process DPI-aware before any window, font or work-area query.
///
/// The executable manifest also declares `<dpiAware>true</dpiAware>` and
/// PerMonitorV2, which handles the process from creation time. Calling this at
/// the top of `main` covers the case where the manifest could not be embedded
/// (`rc.exe` missing on a build machine): without it winit only sets DPI
/// awareness later inside `EventLoop` creation, so an early `work_area()` query
/// reads a virtualised 96-DPI rectangle and misfits the window on a 125%/150%
/// display.
pub fn ensure_dpi_aware() {
    unsafe fn call_in(dll: &str, proc: &[u8]) -> *mut c_void {
        let name = crate::wide::to_wide(dll);
        // SAFETY: `name` is NUL-terminated UTF-16 and `proc` is NUL-terminated.
        unsafe {
            let module = LoadLibraryW(name.as_ptr());
            if module.is_null() {
                return core::ptr::null_mut();
            }
            GetProcAddress(module, proc.as_ptr())
        }
    }

    type SetContext = unsafe extern "system" fn(isize) -> i32;
    type SetAwareness = unsafe extern "system" fn(i32) -> i32;
    type SetDpiAware = unsafe extern "system" fn() -> i32;

    unsafe {
        // Windows 10 1703+: PerMonitorV2 (-4).
        let p = call_in("user32.dll", b"SetProcessDpiAwarenessContext\0");
        if !p.is_null() {
            let f: SetContext = core::mem::transmute(p);
            if f(-4) != 0 {
                return;
            }
        }
        // Windows 8.1+: PROCESS_PER_MONITOR_DPI_AWARE (2). E_ACCESSDENIED means
        // it is already set (for example by the manifest), which is fine too.
        let p = call_in("shcore.dll", b"SetProcessDpiAwareness\0");
        if !p.is_null() {
            let f: SetAwareness = core::mem::transmute(p);
            let hr = f(2);
            if hr == 0 || hr == 0x8007_0005u32 as i32 {
                return;
            }
        }
        // Windows Vista / 7: system DPI awareness.
        let p = call_in("user32.dll", b"SetProcessDPIAware\0");
        if !p.is_null() {
            let f: SetDpiAware = core::mem::transmute(p);
            f();
        }
    }
}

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

/// Drops every request to maximise, and notes that a device came or went.
///
/// `WM_SYSCOMMAND`/`SC_MAXIMIZE` is swallowed; everything else — including the
/// non-client button messages winit sends to start a drag — is passed on
/// untouched.
///
/// The device flag is raised *and* the message is passed on, unlike the
/// maximise command: this procedure is not the one that answers it, and
/// swallowing a broadcast every window in the process receives would be a
/// strange thing to do on the strength of a hook that is only here to take a
/// title-bar button away.
extern "system" fn guarded_proc(
    window: Hwnd,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if is_maximize_command(message, wparam) || message == WM_NCLBUTTONDBLCLK {
        return 0;
    }

    if is_device_change(message, wparam) {
        DEVICE_CHANGE.store(true, Ordering::Relaxed);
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
        SetWindowLongPtrW(window, GWL_STYLE, frameless_style(style));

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
    fn frameless_style_removes_caption_and_maximize_and_keeps_thickframe() {
        const WS_THICKFRAME: isize = 0x0004_0000;
        let style = 0x16CF_0000_isize;
        let stripped = frameless_style(style);
        assert_eq!(stripped & (WS_CAPTION | WS_MAXIMIZEBOX), 0);
        assert_eq!(stripped & WS_THICKFRAME, WS_THICKFRAME);
        assert_eq!(frameless_style(stripped), stripped);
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
    fn the_window_shrinks_when_the_screen_cannot_hold_the_design() {
        // Plenty of room: the design size, no bigger.
        assert_eq!(fit_to(1020.0, 960.0, 1920.0), 1020.0);
        // Room, but not the margin: 94% of what is there.
        assert_eq!(fit_to(1020.0, 960.0, 1060.0), 996.0);
        // Not even 94% clears the floor — the floor still fits, so keep it.
        assert_eq!(fit_to(1020.0, 960.0, 1000.0), 960.0);
        // A screen smaller than the floor itself (a 125% 768-line VM): take
        // the screen, because a floor the display cannot hold is not a floor.
        assert_eq!(fit_to(716.0, 640.0, 582.0), 582.0);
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

    #[test]
    fn only_the_nodes_changed_broadcast_counts_as_a_device_change() {
        // The three codes Windows can send in the same message mean different
        // things, and two of them arrive only for a window that registered for
        // the class in question. Matching the wrong one would either rescan on
        // nothing or miss the event entirely.
        const WM_DEVICECHANGE: u32 = 0x0219;
        const DBT_DEVICEARRIVAL: usize = 0x8000;
        const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;
        const DBT_DEVNODES_CHANGED: usize = 0x0007;

        assert!(is_device_change(WM_DEVICECHANGE, DBT_DEVNODES_CHANGED));
        assert!(!is_device_change(WM_DEVICECHANGE, DBT_DEVICEARRIVAL));
        assert!(!is_device_change(WM_DEVICECHANGE, DBT_DEVICEREMOVECOMPLETE));

        // And nothing else in the message stream is mistaken for it.
        assert!(!is_device_change(0x0112, DBT_DEVNODES_CHANGED));
        assert!(!is_device_change(0x0000, 0));
    }

    #[test]
    fn the_device_flag_is_taken_exactly_once() {
        // The whole handshake: whoever asks gets the answer, and nobody is told
        // twice about the same event.
        let _ = device_change_seen();

        assert!(!device_change_seen(), "nothing has happened yet");
        DEVICE_CHANGE.store(true, Ordering::Relaxed);
        assert!(device_change_seen());
        assert!(!device_change_seen(), "the second reader has nothing to do");
    }
}
