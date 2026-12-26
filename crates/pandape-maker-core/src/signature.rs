//! UEFI Secure Boot certificate status read straight from firmware via Win32 APIs.
//!
//! No external `efi_status.exe` is spawned. `db` and `dbx` are read with
//! `GetFirmwareEnvironmentVariableW` under `EFI_IMAGE_SECURITY_DATABASE_GUID`
//! after enabling `SeSystemEnvironmentPrivilege`. X509 entries in `db` are
//! parsed from `EFI_SIGNATURE_LIST` headers; their display names come from
//! `CertGetNameStringW` and revocation is checked against `dbx` using both the
//! SHA-256 digest (via CNG `bcrypt`) and the raw DER bytes.

use crate::elevation;
use crate::wide::to_wide;
use core::ffi::c_void;
use std::ptr;

/// `{d719b2cb-3d3a-4596-a3bc-dad00e67656f}` — owner of `db` and `dbx`.
const EFI_IMAGE_SECURITY_DATABASE_GUID: &str = "{d719b2cb-3d3a-4596-a3bc-dad00e67656f}";
/// `{8be4df61-93ca-11d2-aa0d-00e098032b8c}` — owner of `SecureBoot`, `SetupMode`, `BootOrder`.
const EFI_GLOBAL_VARIABLE_GUID: &str = "{8be4df61-93ca-11d2-aa0d-00e098032b8c}";

/// `EFI_CERT_X509_GUID` = `a5c059a1-94e4-4aa7-87b5-ab155c2bf072` (little-endian fields).
const EFI_CERT_X509_GUID: [u8; 16] = [
    0xA1, 0x59, 0xC0, 0xA5, 0xE4, 0x94, 0xA7, 0x4A, 0x87, 0xB5, 0xAB, 0x15, 0x5C, 0x2B, 0xF0, 0x72,
];

/// `(short label, subject CN substring)` for the three certificates reported.
const TARGETS: [(&str, &str); 3] = [
    ("CA2023", "Windows UEFI CA 2023"),
    ("CA2011", "Microsoft Windows Production PCA 2011"),
    ("CA2011_Linux", "Microsoft Corporation UEFI CA 2011"),
];

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_ENVVAR_NOT_FOUND: u32 = 203;

const TOKEN_ADJUST_PRIVILEGES: u32 = 0x20;
const TOKEN_QUERY: u32 = 0x08;
const SE_PRIVILEGE_ENABLED: u32 = 2;

const X509_PKCS7_ASN_ENCODING: u32 = 0x0001_0001;
const CERT_NAME_SIMPLE_DISPLAY_TYPE: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
struct Luid {
    low_part: u32,
    high_part: i32,
}

#[repr(C)]
struct LuidAndAttributes {
    luid: Luid,
    attributes: u32,
}

#[repr(C)]
struct TokenPrivileges {
    privilege_count: u32,
    privileges: [LuidAndAttributes; 1],
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetLastError() -> u32;
    fn SetLastError(err: u32);
    fn GetFirmwareEnvironmentVariableW(
        name: *const u16,
        guid: *const u16,
        buffer: *mut c_void,
        size: u32,
    ) -> u32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn LookupPrivilegeValueW(system: *const u16, name: *const u16, luid: *mut Luid) -> i32;
    fn AdjustTokenPrivileges(
        token: *mut c_void,
        disable_all: i32,
        new_state: *const TokenPrivileges,
        buffer_length: u32,
        previous_state: *mut TokenPrivileges,
        return_length: *mut u32,
    ) -> i32;
}

#[link(name = "crypt32")]
extern "system" {
    fn CertCreateCertificateContext(encoding: u32, data: *const u8, length: u32) -> *mut c_void;
    fn CertGetNameStringW(
        cert: *mut c_void,
        name_type: u32,
        flags: u32,
        type_param: *const c_void,
        buffer: *mut u16,
        buffer_len: u32,
    ) -> u32;
    fn CertFreeCertificateContext(cert: *mut c_void) -> i32;
}

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptOpenAlgorithmProvider(alg: *mut *mut c_void, id: *const u16, imp: *const u16, flags: u32) -> i32;
    fn BCryptCreateHash(
        alg: *mut c_void,
        hash: *mut *mut c_void,
        object: *mut u8,
        object_len: u32,
        secret: *mut u8,
        secret_len: u32,
        flags: u32,
    ) -> i32;
    fn BCryptHashData(hash: *mut c_void, data: *const u8, len: u32, flags: u32) -> i32;
    fn BCryptFinishHash(hash: *mut c_void, output: *mut u8, len: u32, flags: u32) -> i32;
    fn BCryptDestroyHash(hash: *mut c_void) -> i32;
    fn BCryptCloseAlgorithmProvider(alg: *mut c_void, flags: u32) -> i32;
}

/// One entry of the firmware's signature database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// `CA2011`, `CA2011_Linux` or `CA2023`.
    pub name: String,
    pub installed: bool,
    /// `None` when the certificate is absent.
    pub revoked: Option<bool>,
}

impl Certificate {
    pub fn label(&self) -> String {
        if !self.installed {
            return format!("{} 未安装", self.name);
        }
        match self.revoked {
            Some(true) => format!("{} 已吊销", self.name),
            _ => format!("{} 已安装", self.name),
        }
    }
}

/// Result of one native EFI signature database query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub certificates: Vec<Certificate>,
    pub needs_admin: bool,
    pub problem: Option<String>,
}

impl Report {
    pub fn problem(text: impl Into<String>) -> Self {
        Self {
            certificates: Vec::new(),
            needs_admin: false,
            problem: Some(text.into()),
        }
    }

    fn needs_admin() -> Self {
        Self {
            certificates: Vec::new(),
            needs_admin: true,
            problem: None,
        }
    }

    fn from_observations(observations: &[(String, bool)]) -> Self {
        let mut certificates = Vec::new();
        for (label, needle) in TARGETS {
            // Last match wins, matching the reference tool when one CN appears twice.
            let mut found: Option<bool> = None;
            for (name, revoked) in observations {
                if name.contains(needle) {
                    found = Some(*revoked);
                }
            }
            certificates.push(Certificate {
                name: label.to_string(),
                installed: found.is_some(),
                revoked: found,
            });
        }
        Self {
            certificates,
            needs_admin: false,
            problem: None,
        }
    }

    /// One-line summary shown on the local-mode status card.
    ///
    /// `*_Linux` entries are omitted when a Windows counterpart is present so
    /// one row does not repeat `CA2011` twice.
    pub fn summary(&self) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        if self.needs_admin {
            return "证书状态: 需要管理员权限".to_string();
        }
        if self.certificates.is_empty() {
            return "证书状态: 未能读取".to_string();
        }

        let installed_windows: Vec<&str> = self
            .certificates
            .iter()
            .filter(|c| c.installed && !is_linux_variant(c))
            .map(|c| c.name.as_str())
            .collect();

        let show_linux: Vec<bool> = self
            .certificates
            .iter()
            .map(|cert| {
                if is_linux_variant(cert) {
                    let base = cert.name.strip_suffix("_Linux").unwrap_or(&cert.name);
                    cert.installed && !installed_windows.iter().any(|name| *name == base)
                } else {
                    false
                }
            })
            .collect();
        let replaced_windows: Vec<&str> = self
            .certificates
            .iter()
            .zip(&show_linux)
            .filter(|(_, &show)| show)
            .map(|(cert, _)| cert.name.strip_suffix("_Linux").unwrap_or(&cert.name))
            .collect();

        let mut listed: Vec<&Certificate> = Vec::new();
        for (cert, &linux_only) in self.certificates.iter().zip(&show_linux) {
            if linux_only {
                listed.push(cert);
            } else if !is_linux_variant(cert) && !replaced_windows.iter().any(|name| *name == cert.name) {
                listed.push(cert);
            }
        }
        let parts: Vec<String> = listed.iter().map(|certificate| certificate.label()).collect();
        format!("证书: {}", parts.join("、"))
    }

    pub fn has_revoked(&self) -> bool {
        self.certificates
            .iter()
            .any(|certificate| certificate.installed && certificate.revoked == Some(true))
    }
}

fn is_linux_variant(certificate: &Certificate) -> bool {
    certificate.name.ends_with("_Linux")
}

/// Extracts DER payloads of X509 `SignatureData` entries from a raw `db` value.
fn x509_der_certs(db: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut offset = 0usize;

    while offset + 28 <= db.len() {
        let header = &db[offset..offset + 28];
        let list_size = u32::from_le_bytes([header[16], header[17], header[18], header[19]]) as usize;
        let header_size = u32::from_le_bytes([header[20], header[21], header[22], header[23]]) as usize;
        let sig_size = u32::from_le_bytes([header[24], header[25], header[26], header[27]]) as usize;

        if list_size == 0 || list_size > db.len() - offset {
            break;
        }

        if header[..16] == EFI_CERT_X509_GUID && sig_size > 16 {
            let list_end = offset + list_size;
            let mut pos = offset + 28 + header_size;
            while pos.checked_add(sig_size).is_some_and(|end| end <= list_end) {
                out.push(&db[pos + 16..pos + sig_size]);
                pos += sig_size;
            }
        }

        offset += list_size;
    }

    out
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|window| window == needle)
}

fn enable_system_env_privilege() -> Result<(), u32> {
    let mut token: *mut c_void = ptr::null_mut();
    // SAFETY: pseudo process handle is valid; `token` is a valid out pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) } == 0 {
        return Err(unsafe { GetLastError() });
    }

    let mut luid = Luid {
        low_part: 0,
        high_part: 0,
    };
    let name = to_wide("SeSystemEnvironmentPrivilege");
    // SAFETY: `token` is an open token handle and `name` is NUL-terminated.
    let looked_up = unsafe { LookupPrivilegeValueW(ptr::null(), name.as_ptr(), &mut luid) } != 0;
    if !looked_up {
        let err = unsafe { GetLastError() };
        unsafe { CloseHandle(token) };
        return Err(err);
    }

    let privileges = TokenPrivileges {
        privilege_count: 1,
        privileges: [LuidAndAttributes {
            luid,
            attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    unsafe { SetLastError(0) };
    // SAFETY: `privileges` matches `TOKEN_PRIVILEGES` layout for one privilege.
    let adjusted = unsafe {
        AdjustTokenPrivileges(
            token,
            0,
            &privileges,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    } != 0;
    let err = unsafe { GetLastError() };
    unsafe { CloseHandle(token) };

    if adjusted && err == 0 {
        Ok(())
    } else {
        Err(if err == 0 { 1300 } else { err })
    }
}

fn read_firmware_var(name: &str, guid: &str) -> Result<Vec<u8>, u32> {
    let name_w = to_wide(name);
    let guid_w = to_wide(guid);
    let mut capacity = 64 * 1024usize;

    loop {
        let mut buffer = vec![0u8; capacity];
        // SAFETY: `buffer` holds `capacity` writable bytes; wide strings are NUL-terminated.
        let written = unsafe {
            GetFirmwareEnvironmentVariableW(
                name_w.as_ptr(),
                guid_w.as_ptr(),
                buffer.as_mut_ptr() as *mut c_void,
                capacity as u32,
            )
        };
        if written > 0 {
            buffer.truncate(written as usize);
            return Ok(buffer);
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_INSUFFICIENT_BUFFER && capacity < 4 * 1024 * 1024 {
            capacity *= 2;
            continue;
        }
        return Err(err);
    }
}

fn cert_subject_name(der: &[u8]) -> Option<String> {
    if der.len() > u32::MAX as usize {
        return None;
    }
    // SAFETY: DER buffer pointer/length are valid for the duration of the call.
    let cert = unsafe { CertCreateCertificateContext(X509_PKCS7_ASN_ENCODING, der.as_ptr(), der.len() as u32) };
    if cert.is_null() {
        return None;
    }
    let mut buffer = [0u16; 256];
    // SAFETY: `cert` is a valid context handle and `buffer` has 256 UTF-16 slots.
    let count = unsafe {
        CertGetNameStringW(
            cert,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            ptr::null(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    };
    unsafe { CertFreeCertificateContext(cert) };

    if count == 0 {
        return None;
    }
    let len = (count as usize).min(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

fn sha256(der: &[u8]) -> Option<[u8; 32]> {
    if der.len() > u32::MAX as usize {
        return None;
    }
    let alg_name = to_wide("SHA256");
    let mut alg: *mut c_void = ptr::null_mut();
    let mut hash: *mut c_void = ptr::null_mut();
    let mut digest = [0u8; 32];
    // SAFETY: handles are initialised to null and closed on every exit path.
    unsafe {
        if BCryptOpenAlgorithmProvider(&mut alg, alg_name.as_ptr(), ptr::null(), 0) < 0 {
            return None;
        }
        let ok = BCryptCreateHash(alg, &mut hash, ptr::null_mut(), 0, ptr::null_mut(), 0, 0) >= 0
            && BCryptHashData(hash, der.as_ptr(), der.len() as u32, 0) >= 0
            && BCryptFinishHash(hash, digest.as_mut_ptr(), digest.len() as u32, 0) >= 0;
        if !hash.is_null() {
            BCryptDestroyHash(hash);
        }
        BCryptCloseAlgorithmProvider(alg, 0);
        if ok { Some(digest) } else { None }
    }
}

/// Host firmware boot mode and Secure Boot state, fixed until the next reboot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecureBootState {
    /// UEFI boot with Secure Boot enabled and PK locked (not Setup Mode).
    Enabled,
    /// UEFI boot with Secure Boot off, in Setup Mode, or `SecureBoot` absent.
    UefiDisabled,
    /// Legacy BIOS / CSM boot (or an environment without UEFI variables).
    LegacyBios,
}

impl SecureBootState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Enabled => "UEFI (安全启动已开启)",
            Self::UefiDisabled => "UEFI (安全启动未开启)",
            Self::LegacyBios => "BIOS (传统模式)",
        }
    }

    pub fn supports_cert_query(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

/// Pure decision from firmware variables (`SecureBoot` byte or error code,
/// `SetupMode` byte, whether `BootOrder` exists).
fn classify_secure_boot(
    secure_boot: Result<u8, u32>,
    setup_mode: Option<u8>,
    boot_order_present: bool,
) -> SecureBootState {
    match secure_boot {
        Ok(value) if value != 0 => {
            if setup_mode.is_some_and(|mode| mode != 0) {
                SecureBootState::UefiDisabled
            } else {
                SecureBootState::Enabled
            }
        }
        Ok(_) => SecureBootState::UefiDisabled,
        Err(err) => {
            if err == ERROR_INVALID_FUNCTION || err == ERROR_NOT_SUPPORTED {
                if boot_order_present { SecureBootState::UefiDisabled } else { SecureBootState::LegacyBios }
            } else if boot_order_present {
                SecureBootState::UefiDisabled
            } else {
                SecureBootState::LegacyBios
            }
        }
    }
}

/// Detects firmware boot mode and Secure Boot state (needs admin +
/// `SeSystemEnvironmentPrivilege`, already granted by the GUI manifest).
pub fn secure_boot_state() -> SecureBootState {
    let _ = enable_system_env_privilege();
    let secure_boot = read_firmware_var("SecureBoot", EFI_GLOBAL_VARIABLE_GUID)
        .map(|bytes| bytes.first().copied().unwrap_or(0));
    let setup_mode = read_firmware_var("SetupMode", EFI_GLOBAL_VARIABLE_GUID)
        .ok()
        .and_then(|bytes| bytes.first().copied());
    let boot_order_present = read_firmware_var("BootOrder", EFI_GLOBAL_VARIABLE_GUID).is_ok();
    classify_secure_boot(secure_boot, setup_mode, boot_order_present)
}

/// Queries firmware `db` / `dbx` for the three UEFI CAs. Runs on a worker thread.
pub fn run() -> Report {
    if !elevation::is_elevated() {
        return Report::needs_admin();
    }
    if let Err(err) = enable_system_env_privilege() {
        return Report::problem(format!("无法启用固件变量读取权限（错误码 {err}）"));
    }

    let db = match read_firmware_var("db", EFI_IMAGE_SECURITY_DATABASE_GUID) {
        Ok(bytes) => bytes,
        Err(ERROR_ENVVAR_NOT_FOUND) => Vec::new(),
        Err(err) => {
            let hint = if err == ERROR_INVALID_FUNCTION {
                "，当前系统可能非 UEFI 模式启动"
            } else {
                ""
            };
            return Report::problem(format!("读取 EFI 变量 db 失败{hint}（错误码 {err}）"));
        }
    };

    // Missing `dbx` means no revocation list on the firmware, not a failure.
    let dbx = read_firmware_var("dbx", EFI_IMAGE_SECURITY_DATABASE_GUID).unwrap_or_default();

    let mut observations = Vec::new();
    for der in x509_der_certs(&db) {
        let Some(name) = cert_subject_name(der) else {
            continue;
        };
        let revoked = sha256(der).is_some_and(|hash| contains_bytes(&dbx, &hash))
            || contains_bytes(&dbx, der);
        observations.push((name, revoked));
    }

    Report::from_observations(&observations)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_list(blob: &mut Vec<u8>, guid: [u8; 16], header_extra: usize, entries: &[&[u8]]) {
        // SignatureHeaderSize counts only bytes AFTER the fixed 28-byte list header.
        let sig_header_size = header_extra;
        let sig_size = 16 + entries.first().map_or(0, |e| e.len());
        let mut body = Vec::new();
        for entry in entries {
            body.extend_from_slice(&[7u8; 16]); // owner GUID
            body.extend_from_slice(entry);
        }
        let list_size = 28 + sig_header_size + body.len();
        blob.extend_from_slice(&guid);
        blob.extend_from_slice(&(list_size as u32).to_le_bytes());
        blob.extend_from_slice(&(sig_header_size as u32).to_le_bytes());
        blob.extend_from_slice(&(sig_size as u32).to_le_bytes());
        blob.extend_from_slice(&vec![0u8; header_extra]);
        blob.extend_from_slice(&body);
    }

    #[test]
    fn x509_lists_are_extracted_and_other_signature_types_ignored() {
        let sha256_guid = [0x14, 0x74, 0x71, 0xA7, 0x16, 0xC6, 0x77, 0x49, 0x94, 0x20, 0x84, 0x47, 0x12, 0xA7, 0x35, 0xBF];
        let mut db = Vec::new();
        push_list(&mut db, EFI_CERT_X509_GUID, 8, &[b"cert-aa", b"cert-bb"]);
        push_list(&mut db, sha256_guid, 0, &[&[0x11u8; 32]]);

        let certs = x509_der_certs(&db);
        assert_eq!(certs, vec![&b"cert-aa"[..], &b"cert-bb"[..]]);
    }

    #[test]
    fn malformed_list_sizes_stop_cleanly_without_panicking() {
        let mut db = Vec::new();
        db.extend_from_slice(&[0u8; 28]); // list_size = 0
        db.extend_from_slice(&EFI_CERT_X509_GUID);
        db.extend_from_slice(&0xFFFFu32.to_le_bytes());
        assert!(x509_der_certs(&db).is_empty());
    }

    #[test]
    fn byte_substring_search_handles_empty_and_missing_needles() {
        assert!(!contains_bytes(&[1, 2, 3], &[]));
        assert!(contains_bytes(&[1, 2, 3, 4], &[2, 3]));
        assert!(!contains_bytes(&[1, 2, 3], &[3, 2]));
    }

    #[test]
    fn target_cas_are_matched_by_cn_substring_and_summary_is_concise() {
        let obs = vec![
            ("Windows UEFI CA 2023".to_string(), true),
            ("Microsoft Windows Production PCA 2011".to_string(), false),
            ("Microsoft Corporation UEFI CA 2011".to_string(), false),
            ("Other CA".to_string(), false),
        ];
        let report = Report::from_observations(&obs);

        assert!(report.certificates[0].installed);
        assert!(report.has_revoked());
        assert_eq!(report.certificates[0].label(), "CA2023 已吊销");
        assert_eq!(report.summary(), "证书: CA2023 已吊销、CA2011 已安装");
        assert!(!report.summary().contains("Linux"));
    }

    #[test]
    fn last_matching_entry_for_a_name_wins() {
        let obs = vec![
            ("Microsoft Windows Production PCA 2011".to_string(), true),
            ("Microsoft Windows Production PCA 2011".to_string(), false),
        ];
        let report = Report::from_observations(&obs);
        assert_eq!(report.certificates[1].revoked, Some(false));
        assert!(!report.has_revoked());
    }

    #[test]
    fn linux_only_entries_are_still_reported_when_windows_twin_is_not_installed() {
        // Tuple second field is `revoked`; absent from `obs` means not installed.
        let obs = vec![("Microsoft Corporation UEFI CA 2011".to_string(), false)];
        let report = Report::from_observations(&obs);
        assert_eq!(report.summary(), "证书: CA2023 未安装、CA2011_Linux 已安装");

        let both_missing = Report::from_observations(&[]);
        assert_eq!(both_missing.summary(), "证书: CA2023 未安装、CA2011 未安装");
    }

    #[test]
    fn problem_and_admin_reports_explain_themselves() {
        assert_eq!(Report::needs_admin().summary(), "证书状态: 需要管理员权限");
        let report = Report::problem("读取 EFI 变量 db 失败");
        assert_eq!(report.summary(), "读取 EFI 变量 db 失败");
    }

    #[test]
    fn secure_boot_classification_covers_uefi_enabled_disabled_and_legacy_bios() {
        assert_eq!(classify_secure_boot(Ok(1), Some(0), true), SecureBootState::Enabled);
        assert_eq!(classify_secure_boot(Ok(1), Some(1), true), SecureBootState::UefiDisabled);
        assert_eq!(classify_secure_boot(Ok(0), Some(0), true), SecureBootState::UefiDisabled);
        assert_eq!(
            classify_secure_boot(Err(ERROR_ENVVAR_NOT_FOUND), None, true),
            SecureBootState::UefiDisabled
        );
        assert_eq!(classify_secure_boot(Err(ERROR_INVALID_FUNCTION), None, false), SecureBootState::LegacyBios);
        assert_eq!(classify_secure_boot(Err(ERROR_INVALID_FUNCTION), None, true), SecureBootState::UefiDisabled);
        assert!(SecureBootState::Enabled.supports_cert_query());
        assert!(!SecureBootState::UefiDisabled.supports_cert_query());
        assert!(!SecureBootState::LegacyBios.supports_cert_query());
    }

    #[test]
    fn native_query_on_ci_runner_returns_a_consistent_report() {
        let report = run();
        assert_eq!(
            report.certificates.len(),
            if report.problem.is_some() || report.needs_admin {
                0
            } else {
                3
            }
        );
    }
}
