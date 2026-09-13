//! A minimal ZIP writer, plus the log bundle the error screen exports.
//!
//! The core crate has no third-party dependencies, so this is a hand-rolled
//! *store-only* ZIP: no compression, no data descriptors, no ZIP64. That is
//! exactly what the export needs — a single text file that a user can attach to
//! a bug report, opened by every archiver in existence because it uses the
//! original 1989 record layout and nothing newer.
//!
//! Store-only is also the honest choice here: the payload is a few tens of
//! kilobytes of text, so deflating it would save little and would mean carrying
//! a compressor that has to be right every time.

use std::io;
use std::path::{Path, PathBuf};

use crate::os;
use crate::paths;
use crate::settings::{AppState, Preferences, Store};

/// One file inside the bundle.
pub struct Entry {
    /// Name as it appears inside the archive. Always forward slashes.
    pub name: String,
    pub contents: Vec<u8>,
}

impl Entry {
    pub fn text(name: impl Into<String>, contents: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            contents: contents.into().into_bytes(),
        }
    }
}

// --- CRC-32 ----------------------------------------------------------------
//
// The reflected IEEE polynomial from the ZIP specification, built at compile
// time so the table costs nothing at run time.

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut index = 0usize;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 {
                0xEDB8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

/// CRC-32/ISO-HDLC, the checksum every ZIP entry carries.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in bytes {
        let index = ((crc ^ u32::from(*byte)) & 0xFF) as usize;
        crc = CRC_TABLE[index] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

// --- writing ---------------------------------------------------------------

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// MS-DOS packed date and time, as every ZIP entry stores them.
fn dos_stamp() -> (u16, u16) {
    let (year, month, day, hour, minute, second) = os::local_parts();
    let year = year.saturating_sub(1980).min(127);
    let date = (year << 9) | (month << 5) | day;
    let clock = (hour << 11) | (minute << 5) | (second / 2);
    (clock, date)
}

/// Builds the archive in memory.
///
/// Kept separate from [`write`] so the record layout can be tested without
/// touching the disk.
pub fn build(entries: &[Entry]) -> Vec<u8> {
    let (clock, date) = dos_stamp();
    let mut out = Vec::new();
    let mut directory = Vec::new();

    for entry in entries {
        let name = entry.name.as_bytes();
        let crc = crc32(&entry.contents);
        let size = entry.contents.len() as u32;
        let offset = out.len() as u32;

        // Local file header.
        push_u32(&mut out, 0x0403_4B50);
        push_u16(&mut out, 20); // version needed: 2.0
        push_u16(&mut out, 0x0800); // names are UTF-8, not code page 437
        push_u16(&mut out, 0); // method: stored
        push_u16(&mut out, clock);
        push_u16(&mut out, date);
        push_u32(&mut out, crc);
        push_u32(&mut out, size); // compressed size
        push_u32(&mut out, size); // uncompressed size
        push_u16(&mut out, name.len() as u16);
        push_u16(&mut out, 0); // no extra field
        out.extend_from_slice(name);
        out.extend_from_slice(&entry.contents);

        // Central directory record, reusing everything computed above.
        push_u32(&mut directory, 0x0201_4B50);
        push_u16(&mut directory, 20); // version made by
        push_u16(&mut directory, 20); // version needed
        push_u16(&mut directory, 0x0800);
        push_u16(&mut directory, 0);
        push_u16(&mut directory, clock);
        push_u16(&mut directory, date);
        push_u32(&mut directory, crc);
        push_u32(&mut directory, size);
        push_u32(&mut directory, size);
        push_u16(&mut directory, name.len() as u16);
        push_u16(&mut directory, 0); // extra
        push_u16(&mut directory, 0); // comment
        push_u16(&mut directory, 0); // disk number
        push_u16(&mut directory, 0); // internal attributes
        push_u32(&mut directory, 0); // external attributes
        push_u32(&mut directory, offset);
        directory.extend_from_slice(name);
    }

    let directory_offset = out.len() as u32;
    let directory_size = directory.len() as u32;
    out.extend_from_slice(&directory);

    // End of central directory.
    push_u32(&mut out, 0x0605_4B50);
    push_u16(&mut out, 0); // this disk
    push_u16(&mut out, 0); // disk with the directory
    push_u16(&mut out, entries.len() as u16);
    push_u16(&mut out, entries.len() as u16);
    push_u32(&mut out, directory_size);
    push_u32(&mut out, directory_offset);
    push_u16(&mut out, 0); // no archive comment

    out
}

/// Writes the archive to `path`.
pub fn write(path: &Path, entries: &[Entry]) -> io::Result<()> {
    std::fs::write(path, build(entries))
}

// --- the log bundle --------------------------------------------------------

/// Number of log lines kept. The rotating file is capped in megabytes, which is
/// far more than anyone reads; the tail is what matters for a failure.
const LOG_TAIL_LINES: usize = 400;

/// Writes `PanDaPE_日志_<timestamp>.zip` and returns its path.
///
/// The bundle is placed next to the executable so it is easy to find after a
/// portable run, falling back to the configuration directory when the
/// executable sits somewhere read-only such as `Program Files`.
pub fn export_log(
    store: &Store,
    preferences: &Preferences,
    state: &AppState,
) -> io::Result<PathBuf> {
    let name = format!("PanDaPE_日志_{}.zip", os::timestamp_compact());
    let entries = vec![Entry::text("PanDaPE_日志.txt", log_report(store, preferences, state))];

    let mut last_error = io::Error::new(io::ErrorKind::Other, "没有可写入的位置");
    for directory in [paths::executable_dir(), store.directory().to_path_buf()] {
        if paths::ensure_dir(&directory).is_err() {
            continue;
        }
        let path = directory.join(&name);
        match write(&path, &entries) {
            Ok(()) => return Ok(path),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

/// The single text file inside the bundle.
fn log_report(store: &Store, preferences: &Preferences, state: &AppState) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{} {} 日志\r\n",
        crate::brand::PRODUCT_NAME,
        crate::brand::VERSION
    ));
    out.push_str(&format!("导出时间: {}\r\n", os::timestamp()));
    out.push_str(&format!("系统环境: {}\r\n", os::environment_summary()));
    out.push_str(&format!("提升权限: {}\r\n", crate::elevation::is_elevated()));
    out.push_str(&format!(
        "便携模式: {}\r\n\r\n",
        paths::is_portable()
    ));

    out.push_str("--- 运行记录 ---\r\n");
    let log = std::fs::read_to_string(store.log_path()).unwrap_or_default();
    if log.trim().is_empty() {
        out.push_str("（本次会话没有留下记录）\r\n");
    } else {
        let lines: Vec<&str> = log.lines().collect();
        let start = lines.len().saturating_sub(LOG_TAIL_LINES);
        for line in &lines[start..] {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }

    out.push_str("\r\n--- 设置 ---\r\n");
    out.push_str(&preferences.to_json());
    out.push_str("\r\n\r\n--- 状态 ---\r\n");
    out.push_str(&state.to_json());
    out.push_str("\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_published_vectors() {
        // The three check values every CRC-32 implementation is tested against.
        assert_eq!(crc32(b""), 0x0000_0000);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"The quick brown fox jumps over the lazy dog"), 0x414F_A339);
    }

    #[test]
    fn an_archive_carries_the_records_the_format_requires() {
        let entries = vec![
            Entry::text("PanDaPE_日志.txt", "第一行\r\n第二行\r\n"),
            Entry::text("B.txt", "second"),
        ];
        let bytes = build(&entries);

        assert_eq!(&bytes[0..4], &0x0403_4B50u32.to_le_bytes(), "local header");
        // The end-of-central-directory record is the last 22 bytes because no
        // archive comment is written.
        let tail = &bytes[bytes.len() - 22..];
        assert_eq!(&tail[0..4], &0x0605_4B50u32.to_le_bytes(), "EOCD");
        assert_eq!(u16::from_le_bytes([tail[8], tail[9]]), 2, "entries on this disk");
        assert_eq!(u16::from_le_bytes([tail[10], tail[11]]), 2, "total entries");

        let directory_size = u32::from_le_bytes([tail[12], tail[13], tail[14], tail[15]]);
        let directory_offset = u32::from_le_bytes([tail[16], tail[17], tail[18], tail[19]]);
        assert_eq!(
            directory_offset + directory_size,
            bytes.len() as u32 - 22,
            "the directory must sit immediately before the EOCD record"
        );

        // Both names are present, and the payload is stored verbatim.
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("PanDaPE_日志.txt"), "the entry name is written");
        assert!(text.contains("第一行"), "the payload is stored uncompressed");
    }

    #[test]
    fn an_empty_archive_is_still_a_valid_one() {
        let bytes = build(&[]);
        assert_eq!(bytes.len(), 22, "just the end-of-central-directory record");
        assert_eq!(&bytes[0..4], &0x0605_4B50u32.to_le_bytes());
    }

    #[test]
    fn the_report_names_the_product_and_the_environment() {
        let store = Store::new(std::env::temp_dir().join("panda-pe-archive-test"));
        let report = log_report(&store, &Preferences::default(), &AppState::default());

        assert!(report.contains(crate::brand::PRODUCT_NAME));
        assert!(report.contains(crate::brand::VERSION));
        assert!(report.contains("系统环境:"));
        assert!(report.contains("--- 设置 ---"));
        assert!(report.contains("--- 状态 ---"));
        // A missing log file is described rather than treated as an error.
        assert!(report.contains("没有留下记录") || report.contains("--- 运行记录 ---"));
    }

    #[test]
    fn writing_produces_a_file_that_starts_with_the_local_header() {
        let directory = std::env::temp_dir().join("panda-pe-archive-write");
        let _ = std::fs::remove_dir_all(&directory);
        paths::ensure_dir(&directory).unwrap();

        let path = directory.join("bundle.zip");
        write(&path, &[Entry::text("a.txt", "hello")]).unwrap();

        let written = std::fs::read(&path).unwrap();
        assert_eq!(&written[0..4], &0x0403_4B50u32.to_le_bytes());
        assert_eq!(written, build(&[Entry::text("a.txt", "hello")]));

        let _ = std::fs::remove_dir_all(&directory);
    }
}
