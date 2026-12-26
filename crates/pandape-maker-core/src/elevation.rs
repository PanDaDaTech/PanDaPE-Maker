//! Administrator rights.
//!
//! Partitioning, formatting and writing boot code all need an elevated token,
//! and so does the bundled QEMU, whose own manifest refuses to start without
//! one. The executable therefore carries a `requireAdministrator` manifest and
//! spends its whole life elevated. That manifest lives in
//! `crates/pandape-maker-gui/build.rs` rather than here, because this crate is
//! platform-neutral and compiles for hosts that have never heard of one.
//!
//! What remains here is the fallback for the case where the resource compiler
//! was missing at build time and the manifest never made it into the image: the
//! program then starts unelevated, notices before doing something that needs
//! rights, and offers to relaunch itself.

use crate::error::{self, Failure};
use crate::process::CommandSpec;
use crate::wide::to_wide;
use std::ffi::OsString;
use std::path::Path;

/// `SECURITY_NT_AUTHORITY` as a SID identifier authority.
#[repr(C)]
#[derive(Clone, Copy)]
struct SidIdentifierAuthority {
    value: [u8; 6],
}

/// `SECURITY_BUILTIN_DOMAIN_RID`.
const SECURITY_BUILTIN_DOMAIN_RID: u32 = 0x0000_0020;
/// `DOMAIN_ALIAS_RID_ADMINS`.
const DOMAIN_ALIAS_RID_ADMINS: u32 = 0x0000_0220;

#[link(name = "advapi32")]
extern "system" {
    fn AllocateAndInitializeSid(
        authority: *const SidIdentifierAuthority,
        sub_authority_count: u8,
        sub_authority0: u32,
        sub_authority1: u32,
        sub_authority2: u32,
        sub_authority3: u32,
        sub_authority4: u32,
        sub_authority5: u32,
        sub_authority6: u32,
        sub_authority7: u32,
        sid: *mut *mut core::ffi::c_void,
    ) -> i32;

    fn FreeSid(sid: *mut core::ffi::c_void) -> *mut core::ffi::c_void;

    fn CheckTokenMembership(token: *mut core::ffi::c_void, sid: *mut core::ffi::c_void, is_member: *mut i32) -> i32;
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

    fn IsUserAnAdmin() -> i32;
}

/// True when the process token is in the local Administrators group.
///
/// Uses `CheckTokenMembership` rather than `IsUserAnAdmin`, because the latter
/// reports the *user's* group membership while the former reports the rights of
/// the token the process is actually running with.
pub fn is_elevated() -> bool {
    let authority = SidIdentifierAuthority {
        value: [0, 0, 0, 0, 0, 5],
    };
    let mut sid: *mut core::ffi::c_void = std::ptr::null_mut();

    // SAFETY: `authority` is a valid identifier authority and `sid` is a valid
    // out-parameter owned by the system allocator.
    let allocated = unsafe {
        AllocateAndInitializeSid(
            &authority,
            2,
            SECURITY_BUILTIN_DOMAIN_RID,
            DOMAIN_ALIAS_RID_ADMINS,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut sid,
        )
    };

    if allocated == 0 || sid.is_null() {
        // Cannot tell: fall back to the simpler (and less precise) API.
        // SAFETY: no arguments, no ownership transferred.
        return unsafe { IsUserAnAdmin() != 0 };
    }

    let mut member: i32 = 0;
    // SAFETY: `sid` is a valid SID and `member` a valid out-parameter.
    let checked = unsafe { CheckTokenMembership(std::ptr::null_mut(), sid, &mut member) };
    // SAFETY: `sid` was returned by `AllocateAndInitializeSid`.
    unsafe {
        FreeSid(sid);
    }

    checked != 0 && member != 0
}

/// Relaunches this executable elevated, forwarding `extra_arguments`.
///
/// Returns the failure a caller should show when the user rejects the
/// elevation prompt.
pub fn relaunch_elevated(extra_arguments: &[OsString]) -> Result<(), Failure> {
    let executable = crate::paths::executable_path();
    let parameters = extra_arguments
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");

    let operation = to_wide("runas");
    let file = to_wide(executable.as_os_str());
    let parameters = to_wide(if parameters.is_empty() {
        String::new()
    } else {
        parameters
    });
    let directory_wide = to_wide(crate::paths::executable_dir());

    const SW_SHOWNORMAL: i32 = 1;
    // SAFETY: all four pointers reference NUL terminated UTF-16 buffers that
    // outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            parameters.as_ptr(),
            directory_wide.as_ptr(),
            SW_SHOWNORMAL,
        )
    };

    if result as usize > 32 {
        Ok(())
    } else {
        let code = result as u32;
        Err(Failure::new(require_admin_error()).with_win32(code))
    }
}

/// The catalogue entry used when elevation is refused or unavailable.
fn require_admin_error() -> &'static error::ErrorDef {
    error::lookup("PD-1003").expect("PD-1003 is part of the catalogue")
}

/// Makes sure the process is elevated, relaunching when it is not.
///
/// Returns `Ok(true)` when the caller may continue, `Ok(false)` when a new
/// elevated instance was started and this one should exit, and `Err` when the
/// user declined.
pub fn ensure_elevated(extra_arguments: &[OsString]) -> Result<bool, Failure> {
    if is_elevated() {
        return Ok(true);
    }
    relaunch_elevated(extra_arguments)?;
    Ok(false)
}

/// Starts an unrelated program elevated. Used for the external certificate
/// replacement tool shipped on the data partition.
pub fn run_elevated(program: &Path) -> bool {
    let operation = to_wide("runas");
    let file = to_wide(program.as_os_str());
    let directory_wide = to_wide(
        program
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(crate::paths::executable_dir),
    );

    const SW_SHOWNORMAL: i32 = 1;
    // SAFETY: all three pointers reference NUL terminated UTF-16 buffers that
    // outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            directory_wide.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    result as usize > 32
}

/// Runs a command through `runas` instead of `CreateProcess`, for the helpers
/// that cannot inherit an elevated token.
pub fn run_spec_elevated(spec: &CommandSpec) -> bool {
    let operation = to_wide("runas");
    let file = to_wide(spec.program.as_os_str());
    let parameters = to_wide(
        spec.arguments
            .iter()
            .map(|argument| {
                let text = argument.to_string_lossy().into_owned();
                if text.contains(' ') {
                    format!("\"{text}\"")
                } else {
                    text
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    );

    const SW_SHOWNORMAL: i32 = 1;
    // SAFETY: all three pointers reference NUL terminated UTF-16 buffers that
    // outlive the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            parameters.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result as usize > 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevation_state_can_be_queried() {
        // The answer depends on how the test runner was started, so what is
        // asserted is that the query is *stable*, never what it returns.
        assert_eq!(is_elevated(), is_elevated());
    }

    #[test]
    fn the_elevation_error_points_at_the_right_catalogue_entry() {
        let definition = require_admin_error();
        assert_eq!(definition.code, "PD-1003");
        assert_eq!(definition.stage, error::Stage::Elevation);
    }

    #[test]
    fn ensure_elevated_short_circuits_when_already_elevated() {
        if is_elevated() {
            let result = ensure_elevated(&[]);
            assert_eq!(result.ok(), Some(true));
        }
    }
}
