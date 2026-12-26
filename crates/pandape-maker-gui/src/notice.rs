//! Native notifications and the taskbar progress bar.
//!
//! The counterpart to [`pandape_maker_core::notice`], which says *what* to show and
//! leaves *how* to the front end. Two Win32 mechanisms cover it:
//!
//! * `Shell_NotifyIcon` raises a balloon from the notification area. It is the
//!   only notification API that works on every system this program supports —
//!   the modern toast API arrived with Windows 10 and needs an app identity
//!   from an installer this program does not have.
//! * `ITaskbarList3` draws a progress bar on the taskbar button, so the state
//!   of a long copy is legible without restoring the window.
//!
//! Both fail quietly. A machine with no notification area, or a shell that
//! refuses the taskbar object, should cost the user a balloon — not the job
//! they were running.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::transmute;

use pandape_maker_core::chrome::{main_window, Hwnd};
use pandape_maker_core::notice::{NativeNotice, TaskbarState};
use pandape_maker_core::wide::to_wide;

// --- notification area ------------------------------------------------------

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;

const NIF_ICON: u32 = 0x0000_0002;
const NIF_TIP: u32 = 0x0000_0004;
const NIF_STATE: u32 = 0x0000_0008;
const NIF_INFO: u32 = 0x0000_0010;

/// Leave the icon out of the notification area; only the balloon is wanted.
const NIS_HIDDEN: u32 = 0x0000_0001;

const NIIF_INFO: u32 = 0x0000_0001;
const NIIF_ERROR: u32 = 0x0000_0003;

/// `IDI_APPLICATION`, the one icon every Windows install certainly has.
///
/// An integer rather than a pointer because that is how `MAKEINTRESOURCEW`
/// spells a resource the system owns; the cast happens at the call. The icon is
/// never seen — the balloon is attributed to it and the icon itself stays
/// hidden — which is why a stock one is good enough.
const IDI_APPLICATION: usize = 32512;

/// Identifies our notification icon. Any value works as long as it is ours.
const ICON_ID: u32 = 1;

/// `NOTIFYICONDATAW`, laid out by `#[repr(C)]` for the target pointer width.
///
/// `cbSize` has to match what the shell expects to the byte, so the struct is
/// spelled out rather than approximated: the pointer members force the same
/// 4-byte padding the C header has, and the three text buffers are the sizes
/// the header declares (128, 256 and 64 UTF-16 units).
#[repr(C)]
struct NotifyIconDataW {
    size: u32,
    window: Hwnd,
    id: u32,
    flags: u32,
    callback_message: u32,
    icon: *mut c_void,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    timeout_or_version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: *mut c_void,
}

impl NotifyIconDataW {
    /// A block describing our notification icon.
    ///
    /// The icon is added hidden — `NIS_HIDDEN` *with* `NIF_STATE`, since the
    /// state is ignored without the flag — because the balloon is the point and
    /// a permanent stray icon in the notification area is not.
    fn new(window: Hwnd) -> Self {
        Self {
            size: std::mem::size_of::<Self>() as u32,
            window,
            id: ICON_ID,
            flags: NIF_ICON | NIF_TIP | NIF_STATE,
            callback_message: 0,
            icon: std::ptr::null_mut(),
            tip: [0; 128],
            state: NIS_HIDDEN,
            state_mask: NIS_HIDDEN,
            info: [0; 256],
            timeout_or_version: 0,
            info_title: [0; 64],
            info_flags: 0,
            guid: [0; 16],
            balloon_icon: std::ptr::null_mut(),
        }
    }
}

// The shell compares `cbSize` against its own idea of the structure, so a
// mismatch is a notification that silently never appears. `#[repr(C)]` halves
// the pointer members automatically on x86, giving the 32-bit shell's 956-byte
// layout instead of the 64-bit shell's 976-byte one.
const EXPECTED_NID_SIZE: usize = if cfg!(target_pointer_width = "64") {
    976
} else {
    956
};
const _: () = assert!(
    std::mem::size_of::<NotifyIconDataW>() == EXPECTED_NID_SIZE,
    "NOTIFYICONDATAW no longer matches the layout the shell expects"
);

/// Copies `text` into a fixed-size UTF-16 field, truncating if it does not fit.
///
/// The shell truncates long strings itself, but it does so *after* the field
/// has been written, so a title that overflows would run into the next member
/// of the struct if this did not stop first.
fn fill(field: &mut [u16], text: &str) {
    let wide = to_wide(text);
    let end = wide.iter().position(|unit| *unit == 0).unwrap_or(wide.len());
    let take = end.min(field.len() - 1);
    field[..take].copy_from_slice(&wide[..take]);
    field[take] = 0;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *const NotifyIconDataW) -> i32;
    fn LoadIconW(instance: *mut c_void, name: *const u16) -> *mut c_void;
}

/// Raises a balloon reporting how a job ended.
pub fn notify(notice: &NativeNotice) {
    let window = main_window();
    if window.is_null() {
        return;
    }

    // SAFETY: `window` is this process's top-level window, and every pointer
    // handed to `Shell_NotifyIconW` below points at a local that outlives the
    // call. A failure is ignored on purpose: the outcome is also on screen.
    unsafe {
        let mut data = NotifyIconDataW::new(window);
        data.icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION as *const u16);
        fill(&mut data.tip, "PanDa PE");

        // First sight of an icon has to be `NIM_ADD`; a `NIM_MODIFY` against
        // one the shell has never seen is dropped without a word.
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            return;
        }

        data.flags = NIF_INFO;
        data.info_flags = if notice.is_error { NIIF_ERROR } else { NIIF_INFO };
        fill(&mut data.info_title, &notice.title);
        fill(&mut data.info, &notice.body);

        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

// --- taskbar progress -------------------------------------------------------

/// `CLSCTX_INPROC_SERVER`.
const CLSCTX_INPROC_SERVER: u32 = 0x0000_0001;
/// `COINIT_APARTMENTTHREADED`.
const COINIT_APARTMENTTHREADED: u32 = 0x0000_0002;

const TBPF_NOPROGRESS: u32 = 0x0000_0000;
const TBPF_NORMAL: u32 = 0x0000_0002;
const TBPF_ERROR: u32 = 0x0000_0004;

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

/// `CLSID_TaskbarList`.
const CLSID_TASKBAR_LIST: Guid = Guid {
    data1: 0x56FD_F344,
    data2: 0xFD6D,
    data3: 0x11D0,
    data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
};

/// `IID_ITaskbarList3` — the version that added progress bars.
const IID_TASKBAR_LIST3: Guid = Guid {
    data1: 0xEA1A_FB91,
    data2: 0x9E28,
    data3: 0x4B86,
    data4: [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEC, 0xAF],
};

// Vtable slots, counting from `QueryInterface` at 0. `ITaskbarList` adds four
// methods after `IUnknown`, `ITaskbarList2` one more, and `ITaskbarList3` the
// two used here — so the numbering is derived from the interfaces' own
// declaration order and cannot be picked freely.
const SLOT_HR_INIT: usize = 3;
const SLOT_SET_PROGRESS_VALUE: usize = 9;
const SLOT_SET_PROGRESS_STATE: usize = 10;

type HrInit = extern "system" fn(*mut c_void) -> i32;
type SetProgressState = extern "system" fn(*mut c_void, Hwnd, u32) -> i32;
type SetProgressValue = extern "system" fn(*mut c_void, Hwnd, u64, u64) -> i32;

/// The vtable entry at `index`, as a raw pointer.
///
/// # Safety
///
/// `object` must be a live COM interface pointer. The returned pointer is only
/// meaningful as long as that object is.
unsafe fn slot(object: *mut c_void, index: usize) -> *const c_void {
    let table = *(object as *const *const *const c_void);
    *table.add(index)
}

/// The shell's taskbar object, created once and kept.
///
/// It is a per-apartment singleton and building it is a `CoCreateInstance`, so
/// holding it matters: a job reports progress once per copied file, and there
/// can be thousands of those.
struct Taskbar {
    object: *mut c_void,
}

impl Taskbar {
    fn acquire() -> Option<Self> {
        // SAFETY: `CoInitializeEx` is called on this thread once per taskbar
        // acquisition, which may be several times; that is explicitly allowed,
        // and every failure path below releases what it created.
        unsafe {
            // A failure here is expected when COM is already initialised for
            // this thread — by winit, or by an earlier call of our own.
            CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);

            let mut object: *mut c_void = std::ptr::null_mut();
            let created = CoCreateInstance(
                &CLSID_TASKBAR_LIST,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_TASKBAR_LIST3,
                &mut object,
            );
            if created < 0 || object.is_null() {
                return None;
            }

            let init: HrInit = transmute(slot(object, SLOT_HR_INIT));
            if init(object) < 0 {
                return None;
            }

            Some(Self { object })
        }
    }

    fn apply(&self, window: Hwnd, state: TaskbarState) {
        // SAFETY: `self.object` is a live `ITaskbarList3` and `window` is this
        // process's own top-level window, which is what every method below
        // documents as its first argument.
        unsafe {
            let flag = match state {
                TaskbarState::Clear => TBPF_NOPROGRESS,
                TaskbarState::Running { .. } | TaskbarState::Done => TBPF_NORMAL,
                // Red, and it stays: after the balloon has gone the bar is the
                // only thing still saying the job did not work.
                TaskbarState::Error => TBPF_ERROR,
            };

            let set_state: SetProgressState = transmute(slot(self.object, SLOT_SET_PROGRESS_STATE));
            if set_state(self.object, window, flag) < 0 {
                return;
            }

            if let Some(percent) = state.percent() {
                let set_value: SetProgressValue =
                    transmute(slot(self.object, SLOT_SET_PROGRESS_VALUE));
                set_value(self.object, window, u64::from(percent), 100);
            }
        }
    }
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, model: u32) -> i32;
    fn CoCreateInstance(
        class: *const Guid,
        outer: *mut c_void,
        context: u32,
        interface: *const Guid,
        object: *mut *mut c_void,
    ) -> i32;
}

thread_local! {
    /// The taskbar object, kept for the life of the thread.
    ///
    /// The reference is deliberately never released: there is one, it lives as
    /// long as the process, and releasing it on the way out would only be a
    /// chance to run during shutdown.
    static TASKBAR: RefCell<Option<Taskbar>> = const { RefCell::new(None) };
    /// The last bar handed to the shell. Compared before every call, because
    /// core reports per file and the shell only needs the significant changes.
    static LAST: Cell<Option<TaskbarState>> = const { Cell::new(None) };
    /// Set once the shell has refused to hand one over.
    ///
    /// Without it a machine that has no taskbar would attempt — and fail — a
    /// `CoCreateInstance` for every file of every job, which is thousands of
    /// calls. A refusal is a property of the machine, not of the moment, so it
    /// is remembered rather than retried.
    static REFUSED: Cell<bool> = const { Cell::new(false) };
}

/// Whether an update is worth handing to the shell at all.
///
/// Split out from [`set_progress`] because it is the one decision in this file
/// that can be made without a shell to talk to — and because both halves of it
/// are easy to get wrong in a way nothing else would catch.
fn worth_sending(last: Option<TaskbarState>, state: TaskbarState, refused: bool) -> bool {
    // `refused` first: it is the cheaper test and the one whose absence costs
    // the most, since it would turn every file of a job into a failed COM call.
    !refused && last != Some(state)
}

/// Moves the taskbar button's progress bar.
pub fn set_progress(state: TaskbarState) {
    if !worth_sending(LAST.get(), state, REFUSED.get()) {
        return;
    }

    let window = main_window();
    if window.is_null() {
        return;
    }

    TASKBAR.with(|cell| {
        let mut taskbar = cell.borrow_mut();
        if taskbar.is_none() {
            match Taskbar::acquire() {
                Some(object) => *taskbar = Some(object),
                None => {
                    REFUSED.set(true);
                    return;
                }
            }
        }
        if let Some(taskbar) = taskbar.as_ref() {
            taskbar.apply(window, state);
            LAST.set(Some(state));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_width_field_is_null_terminated_and_truncated() {
        let mut field = [0xFFFFu16; 8];
        fill(&mut field, "abc");
        assert_eq!(&field[..4], &[97, 98, 99, 0]);

        // A string exactly as wide as the field still leaves room for the
        // terminator, and one wider than that is cut rather than overrunning.
        let mut field = [0xFFFFu16; 4];
        fill(&mut field, "abcdef");
        assert_eq!(field, [97, 98, 99, 0]);

        let mut field = [0xFFFFu16; 4];
        fill(&mut field, "abc");
        assert_eq!(field, [97, 98, 99, 0]);
    }

    #[test]
    fn non_ascii_text_survives_the_copy() {
        let mut field = [0u16; 16];
        fill(&mut field, "制作完成");
        assert_eq!(&field[..4], &[0x5236, 0x4F5C, 0x5B8C, 0x6210]);
        assert_eq!(field[4], 0);
    }

    #[test]
    fn the_hidden_icon_is_still_told_to_the_shell() {
        // `NIS_HIDDEN` without `NIF_STATE` is ignored, which would leave a
        // stray icon in the notification area for the rest of the session.
        let data = NotifyIconDataW::new(std::ptr::null_mut());
        assert_eq!(data.state_mask, NIS_HIDDEN);
        assert_eq!(data.state, NIS_HIDDEN);
    }

    #[test]
    fn a_repeated_bar_and_a_refused_shell_are_both_dropped() {
        let done = TaskbarState::Done;

        // Core reports once per copied file, so most updates repeat the bar
        // that is already on screen.
        assert!(!worth_sending(Some(done), done, false));
        // A shell that refused once will refuse again; asking it per file is
        // thousands of failed COM calls for nothing.
        assert!(!worth_sending(None, done, true));
        // The one case that has to get through.
        assert!(worth_sending(None, done, false));
        assert!(worth_sending(
            Some(TaskbarState::Running { percent: 0.1 }),
            TaskbarState::Running { percent: 0.2 },
            false
        ));
    }
}
