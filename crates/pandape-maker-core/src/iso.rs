//! Building the bootable image, and the checksum that goes beside it.
//!
//! Two external programs are involved and both are driven the way the XP-era
//! `IsoBuilderService` drove `oscdimg`, with one correction: the whole
//! `-bootdata:` expression is passed as **one** argument with **no quotation
//! marks in it**, because `oscdimg` parses that expression itself and the
//! argument list reaches it through `CreateProcess` rather than a shell. See
//! `boot_data_expression` for what carrying them cost.
//!
//! The EFI boot image is the only thing the certificate choice changes — the
//! payload ships one file per signing chain (`efisys-2011.bin` /
//! `efisys-2023.bin`) and `oscdimg` only accepts a single EFI boot entry, so
//! "both chains" is not an option an image can express.

use crate::error::{self, Failure, Stage};
use crate::icon::IconTint;
use crate::model::ChecksumAlgorithm;
use crate::paths;
use crate::process::CommandSpec;
use std::path::{Path, PathBuf};

/// Everything needed to build one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsoRequest {
    /// Staged directory tree that becomes the image root.
    pub source_dir: PathBuf,
    /// Where the `.iso` is written.
    pub output_path: PathBuf,
    pub volume_label: String,
    /// Selects `efisys-2023.bin` instead of the PCA 2011 image.
    pub cert_2023: bool,
    /// Write a checksum next to the image when the build finishes.
    pub write_checksum: bool,
    pub checksum: ChecksumAlgorithm,
    /// The colours the `Autorun.ico` at the image root is painted with.
    ///
    /// Carried in the request rather than looked up while the image is packed:
    /// the engine has no opinion about themes, and a plan is supposed to be a
    /// pure function of its request.
    pub icon: IconTint,
    /// 自定义内核来源：替换暂存目录 `BOOT\boot.wim` 的内核文件。
    pub kernel_source: PathBuf,
    /// 要一并拷入镜像外置 `PanDaPE\Drivers` 目录的外置驱动包。
    pub external_drivers: Vec<PathBuf>,
}

impl IsoRequest {
    pub fn new(
        source_dir: impl Into<PathBuf>,
        output_path: impl Into<PathBuf>,
        volume_label: impl Into<String>,
    ) -> Self {
        Self {
            source_dir: source_dir.into(),
            output_path: output_path.into(),
            volume_label: volume_label.into(),
            cert_2023: false,
            write_checksum: true,
            checksum: ChecksumAlgorithm::Sha256,
            icon: IconTint::default(),
            kernel_source: paths::boot_wim(),
            external_drivers: Vec::new(),
        }
    }

    /// The same request, painting its Autorun icon in `icon`.
    pub fn with_icon(mut self, icon: IconTint) -> Self {
        self.icon = icon;
        self
    }

    /// `etfsboot.com` — the BIOS boot sector.
    pub fn bios_boot_image(&self) -> PathBuf {
        paths::etfsboot_image()
    }

    /// The EFI boot image matching the chosen chain.
    pub fn efi_boot_image(&self) -> PathBuf {
        paths::efisys_image(self.cert_2023)
    }

    /// Side-car file: `D:\输出\x.iso` becomes `D:\输出\x.iso.sha256`.
    pub fn checksum_path(&self) -> PathBuf {
        let mut name = self.output_path.clone().into_os_string();
        name.push(".");
        name.push(self.checksum.extension());
        PathBuf::from(name)
    }

    /// What the completion screen shows as the certificate badge.
    pub fn cert_badge(&self) -> &'static str {
        if self.cert_2023 {
            "单证书（+2023）"
        } else {
            "单证书（2011）"
        }
    }
}

/// Why an image cannot be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IsoProblem {
    /// The staged tree is missing, the output directory does not exist or the
    /// output path cannot be written.
    Location(String),
    /// A bundled boot file or `oscdimg.exe` is not where it should be.
    MissingPayload(String),
    /// The volume label cannot be used.
    Label(String),
}

impl IsoProblem {
    pub fn failure(&self) -> Failure {
        let code = match self {
            IsoProblem::Location(_) => "PD-3001",
            IsoProblem::MissingPayload(_) => "PD-3002",
            IsoProblem::Label(_) => "PD-3002",
        };
        let failure = Failure::new(error::require(code));
        match self {
            IsoProblem::Location(detail)
            | IsoProblem::MissingPayload(detail)
            | IsoProblem::Label(detail) => failure.with_detail(detail.clone()),
        }
    }
}

impl From<IsoProblem> for Failure {
    fn from(problem: IsoProblem) -> Self {
        problem.failure()
    }
}

/// Builds the `oscdimg` invocation.
///
/// Existence checks run first so the user gets a specific message instead of an
/// `oscdimg` exit code.
pub fn build(request: &IsoRequest, oscdimg: &Path) -> Result<CommandSpec, IsoProblem> {
    if !request.source_dir.is_dir() {
        return Err(IsoProblem::Location(format!(
            "镜像源目录不存在: {}",
            request.source_dir.display()
        )));
    }
    if let Some(parent) = request.output_path.parent() {
        if !parent.as_os_str().is_empty() && !parent.is_dir() {
            return Err(IsoProblem::Location(format!(
                "输出目录不存在: {}",
                parent.display()
            )));
        }
    }
    if label_is_unusable(&request.volume_label) {
        return Err(IsoProblem::Label(format!(
            "ISO 卷标不可用: {:?}",
            request.volume_label
        )));
    }

    let bios = request.bios_boot_image();
    let efi = request.efi_boot_image();
    for (what, path) in [("BIOS 引导文件", &bios), ("EFI 引导文件", &efi)] {
        if !path.is_file() {
            return Err(IsoProblem::MissingPayload(format!(
                "{what}缺失: {}",
                path.display()
            )));
        }
    }
    if !oscdimg.is_file() {
        return Err(IsoProblem::MissingPayload(format!(
            "镜像生成工具缺失: {}",
            oscdimg.display()
        )));
    }

    // One argument, inner quotes *not* included: see `boot_data_expression`.
    let boot_data = boot_data_expression(request);

    Ok(CommandSpec::new(oscdimg)
        .args(["-m", "-n", "-o"])
        .arg(format!("-l{}", request.volume_label))
        .arg(boot_data)
        .arg(&request.source_dir)
        .arg(&request.output_path))
}

/// The `-bootdata:` expression that makes the image bootable.
///
/// It goes over as **one** argument and it must not contain any quotation marks.
///
/// `oscdimg` parses the expression itself — `#` separates the two boot entries,
/// `,` separates their fields — which is why the whole thing is a single
/// argument. The quotes are the trap: this argument list reaches the tool
/// through `CreateProcess`, with no shell in between, so a quote inside the
/// value is not syntax, it is part of the file name. `oscdimg` then reports
///
/// ```text
/// ERROR: Could not open boot sector file ""C:\...\etfsboot.com""
/// Error 123: The filename, directory name, or volume label syntax is incorrect.
/// ```
///
/// — note the doubled quotes — and every build fails.
///
/// The XP-era `IsoBuilderService` this follows did quote them, because it
/// assembled a command line for `cmd.exe`, where the quotes are what keep a path
/// with a space together. Nothing needs them now: a path with a space survives
/// precisely *because* the argument is not a command line.
fn boot_data_expression(request: &IsoRequest) -> String {
    format!(
        "-bootdata:2#p0,e,b{}#pEF,e,b{}",
        request.bios_boot_image().display(),
        request.efi_boot_image().display()
    )
}

/// The `certutil` invocation that hashes the finished image.
pub fn checksum_command(request: &IsoRequest) -> CommandSpec {
    CommandSpec::new("certutil.exe")
        .args(["-hashfile"])
        .arg(&request.output_path)
        .arg(request.checksum.certutil_name())
}

/// Pulls the digest out of `certutil -hashfile` output.
///
/// The surrounding lines are localised, so the digest is recognised by shape —
/// the first line that is nothing but hex digits — rather than by its caption.
pub fn parse_checksum(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let trimmed = line.trim();
        let expected = trimmed.len();
        let looks_like_a_digest = matches!(expected, 32 | 40 | 64 | 128)
            && trimmed.chars().all(|c| c.is_ascii_hexdigit());
        looks_like_a_digest.then(|| trimmed.to_lowercase())
    })
}

/// Contents of the side-car file.
///
/// Deliberately the single `<digest> *<name>` line that `certutil`-adjacent
/// tools and archivers understand, so the file is useful rather than decorative.
pub fn checksum_file_contents(digest: &str, image: &Path) -> String {
    let name = image
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| image.display().to_string());
    format!("{digest} *{name}\r\n")
}

/// The failure shown when the digest itself cannot be determined.
pub fn checksum_failure(detail: impl Into<String>) -> Failure {
    Failure::new(error::require("PD-3003")).with_detail(detail.into())
}

/// Verified-image stage, so the progress log can say what is happening.
pub fn verify_stage() -> Stage {
    Stage::Verify
}

/// The volume label becomes part of the `-l<label>` argument. Arguments are
/// handed to the process directly rather than through a shell, so spaces are
/// harmless; what cannot survive is an empty label or a control character,
/// which would end up inside the ISO/UDF volume descriptor.
fn label_is_unusable(label: &str) -> bool {
    label.trim().is_empty()
        || label.chars().count() > 32
        || label.chars().any(|c| c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> IsoRequest {
        IsoRequest::new(
            std::env::temp_dir(),
            std::env::temp_dir().join("PanDaPE_ISO.iso"),
            "PanDaPE-ISO",
        )
    }

    fn args_of(spec: &CommandSpec) -> Vec<String> {
        spec.arguments
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_boot_data_expression_is_one_argument_and_carries_no_quotes() {
        // Driven through the helper `build` itself calls, so this is a test of
        // the expression that reaches `oscdimg` rather than of a copy of the
        // format string kept beside it.
        let request = request();
        let expression = boot_data_expression(&request);

        assert!(expression.starts_with("-bootdata:2#p0,e,b"));
        assert!(expression.contains("#pEF,e,b"));
        // Exactly two separators: the two boot entries and nothing else.
        assert_eq!(expression.matches('#').count(), 2);

        // Not one quotation mark. The argument list reaches the tool through
        // `CreateProcess`, so a quote in the value is part of the path, and
        // `oscdimg` answers "Error 123: The filename, directory name, or volume
        // label syntax is incorrect" about a name made of quotes — which is what
        // the quotes used to cost on every build.
        assert_eq!(expression.matches('"').count(), 0, "{expression}");

        // Both boot images are named in full.
        assert!(expression.contains("etfsboot.com"), "{expression}");
        assert!(expression.contains("efisys-2011.bin"), "{expression}");
        assert!(expression.contains(&request.bios_boot_image().display().to_string()));
        assert!(expression.contains(&request.efi_boot_image().display().to_string()));
    }

    #[test]
    fn a_boot_image_path_with_a_space_survives_without_quotes() {
        // A path with a space is what the quotes were for. It is still safe,
        // because the expression is one argument rather than a command line for
        // a shell to split — so the protection is `CommandSpec`'s, not the
        // text's, and adding quotes back would break every other path.
        let spec = CommandSpec::new("oscdimg.exe")
            .args(["-m", "-n", "-o"])
            .arg("-lPanDaPE-ISO")
            .arg("-bootdata:2#p0,e,bC:\\boot files\\etfsboot.com#pEF,e,bC:\\boot files\\efisys.bin")
            .args([r"C:\stage", r"D:\out\x.iso"]);

        // Three switches, the label, the expression, the source and the
        // destination: the expression is a single element even though it is
        // full of spaces.
        assert_eq!(spec.arguments.len(), 7);
        let expression = spec.arguments[4].to_string_lossy();
        assert!(expression.starts_with("-bootdata:"), "{expression}");
        assert!(expression.contains(r"C:\boot files\etfsboot.com"), "{expression}");
    }

    #[test]
    fn the_certificate_choice_selects_the_efi_boot_image() {
        let mut request = request();
        assert!(request.efi_boot_image().ends_with("efisys-2011.bin"));
        assert_eq!(request.cert_badge(), "单证书（2011）");

        request.cert_2023 = true;
        assert!(request.efi_boot_image().ends_with("efisys-2023.bin"));
        assert_eq!(request.cert_badge(), "单证书（+2023）");

        // The BIOS boot sector is shared by both chains.
        assert!(request.bios_boot_image().ends_with("etfsboot.com"));
    }

    #[test]
    fn a_missing_source_directory_is_reported_before_running_anything() {
        let mut request = request();
        request.source_dir = PathBuf::from(r"C:\definitely\not\a\directory");
        let problem = build(&request, Path::new("oscdimg.exe")).unwrap_err();
        assert!(matches!(problem, IsoProblem::Location(_)), "{problem:?}");
        assert_eq!(problem.failure().code(), "PD-3001");
    }

    #[test]
    fn a_missing_boot_image_is_reported_as_a_payload_problem() {
        // The temp directory exists, but the payload files do not.
        let problem = build(&request(), Path::new("oscdimg.exe")).unwrap_err();
        assert!(
            matches!(problem, IsoProblem::MissingPayload(_)),
            "{problem:?}"
        );
        assert_eq!(problem.failure().code(), "PD-3002");
    }

    #[test]
    fn an_unusable_volume_label_is_refused() {
        for bad in ["", "   ", "with\ttab", "with\nnewline", "line\rbreak"] {
            let mut request = request();
            request.volume_label = bad.to_string();
            assert!(
                matches!(build(&request, Path::new("x.exe")), Err(IsoProblem::Label(_))),
                "{bad:?} should be refused"
            );
        }

        // A space is fine: the argument reaches the process directly, so there
        // is no shell to split it.
        assert!(!label_is_unusable("PanDa PE"));
        assert!(!label_is_unusable("PanDaPE-ISO"));

        // An over-long label would not fit the volume descriptor.
        assert!(label_is_unusable(&"L".repeat(33)));
        assert!(!label_is_unusable(&"L".repeat(32)));
    }

    #[test]
    fn the_digest_is_read_out_of_a_localised_certutil_report() {
        let chinese = "SHA256 的 D:\\输出\\PanDaPE_ISO.iso 哈希:\r\n\
                       a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90\r\n\
                       CertUtil: -hashfile 命令成功完成。\r\n";
        assert_eq!(
            parse_checksum(chinese).unwrap(),
            "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90"
        );

        let english = "MD5 hash of file image.iso:\r\n\
                       d41d8cd98f00b204e9800998ecf8427e\r\n\
                       CertUtil: -hashfile command completed successfully.\r\n";
        assert_eq!(
            parse_checksum(english).unwrap(),
            "d41d8cd98f00b204e9800998ecf8427e"
        );

        // Nothing digest-shaped means nothing to report.
        assert!(parse_checksum("CertUtil: 找不到文件").is_none());
        assert!(parse_checksum("").is_none());
    }

    #[test]
    fn the_digest_is_normalised_to_lower_case() {
        let report = "SHA1 hash:\r\nABCDEF0123456789ABCDEF0123456789ABCDEF01\r\n";
        assert_eq!(
            parse_checksum(report).unwrap(),
            "abcdef0123456789abcdef0123456789abcdef01"
        );
    }

    #[test]
    fn the_checksum_file_uses_the_standard_single_line_form() {
        let contents = checksum_file_contents(
            "d41d8cd98f00b204e9800998ecf8427e",
            Path::new(r"D:\输出\PanDaPE_ISO_20260913.iso"),
        );
        assert_eq!(
            contents,
            "d41d8cd98f00b204e9800998ecf8427e *PanDaPE_ISO_20260913.iso\r\n"
        );
    }

    #[test]
    fn the_side_car_name_follows_the_algorithm() {
        let mut request = request();
        assert!(request.checksum_path().ends_with("PanDaPE_ISO.iso.sha256"));

        request.checksum = ChecksumAlgorithm::Md5;
        assert!(request.checksum_path().ends_with("PanDaPE_ISO.iso.md5"));

        request.checksum = ChecksumAlgorithm::Sha1;
        assert!(request.checksum_path().ends_with("PanDaPE_ISO.iso.sha1"));
    }

    #[test]
    fn the_hash_command_passes_the_algorithm_certutil_expects() {
        let mut request = request();
        request.checksum = ChecksumAlgorithm::Sha256;
        let args = args_of(&checksum_command(&request));
        assert_eq!(args[0], "-hashfile");
        assert_eq!(args[2], "SHA256");
        assert!(args[1].ends_with("PanDaPE_ISO.iso"));

        request.checksum = ChecksumAlgorithm::Md5;
        assert_eq!(args_of(&checksum_command(&request))[2], "MD5");
    }
}
