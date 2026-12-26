//! UTF-16 helpers.
//!
//! Every Win32 `W` entry point takes a NUL terminated UTF-16 buffer, so the
//! whole crate funnels its string conversion through these four functions
//! instead of repeating the dance at each call site.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};

/// NUL terminated UTF-16 buffer suitable for a `*const u16` Win32 parameter.
pub fn to_wide<S: AsRef<OsStr>>(value: S) -> Vec<u16> {
    value.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

/// Reads a NUL terminated UTF-16 buffer back into an [`OsString`].
///
/// Returns an empty string when the buffer is empty or completely filled with
/// NUL, which is what Win32 leaves behind when a call fails.
pub fn from_wide(buffer: &[u16]) -> OsString {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    OsString::from_wide(&buffer[..len])
}

/// Reads a NUL terminated UTF-16 buffer back into a [`String`], replacing any
/// unpaired surrogate with `U+FFFD`.
pub fn from_wide_string(buffer: &[u16]) -> String {
    from_wide(buffer).to_string_lossy().into_owned()
}

/// Trims trailing NULs from a fixed size Win32 output buffer in place.
pub fn trim_in_place(buffer: &mut [u16]) -> usize {
    match buffer.iter().position(|&c| c == 0) {
        Some(index) => index,
        None => buffer.len(),
    }
}

/// Packs an argument list into the single mutable UTF-16 command line that
/// `CreateProcessW` expects, quoting each element.
///
/// Quoting follows the `CommandLineToArgvW` rules: a run of backslashes that
/// precedes a quote is doubled so the quote survives parsing.
///
/// Every element is quoted by the same rule — *only when it needs it* — the
/// program name included. An unquoted `argv[0]` is harmless while its path has
/// no whitespace, and a path that does have whitespace is quoted, which is what
/// removes the token-splitting ambiguity this call is famous for.
pub fn build_command_line(program: &OsStr, args: &[OsString]) -> Vec<u16> {
    let mut line = String::new();
    append_quoted(&mut line, &program.to_string_lossy());
    for arg in args {
        line.push(' ');
        append_quoted(&mut line, &arg.to_string_lossy());
    }
    to_wide(line)
}

fn append_quoted(out: &mut String, value: &str) {
    let needs_quotes =
        value.is_empty() || value.contains(' ') || value.contains('\t') || value.contains('"');
    if !needs_quotes {
        out.push_str(value);
        return;
    }

    out.push('"');
    // `CommandLineToArgvW` rules: a run of `n` backslashes followed by a quote
    // is read back as `n / 2` backslashes plus a literal quote, so the run has
    // to be doubled (and one extra backslash added) around every quote we emit.
    let mut pending_backslashes = 0usize;
    for ch in value.chars() {
        match ch {
            '\\' => pending_backslashes += 1,
            '"' => {
                for _ in 0..(pending_backslashes * 2 + 1) {
                    out.push('\\');
                }
                pending_backslashes = 0;
                out.push('"');
            }
            _ => {
                for _ in 0..pending_backslashes {
                    out.push('\\');
                }
                pending_backslashes = 0;
                out.push(ch);
            }
        }
    }
    // The closing quote we are about to emit follows this run, so every
    // backslash in it must be doubled.
    for _ in 0..(pending_backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(program: &str, args: &[&str]) -> String {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let wide = build_command_line(OsStr::new(program), &args);
        let len = wide.iter().position(|&c| c == 0).unwrap();
        String::from_utf16(&wide[..len]).unwrap()
    }

    #[test]
    fn leaves_simple_arguments_unquoted() {
        assert_eq!(line("diskpart.exe", &["/s", "a.txt"]), "diskpart.exe /s a.txt");
    }

    #[test]
    fn quotes_arguments_containing_spaces() {
        // The program itself needs no quotes here, only the argument does.
        assert_eq!(
            line(r"C:\Bin\tools\oscdimg.exe", &["-lPAN DA"]),
            r#"C:\Bin\tools\oscdimg.exe "-lPAN DA""#
        );
    }

    #[test]
    fn quotes_a_program_path_containing_spaces() {
        // `CreateProcessW` with no separate application name splits the first
        // token on whitespace, so a path like this one *must* be quoted.
        assert_eq!(
            line(r"C:\Program Files\PanDa PE\tools\oscdimg.exe", &["-m"]),
            r#""C:\Program Files\PanDa PE\tools\oscdimg.exe" -m"#
        );
    }

    #[test]
    fn doubles_backslashes_before_a_closing_quote() {
        // A path that ends in a backslash must not escape the closing quote.
        assert_eq!(line("x.exe", &[r"C:\dir with space\"]), r#"x.exe "C:\dir with space\\""#);
    }

    #[test]
    fn escapes_embedded_quotes() {
        assert_eq!(line("x.exe", &[r#"say "hi""#]), r#"x.exe "say \"hi\"""#);
    }

    #[test]
    fn empty_arguments_are_quoted() {
        assert_eq!(line("x.exe", &[""]), r#"x.exe """#);
    }

    #[test]
    fn round_trips_through_wide_buffers() {
        let original = "分区标签";
        let wide = to_wide(original);
        assert_eq!(wide.len(), 5);
        assert_eq!(from_wide_string(&wide), original);
    }

    #[test]
    fn trims_at_first_nul() {
        let mut buffer = [b'a' as u16, b'b' as u16, 0, b'c' as u16];
        assert_eq!(trim_in_place(&mut buffer), 2);
    }
}
