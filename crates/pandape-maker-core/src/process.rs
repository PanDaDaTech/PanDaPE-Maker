//! Running the bundled helper executables.
//!
//! Every external tool is started **without a console window** and with its
//! stdout and stderr merged, which is what the old `CliToolRunner` did. Argument
//! lists are passed as an array rather than through `cmd.exe`, so a volume label
//! or a path can never be reinterpreted as shell syntax.

use crate::wide::{from_wide_string, to_wide};
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, ChildStderr, Command, Stdio};
use std::time::Duration;

/// `CREATE_NO_WINDOW`. Keeps the helper tools from flashing a console.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A program to run.
#[derive(Debug, Clone)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    /// Optional text written to the child's stdin (used by `diskpart /s -`).
    pub stdin: Option<String>,
    pub working_directory: Option<PathBuf>,
    /// When false the child inherits no console and no standard handles.
    pub capture_output: bool,
}

impl CommandSpec {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            arguments: Vec::new(),
            stdin: None,
            working_directory: None,
            capture_output: true,
        }
    }

    pub fn arg(mut self, value: impl AsRef<OsStr>) -> Self {
        self.arguments.push(value.as_ref().to_os_string());
        self
    }

    pub fn args<I, S>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        for value in values {
            self.arguments.push(value.as_ref().to_os_string());
        }
        self
    }

    pub fn stdin(mut self, text: impl Into<String>) -> Self {
        self.stdin = Some(text.into());
        self
    }

    pub fn current_dir(mut self, directory: impl Into<PathBuf>) -> Self {
        self.working_directory = Some(directory.into());
        self
    }

    /// The command line as the shell would see it, for the log file.
    pub fn describe(&self) -> String {
        let mut out = format!("\"{}\"", self.program.display());
        for argument in &self.arguments {
            out.push(' ');
            let text = argument.to_string_lossy();
            if text.contains(' ') {
                out.push_str(&format!("\"{text}\""));
            } else {
                out.push_str(&text);
            }
        }
        out
    }
}

/// One invocation in a plan.
///
/// Plans are built ahead of execution so that an invalid label or a missing
/// index is caught before anything is written, and so the whole sequence can be
/// asserted in a test.
#[derive(Debug, Clone)]
pub struct Step {
    /// Which part of the job this belongs to, for the error screen.
    pub stage: crate::error::Stage,
    /// Short caption for the progress log.
    pub label: &'static str,
    pub command: CommandSpec,
    /// True when a non-zero exit is **not** the job's failure.
    ///
    /// Everything that has to work leaves this false. The one exception is the
    /// last thing a layout does to an EFI volume — take its drive letter away —
    /// because a volume Windows never mounted has no letter to take, and the
    /// drive is finished either way. Reporting a finished drive as a failed job
    /// would send the user looking for a fault that is not there.
    pub best_effort: bool,
}

impl Step {
    pub fn new(stage: crate::error::Stage, label: &'static str, command: CommandSpec) -> Self {
        Self {
            stage,
            label,
            command,
            best_effort: false,
        }
    }

    /// The same step, with a failure that is not the job's failure.
    pub fn best_effort(mut self) -> Self {
        self.best_effort = true;
        self
    }
}

/// Result of one invocation.
#[derive(Debug, Clone, Default)]
pub struct CommandOutput {
    /// False when the process could not be created at all.
    pub started: bool,
    pub exit_code: u32,
    /// Merged stdout and stderr.
    pub output: String,
    /// `GetLastError` from the failed `CreateProcess`, when there was one.
    pub win32_error: Option<u32>,
}

impl CommandOutput {
    pub fn succeeded(&self) -> bool {
        self.started && self.exit_code == 0
    }

    /// Last `count` non-empty lines, used by the error reporter.
    pub fn tail(&self, count: usize) -> String {
        let mut lines: Vec<&str> = self
            .output
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        if lines.len() > count {
            lines.drain(..lines.len() - count);
        }
        lines.join("\r\n")
    }
}

fn build_command(spec: &CommandSpec) -> Command {
    let mut command = Command::new(&spec.program);
    command.args(&spec.arguments);
    command.creation_flags(CREATE_NO_WINDOW);

    // Helpers such as `oscdimg` look for their data files next to themselves, so
    // the working directory defaults to the executable's own folder.
    match &spec.working_directory {
        Some(directory) => {
            command.current_dir(directory);
        }
        None => {
            if let Some(parent) = spec.program.parent() {
                if !parent.as_os_str().is_empty() {
                    command.current_dir(parent);
                }
            }
        }
    }
    command
}

fn merge_streams(stdout: &[u8], stderr: &[u8]) -> String {
    let mut merged = decode_console(stdout);
    let errors = decode_console(stderr);
    if !errors.trim().is_empty() {
        if !merged.is_empty() && !merged.ends_with('\n') {
            merged.push_str("\r\n");
        }
        merged.push_str(&errors);
    }
    merged
}

fn drain_stdout(pipe: Option<ChildStdout>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    })
}

fn drain_stderr(pipe: Option<ChildStderr>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    })
}

fn write_child_stdin(child: &mut Child, text: &str) {
    use std::io::Write;
    if let Some(mut pipe) = child.stdin.take() {
        let _ = pipe.write_all(&encode_console(text));
        let _ = pipe.flush();
    }
}

/// Runs a command and waits for it to finish.
pub fn run(spec: &CommandSpec) -> CommandOutput {
    let mut command = build_command(spec);

    if spec.capture_output {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    } else {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }

    if spec.stdin.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }

    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return CommandOutput {
                started: false,
                exit_code: 0,
                output: String::new(),
                win32_error: error.raw_os_error().map(|code| code as u32),
            }
        }
    };

    let result = match spec.stdin {
        Some(ref text) => {
            // Feed stdin first, then collect the output.
            let mut child = child;
            write_child_stdin(&mut child, text);
            child.wait_with_output()
        }
        None => child.wait_with_output(),
    };

    match result {
        Ok(output) => CommandOutput {
            started: true,
            exit_code: output.status.code().unwrap_or(1) as u32,
            output: merge_streams(&output.stdout, &output.stderr),
            win32_error: None,
        },
        Err(error) => CommandOutput {
            started: true,
            exit_code: 1,
            output: format!("读取子进程输出失败: {error}"),
            win32_error: error.raw_os_error().map(|code| code as u32),
        },
    }
}

/// Like [`run`], but calls `on_tick` roughly every 300 ms while the child is
/// still running so callers can advance a progress bar during long tool runs
/// (e.g. `wimlib apply` / `capture`). Pipes are drained on reader threads so a
/// chatty helper can never fill its pipe buffer and deadlock.
pub fn run_with_heartbeat(spec: &CommandSpec, mut on_tick: impl FnMut()) -> CommandOutput {
    let mut command = build_command(spec);
    if spec.capture_output {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    } else {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }
    command.stdin(if spec.stdin.is_some() { Stdio::piped() } else { Stdio::null() });

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return CommandOutput {
                started: false,
                exit_code: 0,
                output: String::new(),
                win32_error: error.raw_os_error().map(|code| code as u32),
            }
        }
    };

    let out_handle = drain_stdout(child.stdout.take());
    let err_handle = drain_stderr(child.stderr.take());
    if let Some(ref text) = spec.stdin {
        write_child_stdin(&mut child, text);
    }

    let (exit_code, poll_err) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (status.code().unwrap_or(1) as u32, None),
            Ok(None) => {
                on_tick();
                std::thread::sleep(Duration::from_millis(300));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                break (1, Some(error));
            }
        }
    };

    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    if let Some(error) = poll_err {
        return CommandOutput {
            started: true,
            exit_code,
            output: format!("等待子进程结束失败: {error}"),
            win32_error: error.raw_os_error().map(|code| code as u32),
        };
    }
    CommandOutput {
        started: true,
        exit_code,
        output: merge_streams(&stdout, &stderr),
        win32_error: None,
    }
}

/// Starts a program and does not wait for it. Used by QEMU and by the
/// "open containing folder" action.
pub fn spawn_detached(spec: &CommandSpec) -> CommandOutput {
    let mut command = Command::new(&spec.program);
    command.args(&spec.arguments).creation_flags(CREATE_NO_WINDOW);
    match &spec.working_directory {
        Some(directory) => {
            command.current_dir(directory);
        }
        None => {
            if let Some(parent) = spec.program.parent() {
                if !parent.as_os_str().is_empty() {
                    command.current_dir(parent);
                }
            }
        }
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    match command.spawn() {
        Ok(_) => CommandOutput {
            started: true,
            exit_code: 0,
            output: String::new(),
            win32_error: None,
        },
        Err(error) => CommandOutput {
            started: false,
            exit_code: 0,
            output: String::new(),
            win32_error: error.raw_os_error().map(|code| code as u32),
        },
    }
}

/// Opens a folder in Explorer with the given file selected when possible.
pub fn reveal(path: &Path) -> bool {
    let arguments: Vec<OsString> = if path.is_dir() {
        vec![path.as_os_str().to_os_string()]
    } else {
        vec![
            OsString::from("/select,"),
            path.as_os_str().to_os_string(),
        ]
    };

    let spec = CommandSpec::new("explorer.exe").args(arguments);
    // Explorer returns a non-zero code even on success, so only the spawn
    // result is meaningful here.
    spawn_detached(&spec).started
}

// --- Code page handling ------------------------------------------------------
//
// The bundled helpers are console programs. On a Chinese system they emit GBK,
// not UTF-8, so their output is decoded through `MultiByteToWideChar` with the
// OEM code page rather than guessed at. The same applies to the text fed to
// `diskpart` on stdin, which may contain a localised volume label.

const CP_OEMCP: u32 = 1;
const CP_ACP: u32 = 0;

#[link(name = "kernel32")]
extern "system" {
    fn MultiByteToWideChar(
        code_page: u32,
        flags: u32,
        bytes: *const u8,
        byte_count: i32,
        buffer: *mut u16,
        buffer_len: i32,
    ) -> i32;

    fn WideCharToMultiByte(
        code_page: u32,
        flags: u32,
        text: *const u16,
        char_count: i32,
        bytes: *mut u8,
        byte_len: i32,
        default_char: *const u8,
        used_default: *mut i32,
    ) -> i32;

    fn FormatMessageW(
        flags: u32,
        source: *const core::ffi::c_void,
        message_id: u32,
        language_id: u32,
        buffer: *mut u16,
        size: u32,
        arguments: *const *const u16,
    ) -> u32;

    fn LocalFree(handle: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

/// Decodes console output using the OEM code page, falling back to the ANSI one
/// and finally to a lossy UTF-8 interpretation.
pub fn decode_console(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    // Rust helpers (`DriverIndexer`, `wimlib`) emit UTF-8; GBK decoding it as OEM
    // code page would produce mojibake without failing. Pure ASCII matches both.
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_string();
    }
    decode_with(CP_OEMCP, bytes)
        .or_else(|| decode_with(CP_ACP, bytes))
        .unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
}

fn decode_with(code_page: u32, bytes: &[u8]) -> Option<String> {
    let needed = unsafe {
        MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if needed <= 0 {
        return None;
    }

    let mut buffer = vec![0u16; needed as usize];
    let written = unsafe {
        MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            buffer.as_mut_ptr(),
            needed,
        )
    };
    if written <= 0 {
        return None;
    }
    buffer.truncate(written as usize);
    Some(crate::wide::from_wide_string(&buffer))
}

/// Encodes text for a child process's stdin using the OEM code page.
pub fn encode_console(text: &str) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let needed = unsafe {
        WideCharToMultiByte(
            CP_OEMCP,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    if needed <= 0 {
        return text.as_bytes().to_vec();
    }

    let mut bytes = vec![0u8; needed as usize];
    let written = unsafe {
        WideCharToMultiByte(
            CP_OEMCP,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            bytes.as_mut_ptr(),
            needed,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    bytes.truncate(written.max(0) as usize);
    bytes
}

const FORMAT_MESSAGE_ALLOCATE_BUFFER: u32 = 0x0000_0100;
const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x0000_1000;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x0000_0200;
const LANG_NEUTRAL: u32 = 0x00;

/// System text for a `GetLastError` value, without the trailing newline.
pub fn format_message(code: u32) -> Option<String> {
    let mut buffer: *mut u16 = std::ptr::null_mut();
    // SAFETY: with `FORMAT_MESSAGE_ALLOCATE_BUFFER` the system allocates the
    // buffer and hands ownership back through the `lpBuffer` parameter, which is
    // why the address of `buffer` is passed where the declaration expects a
    // `*mut u16`. The result is released with `LocalFree` below.
    let length = unsafe {
        FormatMessageW(
            FORMAT_MESSAGE_ALLOCATE_BUFFER
                | FORMAT_MESSAGE_FROM_SYSTEM
                | FORMAT_MESSAGE_IGNORE_INSERTS,
            std::ptr::null(),
            code,
            LANG_NEUTRAL,
            &mut buffer as *mut *mut u16 as *mut u16,
            0,
            std::ptr::null(),
        )
    };

    if length == 0 || buffer.is_null() {
        return None;
    }

    // SAFETY: `FormatMessageW` reported `length` initialised code units.
    let text = unsafe { from_wide_string(std::slice::from_raw_parts(buffer, length as usize)) };
    // SAFETY: the buffer came from `FormatMessageW` and must go back to
    // `LocalFree`.
    unsafe {
        LocalFree(buffer as *mut core::ffi::c_void);
    }

    let trimmed = text.trim_end_matches(['\r', '\n', ' ', '.']).to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Wide form of an argument list, for the callers that need raw UTF-16.
pub fn wide_arguments(values: &[OsString]) -> Vec<Vec<u16>> {
    values.iter().map(to_wide).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_merged_output_and_exit_code() {
        let spec = CommandSpec::new("cmd.exe")
            .args(["/c", "echo hello & echo oops 1>&2 & exit /b 3"]);
        let output = run(&spec);
        assert!(output.started, "cmd.exe should always start");
        assert!(output.output.contains("hello"), "got {:?}", output.output);
        assert!(output.output.contains("oops"), "got {:?}", output.output);
        assert_eq!(output.exit_code, 3);
        assert!(!output.succeeded());
    }

    #[test]
    fn heartbeat_runs_during_long_child_and_captures_merged_output() {
        use std::cell::Cell;
        let ticks = Cell::new(0u32);
        let spec = CommandSpec::new("ping.exe").args(["-n", "2", "127.0.0.1"]);
        let output = run_with_heartbeat(&spec, || ticks.set(ticks.get() + 1));
        assert!(output.started && output.succeeded(), "{output:?}");
        assert!(ticks.get() >= 1, "expected at least one heartbeat tick, got {ticks:?}");

        let spec = CommandSpec::new("cmd.exe")
            .args(["/c", "echo hello & echo oops 1>&2 & exit /b 3"]);
        let out2 = run_with_heartbeat(&spec, || {});
        assert_eq!(out2.exit_code, 3);
        assert!(out2.output.contains("hello") && out2.output.contains("oops"), "{}", out2.output);
    }

    #[test]
    fn reports_a_missing_program_without_panicking() {
        let spec = CommandSpec::new(r"C:\definitely\not\here.exe");
        let output = run(&spec);
        assert!(!output.started);
        assert!(output.win32_error.is_some());
        assert!(!output.succeeded());
    }

    #[test]
    fn feeds_stdin() {
        // `findstr` echoes the lines it matches, so a match proves stdin moved.
        let spec = CommandSpec::new("findstr.exe")
            .arg("needle")
            .stdin("first line\r\nneedle here\r\n");
        let output = run(&spec);
        assert!(output.started, "findstr should start");
        assert!(
            output.output.contains("needle here"),
            "got {:?}",
            output.output
        );
    }

    #[test]
    fn describe_quotes_only_what_needs_it() {
        let spec = CommandSpec::new(r"C:\Bin\tools\oscdimg.exe")
            .arg("-lPAN DA")
            .arg("-m");
        let text = spec.describe();
        assert!(text.starts_with(r#""C:\Bin\tools\oscdimg.exe""#));
        assert!(text.contains(r#""-lPAN DA""#));
        assert!(text.ends_with("-m"));
    }

    #[test]
    fn tail_returns_only_the_last_lines() {
        let output = CommandOutput {
            started: true,
            exit_code: 0,
            output: "a\r\n\r\nb\r\nc\r\nd\r\n".to_string(),
            win32_error: None,
        };
        assert_eq!(output.tail(2), "c\r\nd");
        assert_eq!(output.tail(99), "a\r\nb\r\nc\r\nd");
    }

    #[test]
    fn system_messages_are_readable() {
        // ERROR_ACCESS_DENIED is 5, ERROR_NOT_READY is 21.
        let denied = format_message(5).expect("access denied should resolve");
        assert!(!denied.is_empty());
        assert!(!denied.contains("\r\n"));

        let not_ready = format_message(21).expect("not ready should resolve");
        assert!(!not_ready.is_empty());
    }

    #[test]
    fn an_unknown_message_code_yields_nothing() {
        assert!(format_message(u32::MAX).is_none());
    }

    #[test]
    fn wide_arguments_are_nul_terminated() {
        let wide = wide_arguments(&[OsString::from("/U"), OsString::from("/PhyDrive:1")]);
        assert_eq!(wide.len(), 2);
        for argument in wide {
            assert_eq!(*argument.last().unwrap(), 0);
        }
    }

    #[test]
    fn ascii_console_output_round_trips() {
        assert_eq!(decode_console(b"DiskPart succeeded"), "DiskPart succeeded");
        assert_eq!(encode_console("select disk 1\r\n"), b"select disk 1\r\n");
        assert!(decode_console(b"").is_empty());
        assert!(encode_console("").is_empty());
    }

    #[test]
    fn localised_console_text_survives_a_round_trip() {
        // A volume label with Chinese characters has to reach `diskpart`
        // intact, and its reply has to come back readable.
        let label = "我的启动盘";
        let encoded = encode_console(label);
        if encoded.is_ascii() {
            // The active OEM code page cannot represent the text; the call must
            // still not corrupt or panic.
            assert!(!encoded.is_empty());
        } else {
            assert_eq!(decode_console(&encoded), label);
        }
    }
}
