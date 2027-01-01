//! The two native dialogs this interface needs.
//!
//! Both are plain Win32 calls. The design keeps the UI layer free of
//! third-party crates, and `user32`/`comdlg32` have shipped with every Windows
//! since before Windows 7, so there is nothing to feature-detect.

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

/// NUL-terminated UTF-16, the only string shape Win32 accepts.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

// --- message box ------------------------------------------------------------

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        owner: *mut c_void,
        text: *const u16,
        caption: *const u16,
        kind: u32,
    ) -> i32;
}

const MB_OK: u32 = 0x0000_0000;
const MB_ICONERROR: u32 = 0x0000_0010;
const MB_ICONINFORMATION: u32 = 0x0000_0040;
const MB_SETFOREGROUND: u32 = 0x0001_0000;

/// A blocking, single-button message box.
///
/// Used only where there is no window to host a dialog yet — the start-up gate
/// and a failed renderer bring-up.
pub fn message(caption: &str, body: &str, is_error: bool) {
    let caption = wide(caption);
    let body = wide(body);
    let icon = if is_error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };

    // SAFETY: both buffers are NUL-terminated and outlive the call, and a null
    // owner is explicitly allowed by `MessageBoxW`.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            body.as_ptr(),
            caption.as_ptr(),
            MB_OK | icon | MB_SETFOREGROUND,
        );
    }
}

// --- save dialog ------------------------------------------------------------

/// `OPENFILENAMEW` from `commdlg.h`, in declaration order.
///
/// The tail (`pv_reserved`, `dw_reserved`, `flags_ex`) is only present in the
/// Vista-era layout; `l_struct_size` tells the API which shape it is looking
/// at, so getting that field right is what makes this safe.
#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: *mut c_void,
    h_instance: *mut c_void,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *mut c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetSaveFileNameW(ofn: *mut OpenFileNameW) -> i32;
    fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn GetActiveWindow() -> *mut c_void;
}

const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_EXPLORER: u32 = 0x0008_0000;

/// Longest path the dialog may hand back. The legacy `MAX_PATH` limit is 260;
/// the buffer is generous enough for the extended-length paths a portable
/// install on a deep directory tree can produce.
const FILE_BUFFER: usize = 1024;

/// Asks for a destination file. `pattern` is a glob such as `*.iso`.
///
/// Returns `None` when the user cancels, which the caller must treat as "leave
/// the field alone" rather than "clear it".
pub fn save_file(
    title: &str,
    filter_label: &str,
    pattern: &str,
    suggested: &str,
) -> Option<PathBuf> {
    // A filter is two NUL-terminated strings closed by a second NUL:
    // "label\0pattern\0\0".
    let mut filter: Vec<u16> = Vec::new();
    filter.extend(filter_label.encode_utf16());
    filter.push(0);
    filter.extend(pattern.encode_utf16());
    filter.push(0);
    filter.push(0);

    let mut file: Vec<u16> = vec![0; FILE_BUFFER];
    for (index, unit) in suggested.encode_utf16().enumerate() {
        if index + 1 >= FILE_BUFFER {
            break;
        }
        file[index] = unit;
    }

    let title = wide(title);
    let def_ext = wide(pattern.strip_prefix("*.").unwrap_or("zip"));
    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: unsafe { GetActiveWindow() },
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file.as_mut_ptr(),
        n_max_file: FILE_BUFFER as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        // The suggested path already carries its directory, so the separate
        // initial-directory field stays empty.
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: def_ext.as_ptr(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null_mut(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    // SAFETY: every pointer in `ofn` refers to a live local, and the API writes
    // at most `n_max_file` units into `file`.
    let accepted = unsafe { GetSaveFileNameW(&mut ofn) };
    if accepted == 0 {
        return None;
    }

    let length = file
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(file.len());
    if length == 0 {
        return None;
    }

    Some(PathBuf::from(OsString::from_wide(&file[..length])))
}

const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;
const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;

/// Multi-select open dialog for driver archives (`*.7z;*.zip;*.cab;*.rar`).
/// Returns an empty vector when the user cancels. Handles both single-selection
/// (`full_path\0`) and multi-selection (`dir\0name1\0name2\0\0`) return shapes.
pub fn open_driver_packs(title: &str) -> Vec<PathBuf> {
    let mut filter: Vec<u16> = Vec::new();
    filter.extend("驱动压缩包".encode_utf16());
    filter.push(0);
    filter.extend("*.7z;*.zip;*.cab;*.rar".encode_utf16());
    filter.push(0);
    filter.push(0);

    let mut file: Vec<u16> = vec![0; 65536];
    let title = wide(title);
    let def_ext = wide("7z");
    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: unsafe { GetActiveWindow() },
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file.as_mut_ptr(),
        n_max_file: file.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: std::ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_ALLOWMULTISELECT,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: def_ext.as_ptr(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null_mut(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let accepted = unsafe { GetOpenFileNameW(&mut ofn) };
    if accepted == 0 {
        return Vec::new();
    }

    // Extract NUL-separated strings up to the first double-NUL terminator.
    let mut parts: Vec<&[u16]> = Vec::new();
    let mut start = 0usize;
    while start < file.len() {
        let Some(end) = file[start..].iter().position(|u| *u == 0) else { break };
        let slice = &file[start..start + end];
        if slice.is_empty() {
            break;
        }
        parts.push(slice);
        start += end + 1;
    }
    match parts.len() {
        0 => Vec::new(),
        1 => vec![PathBuf::from(OsString::from_wide(parts[0]))],
        _ => {
            let dir = PathBuf::from(OsString::from_wide(parts[0]));
            parts[1..].iter().map(|name| dir.join(OsString::from_wide(name))).collect()
        }
    }
}
