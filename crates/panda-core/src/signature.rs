//! Asking the bundled certificate tool what this machine's EFI variables hold.
//!
//! `Bin\tools\efi_status.exe` reads the platform keys and the signature
//! database the firmware itself wrote, so the tool is the authority here and
//! this module does no security work of its own. All it does is turn the tool's
//! report into something the interface can show:
//!
//! ```text
//! --- 状态 ---
//! 未安装 CA2023
//! 已安装 CA2011 未吊销
//! 已安装 CA2011_Linux 未吊销
//! --- 详细 ---
//! ```
//!
//! # It has to be elevated, and it says so in its own words
//!
//! Run without administrator rights the tool does **not** fail. It prints
//!
//! ```text
//! 当前不是管理员身份，尝试以管理员身份重新启动...
//! 已请求提权，请允许UAC提示后再次运行。
//! ```
//!
//! and exits with status 0 after asking Windows for a `runas` relaunch of
//! itself. From this side that is a *successful* run that happens to contain no
//! certificate, which is why [`Report::needs_admin`] exists: the alternative
//! was to report "status unknown" for a condition the interface can name
//! exactly, and can tell the user how to fix.
//!
//! The relaunched copy writes to its own console, so its answer cannot be read
//! back here. That is the reason the interface asks for the query to be run
//! elevated rather than trying to elevate the query.

use crate::paths;
use crate::process::{self, CommandSpec};

/// The heading the three answer lines follow.
const STATUS_HEADER: &str = "--- 状态 ---";

/// The heading that ends them again. Everything after it is the tool's
/// long-form dump, which repeats certificate names and would otherwise be
/// parsed as more answers.
const DETAIL_HEADER: &str = "--- 详细 ---";

/// What the tool prints as its first line when it is not elevated.
///
/// Matched as a whole line and not as a substring: the phrase also appears
/// inside the second line's explanation, and a tool that one day grows a
/// `--verbose` flag should not be able to make this fire twice.
const NOT_ELEVATED: &str = "当前不是管理员身份，尝试以管理员身份重新启动...";

/// One entry of the firmware's certificate database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// `CA2011`, `CA2011_Linux` or `CA2023` — the names the tool itself uses,
    /// kept verbatim so a name the tool adds later needs no change here.
    pub name: String,
    pub installed: bool,
    /// `None` when the certificate is absent, because an absent certificate is
    /// neither revoked nor un-revoked, and `None` when the tool printed a
    /// revocation word this build does not know.
    pub revoked: Option<bool>,
}

impl Certificate {
    /// The certificate as a phrase: `CA2011 已安装`, `CA2023 未安装`,
    /// `CA2011 已吊销`.
    ///
    /// A revoked certificate reads as revoked rather than as "installed but
    /// revoked", because a revoked entry is precisely the one a user needs to
    /// notice and burying it after 已安装 works against that.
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

/// What one run of the tool said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub certificates: Vec<Certificate>,
    /// True when the tool refused to work because it was not elevated.
    pub needs_admin: bool,
    /// Set when the question could not be put to the tool at all — the
    /// executable is missing, or Windows would not start it.
    pub problem: Option<String>,
    /// Everything the tool printed, for the log and for the error screen.
    pub raw: String,
}

impl Report {
    /// Reads the tool's output.
    ///
    /// Never fails: an output this cannot make sense of becomes a report with
    /// no certificates in it and the raw text kept, which the interface shows
    /// as "status unknown" with the tool's own words underneath. A parse
    /// function that returned `None` here would only move the same decision one
    /// frame up.
    pub fn from_output(output: &str) -> Self {
        let needs_admin = output
            .lines()
            .any(|line| line.trim() == NOT_ELEVATED);

        let mut certificates = Vec::new();
        let mut inside = false;

        for line in output.lines() {
            let line = line.trim();

            // Both headings are the only lines that start with a dash, which is
            // what keeps a certificate name out of the state machine.
            if line == STATUS_HEADER {
                inside = true;
                continue;
            }
            if line.starts_with("---") || line == DETAIL_HEADER {
                inside = false;
                continue;
            }
            if !inside {
                continue;
            }

            if let Some(certificate) = parse_entry(line) {
                certificates.push(certificate);
            }
        }

        Self {
            certificates,
            needs_admin,
            problem: None,
            raw: output.to_string(),
        }
    }

    /// A report for a question that could not be asked.
    pub fn problem(text: impl Into<String>) -> Self {
        Self {
            certificates: Vec::new(),
            needs_admin: false,
            problem: Some(text.into()),
            raw: String::new(),
        }
    }

    /// The line the local-mode card shows.
    ///
    /// One line by design: it lands in a `·`-separated metadata row, so a
    /// second line here would read as a second fact and a `·` of its own would
    /// split one certificate's state from its name.
    ///
    /// The `_Linux` entries the tool prints are left out. They are the same
    /// certificate enrolled in the same variable for a second boot loader — the
    /// tool lists them separately because it is reporting what is *in* the
    /// variable, not what the user has to decide — and a one-line summary that
    /// names `CA2011` twice says one thing twice while pushing the sentence off
    /// the row it lives in. `CA2011_Linux` alone still counts: if every entry
    /// the tool reported is a Linux one, nothing is filtered, because a state
    /// the user needs to see is worth more than a short line.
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

        let all: Vec<&Certificate> = self.certificates.iter().collect();
        let desktop: Vec<&Certificate> = all
            .iter()
            .copied()
            .filter(|certificate| !is_linux_variant(certificate))
            .collect();

        let listed = if desktop.is_empty() { &all } else { &desktop };

        let parts: Vec<String> = listed
            .iter()
            .map(|certificate| certificate.label())
            .collect();
        format!("证书: {}", parts.join("、"))
    }

    /// Whether there is a certificate the user should act on.
    pub fn has_revoked(&self) -> bool {
        self.certificates
            .iter()
            .any(|certificate| certificate.installed && certificate.revoked == Some(true))
    }
}

/// Whether this is the `_Linux` twin of a certificate the tool also reports for
/// Windows.
///
/// The suffix is the tool's own, so it is matched as a suffix rather than
/// guessed at from a list of names: a certificate this build has never heard of
/// and one the tool adds next year are filtered by the same rule, and a name
/// that merely *contains* `_Linux` is left alone.
fn is_linux_variant(certificate: &Certificate) -> bool {
    certificate.name.ends_with("_Linux")
}

/// Reads one `已安装 <name> [<revocation>]` / `未安装 <name>` line.
///
/// The revocation word is looked up rather than required, because the tool
/// omits it entirely for the certificates it did not find.
fn parse_entry(line: &str) -> Option<Certificate> {
    let (installed, rest) = if let Some(rest) = line.strip_prefix("已安装 ") {
        (true, rest)
    } else if let Some(rest) = line.strip_prefix("未安装 ") {
        (false, rest)
    } else {
        return None;
    };

    let mut words = rest.split_whitespace();
    let name = words.next()?;
    if name.is_empty() {
        return None;
    }

    let revoked = if installed {
        match words.next() {
            Some("已吊销") => Some(true),
            Some("未吊销") => Some(false),
            _ => None,
        }
    } else {
        None
    };

    Some(Certificate {
        name: name.to_string(),
        installed,
        revoked,
    })
}

/// The command that asks the question.
///
/// Output is captured, and the working directory is left unset so that
/// `process::run` defaults it to the tool's own folder — which is what a tool
/// that ever grows a side-by-side data file will expect.
pub fn spec() -> CommandSpec {
    CommandSpec::new(paths::efi_status_executable())
}

/// Runs the tool and reports what it said.
///
/// Blocking, so the caller has to be a worker thread rather than the interface
/// thread. Elevation is not attempted here: the tool relaunches itself through
/// `runas` when it needs to, and a `runas` from this side would put the answer
/// in a console nothing can read.
pub fn run() -> Report {
    let executable = paths::efi_status_executable();
    if !executable.is_file() {
        return Report::problem(format!("未找到证书查询工具：{}", executable.display()));
    }

    let output = process::run(&spec());
    if !output.started {
        return Report::problem(match output.win32_error {
            Some(code) => format!("无法运行证书查询工具（系统错误 {code}）"),
            None => "无法运行证书查询工具".to_string(),
        });
    }

    let mut report = Report::from_output(&output.output);

    // A run with no answers and no explanation is the one case the interface
    // cannot narrate on its own, so the tool's last words become the reason.
    if report.certificates.is_empty() && !report.needs_admin {
        let tail = output.tail(3);
        report.problem = Some(if tail.is_empty() {
            "证书查询工具没有返回任何内容".to_string()
        } else {
            tail.replace("\r\n", " ").replace('\n', " ")
        });
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact wording of the tool's report, copied from a real run on a
    /// machine with the 2011 chain installed and the 2023 one not.
    const REAL: &str = "--- 状态 ---\r\n\
                        未安装 CA2023\r\n\
                        已安装 CA2011 未吊销\r\n\
                        已安装 CA2011_Linux 未吊销\r\n\
                        --- 详细 ---\r\n\
                        CA2011 Microsoft Corporation UEFI CA 2011\r\n";

    /// And the exact wording of a run without administrator rights.
    const UNELEVATED: &str = "当前不是管理员身份，尝试以管理员身份重新启动...\r\n\
                              已请求提权，请允许UAC提示后再次运行。\r\n";

    #[test]
    fn the_three_certificates_of_a_real_run_are_read() {
        let report = Report::from_output(REAL);

        let names: Vec<&str> = report
            .certificates
            .iter()
            .map(|certificate| certificate.name.as_str())
            .collect();
        assert_eq!(names, ["CA2023", "CA2011", "CA2011_Linux"]);

        assert!(!report.certificates[0].installed);
        assert!(report.certificates[1].installed);
        assert_eq!(report.certificates[1].revoked, Some(false));

        assert!(!report.needs_admin);
        assert_eq!(report.problem, None);
    }

    #[test]
    fn the_detail_block_does_not_add_certificates() {
        // The detail block repeats the certificate names, so a parser that
        // looked at the whole output rather than the block between the two
        // headings would report CA2011 twice.
        let report = Report::from_output(REAL);
        assert_eq!(report.certificates.len(), 3);
    }

    #[test]
    fn a_refusal_to_run_unelevated_is_recognised_as_such() {
        let report = Report::from_output(UNELEVATED);

        assert!(report.needs_admin, "the tool said so in as many words");
        assert!(report.certificates.is_empty());
        assert!(
            report.problem.is_none(),
            "a refusal is an answer, not a failure to ask"
        );
    }

    #[test]
    fn an_unelevated_run_explains_itself_rather_than_saying_unknown() {
        let report = Report::from_output(UNELEVATED);
        assert_eq!(report.summary(), "证书状态: 需要管理员权限");
    }

    #[test]
    fn a_revoked_certificate_reads_as_revoked() {
        let report = Report::from_output("--- 状态 ---\n已安装 CA2011 已吊销\n");

        assert_eq!(report.certificates[0].revoked, Some(true));
        assert_eq!(report.summary(), "证书: CA2011 已吊销");
        assert!(report.has_revoked());
    }

    #[test]
    fn the_summary_lists_every_certificate_on_one_line() {
        let report = Report::from_output(REAL);

        assert_eq!(report.summary(), "证书: CA2023 未安装、CA2011 已安装");
        assert!(
            !report.summary().contains('·'),
            "the metadata row joins its items with that character"
        );
    }

    #[test]
    fn the_linux_twin_of_a_certificate_is_not_a_second_certificate() {
        // `CA2011_Linux` is the same certificate enrolled for the Linux loader.
        // Naming it again makes the row longer without telling the user anything
        // they have to decide about — see `Report::summary`.
        let report = Report::from_output(REAL);

        assert!(
            report
                .certificates
                .iter()
                .any(|certificate| certificate.name == "CA2011_Linux"),
            "it is still parsed; only the sentence leaves it out"
        );
        assert!(!report.summary().contains("Linux"));
    }

    #[test]
    fn a_report_of_nothing_but_linux_entries_still_names_them() {
        // Filtering must not be able to turn a certificate into no sentence at
        // all: a machine where the Windows entry is missing and the Linux one is
        // there is exactly the machine whose user needs to read the line.
        let report = Report::from_output("--- 状态 ---\n已安装 CA2011_Linux\n");

        assert_eq!(report.summary(), "证书: CA2011_Linux 已安装");
    }

    #[test]
    fn output_with_no_heading_at_all_is_unknown_rather_than_empty() {
        let report = Report::from_output("something went sideways\n");

        assert!(report.certificates.is_empty());
        assert!(!report.needs_admin);
        assert_eq!(report.summary(), "证书状态: 未能读取");
    }

    #[test]
    fn a_missing_tool_names_the_path_it_looked_for() {
        let report = Report::problem("未找到证书查询工具：C:\\x\\efi_status.exe");
        assert!(report.summary().contains("efi_status.exe"));
    }

    #[test]
    fn the_command_runs_the_bundled_tool() {
        let spec = spec();

        assert!(
            spec.program.ends_with(r"Bin\tools\efi_status.exe"),
            "got {}",
            spec.program.display()
        );
        assert!(spec.arguments.is_empty(), "the tool takes no arguments");
        assert!(spec.capture_output, "its answer is the whole point");
    }
}
