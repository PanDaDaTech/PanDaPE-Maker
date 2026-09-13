//! Planning the disk layout.
//!
//! Nothing here touches a device: every function returns a list of
//! [`Step`]s — a stage, a caption and a [`CommandSpec`] — which the caller runs
//! in order. That keeps the whole layout auditable in tests, and it means a
//! mistake in a label or an index is caught **before** anything is erased.
//!
//! The sequences below are not guesses: they are the ones the XP-era
//! `PartitionStrategy.cpp` actually issued, transcribed with the same argument
//! order and the same quoting rules.
//!
//! ## What was deliberately dropped
//!
//! The legacy code carried a second engine (`gdisk32` + `fbinst --raw`) beside
//! the `diskpart` one. It is not reproduced here:
//!
//! * the product never selected it — `PartitionEngine` defaulted to `Diskpart`
//!   and the interface has no engine selector, so it was dead code;
//! * its two- and three-partition variants contradicted themselves about which
//!   BOOTICE partition index held the EFI volume (one step activated index 0
//!   while a later step hid index 1, both labelled "EFI"), so re-deriving it
//!   would have meant shipping a layout nobody could verify.
//!
//! ## One deviation, on purpose
//!
//! The legacy three-partition script shrank the data volume by the EFI size and
//! then created the EFI partition **without** a size, which consumes the whole
//! unallocated region. That leaves nothing behind, so the follow-up "EFI_EX"
//! partition of the dual-certificate layout could never be created. Here the
//! shrink covers the sum of both EFI partitions and both are created with an
//! explicit size — the same shape the legacy two-partition script already used.

use crate::error::{self, Failure, Stage};
use crate::model::{BootType, FsType, PartitionMode};
use crate::paths;
use crate::process::{CommandSpec, Step};
use std::path::PathBuf;

/// Size of the EFI partition, in MiB. Wide enough for the boot manager and a
/// certificate swap without wasting space on a small stick.
pub const EFI_SIZE_MIB: u32 = 600;
/// Size of the second EFI partition used by the multi-certificate layout.
pub const EFI_EX_SIZE_MIB: u32 = 100;
/// Volume label of the EFI partition. Not configurable: it is what the tooling
/// and the user look for when swapping certificates.
pub const EFI_LABEL: &str = "EFI";
/// Volume label of the second certificate partition.
pub const EFI_EX_LABEL: &str = "EFI_EX";

/// Space reserved ahead of the data partition in the three-partition layout,
/// in KiB — `diskpart` measures `offset=` in kilobytes, so this is ≈10 MiB.
const UD_OFFSET_KIB: u32 = 10_240;

/// The external programs the layout needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolPaths {
    /// System tool, resolved through `PATH`.
    pub diskpart: PathBuf,
    pub bootice: PathBuf,
    pub fbinst: PathBuf,
    pub fatio: PathBuf,
    /// `ud.fba`, loaded into the hidden UD area of the three-partition layout.
    pub ud_image: PathBuf,
}

impl Default for ToolPaths {
    fn default() -> Self {
        Self::bundled()
    }
}

impl ToolPaths {
    /// The layout shipped next to the executable.
    pub fn bundled() -> Self {
        Self {
            diskpart: paths::diskpart_executable(),
            bootice: paths::bootice_executable(),
            fbinst: paths::fbinst_executable(),
            fatio: paths::fatio_executable(),
            ud_image: paths::ud_image(),
        }
    }

    /// Every path that must exist before a job may start.
    pub fn required_for(&self, mode: PartitionMode) -> Vec<(&'static str, &PathBuf)> {
        let mut required = vec![("diskpart", &self.diskpart), ("BOOTICE", &self.bootice)];
        if mode == PartitionMode::Single {
            required.push(("fbinst", &self.fbinst));
            required.push(("fatio", &self.fatio));
        }
        if mode == PartitionMode::Triple {
            required.push(("fbinst", &self.fbinst));
            required.push(("ud.fba", &self.ud_image));
        }
        required
    }
}

/// What the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutRequest {
    /// Zero-based physical disk number.
    pub disk_index: i32,
    pub mode: PartitionMode,
    /// File system for the data partition. Ignored for the single-partition
    /// layout, which [`LayoutRequest::effective_fs`] pins to FAT32.
    pub fs: FsType,
    pub data_label: String,
    pub efi_size_mib: u32,
    pub efi_ex_size_mib: u32,
    /// True for `多证书支持`: a second FAT32 partition carries the CA 2023 chain.
    pub dual_cert: bool,
    /// Legacy BIOS emulation. Only the three-partition layout offers it.
    pub boot_type: BootType,
}

impl LayoutRequest {
    pub fn new(
        disk_index: i32,
        mode: PartitionMode,
        fs: FsType,
        data_label: impl Into<String>,
    ) -> Self {
        Self {
            disk_index,
            mode,
            fs,
            data_label: data_label.into(),
            efi_size_mib: EFI_SIZE_MIB,
            efi_ex_size_mib: EFI_EX_SIZE_MIB,
            dual_cert: false,
            boot_type: BootType::UsbHdd,
        }
    }

    pub fn with_dual_cert(mut self, dual_cert: bool) -> Self {
        self.dual_cert = dual_cert;
        self
    }

    pub fn with_boot_type(mut self, boot_type: BootType) -> Self {
        self.boot_type = boot_type;
        self
    }

    /// The file system actually written to the data partition.
    pub fn effective_fs(&self) -> FsType {
        match self.mode {
            // Firmware only reads the boot path from FAT32 or NTFS, and the
            // single-partition layout has no hidden volume to fall back on.
            PartitionMode::Single => FsType::Fat32,
            // Ventoy builds its own file system; the value is unused.
            PartitionMode::Ventoy => FsType::ExFat,
            PartitionMode::Double | PartitionMode::Triple => self.fs,
        }
    }

    /// The emulation type that actually applies: the interface only exposes the
    /// choice for the three-partition layout, so anything else behaves as
    /// USB-HDD no matter what was left over in the configuration.
    pub fn boot_type_in_effect(&self) -> BootType {
        if self.mode.exposes_boot_mode() {
            self.boot_type
        } else {
            BootType::UsbHdd
        }
    }
}

/// Where each visible partition sits, **zero-based**, the way BOOTICE counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartitionLayout {
    pub data: i32,
    pub efi: i32,
    /// `-1` when the layout has no second certificate partition.
    pub efi_ex: i32,
}

impl PartitionLayout {
    fn data_and_efi() -> Self {
        Self {
            data: 0,
            efi: 1,
            efi_ex: -1,
        }
    }

    fn with_extra_efi() -> Self {
        Self {
            data: 0,
            efi: 1,
            efi_ex: 2,
        }
    }
}

/// Why a plan could not be produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanProblem {
    /// The volume could not be mapped to a physical disk, so there is nothing
    /// safe to address.
    NoDisk,
    /// A volume label is empty or contains a character a partition tool would
    /// misinterpret.
    Label(String),
    /// The layout belongs to another component; see `ventoy`.
    ManagedElsewhere,
}

impl PlanProblem {
    /// The failure the interface shows.
    pub fn failure(&self) -> Failure {
        match self {
            PlanProblem::NoDisk => Failure::new(error::require("PD-1001"))
                .with_detail("无法把所选卷映射到物理磁盘，已中止以免写错设备"),
            PlanProblem::Label(detail) => {
                Failure::new(error::require("PD-1005")).with_detail(detail.clone())
            }
            PlanProblem::ManagedElsewhere => Failure::new(error::require("PD-1005"))
                .with_detail("Ventoy 模式由 Ventoy 组件自行分区，不经过内置分区计划"),
        }
    }
}

impl From<PlanProblem> for Failure {
    fn from(problem: PlanProblem) -> Self {
        problem.failure()
    }
}

/// Builds the full plan for a fresh layout.
///
/// Returns every step that will run, or an error describing what is wrong.
/// Nothing is executed.
pub fn plan(request: &LayoutRequest, tools: &ToolPaths) -> Result<Vec<Step>, PlanProblem> {
    if request.disk_index < 0 {
        return Err(PlanProblem::NoDisk);
    }
    validate_label(&request.data_label)?;

    match request.mode {
        PartitionMode::Single => Ok(single(request, tools)),
        PartitionMode::Double => Ok(double(request, tools)),
        PartitionMode::Triple => Ok(triple(request, tools)),
        PartitionMode::Ventoy => Err(PlanProblem::ManagedElsewhere),
    }
}

/// The plan behind "还原磁盘": erase the media and leave one ordinary volume
/// the user can drop files onto. `clean` already discards the old MBR and any
/// hidden partitions, so no boot-code rewrite is needed.
pub fn restore(
    disk_index: i32,
    label: &str,
    fs: FsType,
    tools: &ToolPaths,
) -> Result<Vec<Step>, PlanProblem> {
    if disk_index < 0 {
        return Err(PlanProblem::NoDisk);
    }
    validate_label(label)?;

    let script = finish(format!(
        "select disk {disk_index}\r\nclean\r\ncreate partition primary\r\n\
         format fs={} label=\"{label}\" quick\r\nassign\r\n",
        fs.diskpart_name()
    ));

    Ok(vec![step(
        Stage::Cleanup,
        "清除分区并重建",
        CommandSpec::new(&tools.diskpart).stdin(script),
    )])
}

// --- the three layouts ------------------------------------------------------

/// Single partition: `fbinst` lays the whole stick out as raw FAT32, `fatio`
/// labels it and BOOTICE installs the boot code. `diskpart` is not involved,
/// which is why this path needs two more bundled tools than the others.
fn single(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let disk = request.disk_index;
    let device = format!("(hd{disk})");

    let mut format = CommandSpec::new(&tools.fbinst)
        .arg(&device)
        .args(["format", "--force", "--raw", "--fat32", "--align"]);
    for flag in boot_type_flags(request.boot_type_in_effect()) {
        format = format.arg(flag);
    }

    vec![
        step(Stage::Partition, "创建分区并格式化", format),
        step(
            Stage::Format,
            "设置卷标",
            CommandSpec::new(&tools.fatio)
                .arg("label")
                .arg(disk.to_string())
                .arg("1")
                .arg(&request.data_label),
        ),
        step(
            Stage::WriteBoot,
            "写入主引导记录",
            bootice_mbr(tools, disk),
        ),
        step(
            Stage::WriteBoot,
            "激活引导分区",
            bootice_activate(tools, disk, 0),
        ),
        step(
            Stage::WriteBoot,
            "写入分区引导记录",
            bootice_pbr(tools, disk, 0),
        ),
    ]
}

/// Two partitions: DATA in front, a hidden FAT32 EFI volume behind it.
/// `diskpart` does the layout, BOOTICE the boot code.
fn double(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let (script, layout) = diskpart_double(request);
    let mut steps = vec![diskpart_step(script)];
    // The EFI volume carries the boot manager, so it is the one activated.
    steps.extend(bootice_post_process(
        request.disk_index,
        tools,
        layout,
        true,
    ));
    steps
}

/// Three partitions: a reserved UD area at the front, the data partition, and a
/// hidden EFI volume. The data partition is what boots, so BOOTICE activates it.
fn triple(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let (script, layout) = diskpart_triple(request);
    let disk = request.disk_index;
    let device = format!("(hd{disk})");

    let mut ud_format = CommandSpec::new(&tools.fbinst).arg(&device).arg("format");
    for flag in boot_type_flags(request.boot_type_in_effect()) {
        ud_format = ud_format.arg(flag);
    }
    ud_format = ud_format.arg("--align");

    let mut steps = vec![
        diskpart_step(script),
        step(Stage::Partition, "创建 UD 分区", ud_format),
        step(
            Stage::CopyFiles,
            "写入 UD 启动文件",
            CommandSpec::new(&tools.fbinst)
                .arg(&device)
                .arg("load")
                .arg(&tools.ud_image),
        ),
    ];
    steps.extend(bootice_post_process(
        request.disk_index,
        tools,
        layout,
        false,
    ));
    steps
}

// --- diskpart scripts -------------------------------------------------------

fn diskpart_double(request: &LayoutRequest) -> (String, PartitionLayout) {
    let disk = request.disk_index;
    let fs = request.effective_fs().diskpart_name();

    let mut script = format!("select disk {disk}\r\nclean\r\nconvert mbr\r\n");
    script.push_str("create partition primary\r\n");
    script.push_str(&format!(
        "format fs={fs} label=\"{}\" quick\r\nassign\r\n",
        request.data_label
    ));
    script.push_str("select partition 1\r\n");

    if request.dual_cert {
        let shrink = request.efi_size_mib + request.efi_ex_size_mib;
        script.push_str(&format!("shrink desired={shrink}\r\n"));
        script.push_str(&format!(
            "create partition primary size={}\r\n",
            request.efi_size_mib
        ));
        script.push_str(&format!("format fs=FAT32 label=\"{EFI_LABEL}\" quick\r\n"));
        script.push_str(&format!(
            "create partition primary size={}\r\n",
            request.efi_ex_size_mib
        ));
        script.push_str(&format!("format fs=FAT32 label=\"{EFI_EX_LABEL}\" quick\r\n"));
        (finish(script), PartitionLayout::with_extra_efi())
    } else {
        script.push_str(&format!("shrink desired={}\r\n", request.efi_size_mib));
        script.push_str("create partition primary\r\n");
        script.push_str(&format!("format fs=FAT32 label=\"{EFI_LABEL}\" quick\r\n"));
        (finish(script), PartitionLayout::data_and_efi())
    }
}

fn diskpart_triple(request: &LayoutRequest) -> (String, PartitionLayout) {
    let disk = request.disk_index;
    let fs = request.effective_fs().diskpart_name();

    // `clean` runs twice on purpose: some devices leave an OEM or recovery
    // partition behind that a single pass does not always release.
    let mut script = format!(
        "select disk {disk}\r\nclean\r\nclean\r\n\
         create partition primary offset={UD_OFFSET_KIB}\r\n"
    );
    script.push_str(&format!(
        "format fs={fs} label=\"{}\" quick\r\nassign\r\n",
        request.data_label
    ));
    script.push_str("select partition 1\r\n");

    let shrink = if request.dual_cert {
        request.efi_size_mib + request.efi_ex_size_mib
    } else {
        request.efi_size_mib
    };
    script.push_str(&format!("shrink desired={shrink}\r\n"));
    script.push_str(&format!(
        "create partition primary size={}\r\n",
        request.efi_size_mib
    ));
    script.push_str(&format!("format fs=FAT32 label=\"{EFI_LABEL}\" quick\r\n"));

    let layout = if request.dual_cert {
        script.push_str(&format!(
            "create partition primary size={}\r\n",
            request.efi_ex_size_mib
        ));
        script.push_str(&format!("format fs=FAT32 label=\"{EFI_EX_LABEL}\" quick\r\n"));
        PartitionLayout::with_extra_efi()
    } else {
        PartitionLayout::data_and_efi()
    };

    (finish(script), layout)
}

/// `diskpart` reads its script from stdin and needs the trailing `exit`.
fn finish(mut script: String) -> String {
    script.push_str("exit\r\n");
    script
}

fn diskpart_step(script: String) -> Step {
    step(
        Stage::Partition,
        "创建分区并格式化",
        CommandSpec::new(paths::diskpart_executable()).stdin(script),
    )
}

// --- BOOTICE ----------------------------------------------------------------

/// The calls that turn a partition table into something that boots.
///
/// `boot_efi` picks which volume is activated and given a partition boot
/// record: the EFI volume for the two-partition layout, the data partition for
/// the three-partition one. Every hidden FAT32 volume is hidden from Windows
/// afterwards, because a stray drive letter there invites the user to delete
/// the boot files.
fn bootice_post_process(
    disk: i32,
    tools: &ToolPaths,
    layout: PartitionLayout,
    boot_efi: bool,
) -> Vec<Step> {
    let boot_partition = if boot_efi { layout.efi } else { layout.data };
    let mut steps = vec![step(
        Stage::WriteBoot,
        "写入主引导记录",
        bootice_mbr(tools, disk),
    )];

    steps.push(step(
        Stage::WriteBoot,
        if boot_efi {
            "激活 EFI 分区"
        } else {
            "激活引导分区"
        },
        bootice_activate(tools, disk, boot_partition),
    ));

    steps.push(step(
        Stage::WriteBoot,
        if boot_efi {
            "写入 EFI 分区引导记录"
        } else {
            "写入数据区分区引导记录"
        },
        bootice_pbr(tools, disk, boot_partition),
    ));

    steps.push(step(
        Stage::WriteBoot,
        "隐藏 EFI 分区",
        bootice_hide(tools, disk, layout.efi),
    ));
    if layout.efi_ex >= 0 {
        steps.push(step(
            Stage::WriteBoot,
            "隐藏 EFI_EX 分区",
            bootice_hide(tools, disk, layout.efi_ex),
        ));
    }

    steps
}

/// BOOTICE addresses a whole disk as `<n>` and a partition as `<n>:<part>`,
/// both **zero-based**.
fn bootice_device(disk: i32, partition: i32) -> String {
    format!("{disk}:{partition}")
}

fn bootice_mbr(tools: &ToolPaths, disk: i32) -> CommandSpec {
    CommandSpec::new(&tools.bootice)
        .arg(format!("/DEVICE={disk}"))
        .args(["/mbr", "/install", "/type=nt60", "/nodriveletter", "/quiet"])
}

fn bootice_activate(tools: &ToolPaths, disk: i32, partition: i32) -> CommandSpec {
    CommandSpec::new(&tools.bootice)
        .arg(format!("/DEVICE={}", bootice_device(disk, partition)))
        .args(["/partitions", "/activate", "/quiet"])
}

fn bootice_pbr(tools: &ToolPaths, disk: i32, partition: i32) -> CommandSpec {
    CommandSpec::new(&tools.bootice)
        .arg(format!("/DEVICE={}", bootice_device(disk, partition)))
        .args(["/pbr", "/install", "/type=bootmgr", "/nodriveletter", "/quiet"])
}

fn bootice_hide(tools: &ToolPaths, disk: i32, partition: i32) -> CommandSpec {
    CommandSpec::new(&tools.bootice)
        .arg(format!("/DEVICE={}", bootice_device(disk, partition)))
        .args(["/partitions", "/hide", "/quiet"])
}

// --- helpers ----------------------------------------------------------------

/// The legacy BIOS emulation choice, expressed as `fbinst format` flags.
/// USB-HDD is fbinst's own default and therefore adds nothing.
fn boot_type_flags(boot: BootType) -> &'static [&'static str] {
    match boot {
        BootType::UsbHdd => &[],
        BootType::UsbZip => &["--zip"],
        BootType::Chs => &["--chs"],
        BootType::ZipChs => &["--zip", "--chs"],
    }
}

/// A volume label is written straight into a `diskpart` script and passed to
/// `fatio` on a command line, so a quote or a line break would change the
/// meaning of the command rather than the label.
fn validate_label(label: &str) -> Result<(), PlanProblem> {
    if label.trim().is_empty() || label.contains(['"', '\r', '\n']) {
        return Err(PlanProblem::Label(format!(
            "卷标不可用: {label:?}（不能为空，且不得包含引号或换行）"
        )));
    }
    Ok(())
}

fn step(stage: Stage, label: &'static str, command: CommandSpec) -> Step {
    Step::new(stage, label, command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn request(mode: PartitionMode, fs: FsType) -> LayoutRequest {
        LayoutRequest::new(1, mode, fs, "PanDaPE-USB")
    }

    fn tools() -> ToolPaths {
        ToolPaths::bundled()
    }

    fn args_of(spec: &CommandSpec) -> Vec<String> {
        spec.arguments
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect()
    }

    fn program_of(spec: &CommandSpec) -> String {
        spec.program
            .file_name()
            .unwrap_or_else(|| OsStr::new(""))
            .to_string_lossy()
            .into_owned()
    }

    fn labels(steps: &[Step]) -> Vec<&'static str> {
        steps.iter().map(|step| step.label).collect()
    }

    /// The diskpart script is fed through stdin, so tests read it from there.
    fn script_of(step: &Step) -> &str {
        step.command
            .stdin
            .as_deref()
            .expect("a diskpart step carries its script on stdin")
    }

    #[test]
    fn single_partition_uses_fbinst_fatio_and_three_bootice_calls() {
        // NTFS is requested on purpose: the single-partition layout must ignore
        // it, because the firmware only reads a FAT32 boot path here.
        let steps = plan(&request(PartitionMode::Single, FsType::Ntfs), &tools()).unwrap();
        assert_eq!(steps.len(), 5);
        assert_eq!(
            labels(&steps),
            vec![
                "创建分区并格式化",
                "设置卷标",
                "写入主引导记录",
                "激活引导分区",
                "写入分区引导记录",
            ]
        );

        assert_eq!(program_of(&steps[0].command), "fbinst.exe");
        let format = args_of(&steps[0].command);
        assert_eq!(format[0], "(hd1)");
        for flag in ["format", "--force", "--raw", "--fat32", "--align"] {
            assert!(format.contains(&flag.to_string()), "{format:?}");
        }
        assert!(!format.contains(&"--zip".to_string()));

        assert_eq!(program_of(&steps[1].command), "fatio.exe");
        assert_eq!(args_of(&steps[1].command), vec!["label", "1", "1", "PanDaPE-USB"]);

        assert_eq!(
            args_of(&steps[2].command),
            vec!["/DEVICE=1", "/mbr", "/install", "/type=nt60", "/nodriveletter", "/quiet"]
        );
        // BOOTICE partition indices are zero-based.
        assert_eq!(
            args_of(&steps[3].command),
            vec!["/DEVICE=1:0", "/partitions", "/activate", "/quiet"]
        );
        assert_eq!(
            args_of(&steps[4].command),
            vec!["/DEVICE=1:0", "/pbr", "/install", "/type=bootmgr", "/nodriveletter", "/quiet"]
        );
    }

    #[test]
    fn double_partition_is_written_by_diskpart_then_booted_by_bootice() {
        let steps = plan(&request(PartitionMode::Double, FsType::Ntfs), &tools()).unwrap();
        let script = script_of(&steps[0]);

        let expected = "select disk 1\r\n\
                        clean\r\n\
                        convert mbr\r\n\
                        create partition primary\r\n\
                        format fs=ntfs label=\"PanDaPE-USB\" quick\r\n\
                        assign\r\n\
                        select partition 1\r\n\
                        shrink desired=600\r\n\
                        create partition primary\r\n\
                        format fs=FAT32 label=\"EFI\" quick\r\n\
                        exit\r\n";
        assert_eq!(script, expected);

        // The EFI volume holds the boot manager, so it is the one activated.
        let activation = steps
            .iter()
            .find(|step| step.label == "激活 EFI 分区")
            .expect("the EFI volume is activated");
        assert_eq!(args_of(&activation.command)[0], "/DEVICE=1:1");

        let hidden = steps
            .iter()
            .find(|step| step.label == "隐藏 EFI 分区")
            .expect("the EFI volume is hidden");
        assert_eq!(args_of(&hidden.command)[0], "/DEVICE=1:1");
        // …and there is no second certificate volume to hide.
        assert!(!labels(&steps).contains(&"隐藏 EFI_EX 分区"));
    }

    #[test]
    fn triple_partition_reserves_the_ud_area_and_loads_the_image() {
        let steps = plan(&request(PartitionMode::Triple, FsType::ExFat), &tools()).unwrap();
        let script = script_of(&steps[0]);

        assert!(script.starts_with("select disk 1\r\nclean\r\nclean\r\n"));
        assert!(
            script.contains("create partition primary offset=10240\r\n"),
            "the UD area must be reserved ahead of the data partition: {script}"
        );
        assert!(script.contains("format fs=exfat label=\"PanDaPE-USB\" quick\r\n"));

        assert_eq!(program_of(&steps[1].command), "fbinst.exe");
        assert_eq!(args_of(&steps[1].command), vec!["(hd1)", "format", "--align"]);
        assert_eq!(program_of(&steps[2].command), "fbinst.exe");
        assert_eq!(
            args_of(&steps[2].command)[..2],
            ["(hd1)", "load"],
            "the UD image is loaded with `load`"
        );
        assert!(args_of(&steps[2].command)[2].ends_with("ud.fba"));

        // The data partition boots in this layout, not the hidden EFI volume.
        let activation = steps
            .iter()
            .find(|step| step.label == "激活引导分区")
            .expect("the data partition is activated");
        assert_eq!(args_of(&activation.command)[0], "/DEVICE=1:0");
        assert!(!labels(&steps).contains(&"激活 EFI 分区"));
    }

    #[test]
    fn dual_certificates_add_a_second_efi_partition() {
        let steps = plan(
            &request(PartitionMode::Double, FsType::Ntfs).with_dual_cert(true),
            &tools(),
        )
        .unwrap();
        let script = script_of(&steps[0]);

        // The shrink has to cover both volumes, and both need an explicit size —
        // an unsized `create partition primary` would eat the whole region.
        assert!(script.contains("shrink desired=700\r\n"), "{script}");
        assert!(script.contains("create partition primary size=600\r\n"));
        assert!(script.contains("create partition primary size=100\r\n"));
        assert!(script.contains("format fs=FAT32 label=\"EFI_EX\" quick\r\n"));

        let ex = steps
            .iter()
            .find(|step| step.label == "隐藏 EFI_EX 分区")
            .expect("the second certificate volume is hidden too");
        assert_eq!(args_of(&ex.command)[0], "/DEVICE=1:2");
    }

    #[test]
    fn the_three_partition_dual_certificate_layout_can_actually_be_created() {
        // The legacy script created EFI without a size, which left no room for
        // EFI_EX. This guards the fix.
        let steps = plan(
            &request(PartitionMode::Triple, FsType::Ntfs).with_dual_cert(true),
            &tools(),
        )
        .unwrap();
        let script = script_of(&steps[0]);
        assert!(script.contains("shrink desired=700\r\n"), "{script}");
        assert!(script.contains("create partition primary size=600\r\n"), "{script}");
        assert!(script.contains("create partition primary size=100\r\n"), "{script}");
    }

    #[test]
    fn the_boot_emulation_choice_reaches_fbinst() {
        let zip = plan(
            &request(PartitionMode::Triple, FsType::Ntfs).with_boot_type(BootType::UsbZip),
            &tools(),
        )
        .unwrap();
        assert!(args_of(&zip[1].command).contains(&"--zip".to_string()));
        assert!(!args_of(&zip[1].command).contains(&"--chs".to_string()));

        let both = plan(
            &request(PartitionMode::Triple, FsType::Ntfs).with_boot_type(BootType::ZipChs),
            &tools(),
        )
        .unwrap();
        let flags = args_of(&both[1].command);
        assert!(flags.contains(&"--zip".to_string()));
        assert!(flags.contains(&"--chs".to_string()));

        // The row is only offered for the three-partition layout, so a stale
        // value must not leak into the other layouts.
        let stale = plan(
            &request(PartitionMode::Single, FsType::Fat32).with_boot_type(BootType::ZipChs),
            &tools(),
        )
        .unwrap();
        assert!(!args_of(&stale[0].command).contains(&"--zip".to_string()));
        assert!(!args_of(&stale[0].command).contains(&"--chs".to_string()));
    }

    #[test]
    fn an_unusable_label_is_rejected_before_anything_runs() {
        for bad in ["", "   ", "bad\"label", "line\rbreak", "line\nbreak"] {
            let mut request = request(PartitionMode::Double, FsType::Ntfs);
            request.data_label = bad.to_string();
            let problem = plan(&request, &tools()).unwrap_err();
            assert!(
                matches!(problem, PlanProblem::Label(_)),
                "{bad:?} should be rejected, got {problem:?}"
            );
            assert_eq!(problem.failure().code(), "PD-1005");
        }
    }

    #[test]
    fn a_volume_without_a_physical_disk_is_refused() {
        let mut request = request(PartitionMode::Single, FsType::Fat32);
        request.disk_index = -1;
        let problem = plan(&request, &tools()).unwrap_err();
        assert_eq!(problem, PlanProblem::NoDisk);
        assert_eq!(problem.failure().code(), "PD-1001");
    }

    #[test]
    fn the_ventoy_layout_is_not_planned_here() {
        let problem = plan(&request(PartitionMode::Ventoy, FsType::ExFat), &tools()).unwrap_err();
        assert_eq!(problem, PlanProblem::ManagedElsewhere);
    }

    #[test]
    fn restore_leaves_one_ordinary_volume() {
        let steps = restore(2, "PanDaPE-USB", FsType::ExFat, &tools()).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].stage, Stage::Cleanup);
        let script = script_of(&steps[0]);
        assert_eq!(
            script,
            "select disk 2\r\n\
             clean\r\n\
             create partition primary\r\n\
             format fs=exfat label=\"PanDaPE-USB\" quick\r\n\
             assign\r\n\
             exit\r\n"
        );
    }

    #[test]
    fn the_required_tool_set_matches_the_layout() {
        let tools = tools();
        assert_eq!(tools.required_for(PartitionMode::Double).len(), 2);
        assert_eq!(tools.required_for(PartitionMode::Single).len(), 4);
        // The three-partition layout needs the UD image; the others do not.
        let triple: Vec<_> = tools
            .required_for(PartitionMode::Triple)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(triple.contains(&"ud.fba"));
        assert!(!tools
            .required_for(PartitionMode::Double)
            .iter()
            .any(|(name, _)| *name == "ud.fba"));
    }

    #[test]
    fn every_code_the_planner_can_raise_exists() {
        // `error::require` panics on a typo, and the builders above reach for
        // these two literals.
        assert_eq!(error::require("PD-1001").code, "PD-1001");
        assert_eq!(error::require("PD-1005").code, "PD-1005");
    }
}
