//! Planning the disk layout.
//!
//! Nothing here touches a device: every function returns a list of
//! [`Step`]s — a stage, a caption and a [`CommandSpec`] — which the caller runs
//! in order. That keeps the whole layout auditable in tests, and it means a
//! mistake in a label or an index is caught **before** anything is erased.
//!
//! ## Where the sequences come from
//!
//! All three engines are transcribed from the writer whose payload this
//! product ships: the same argument order, the same quoting rules, the same
//! offset arithmetic. Each one lays down the same volumes; only the programs
//! they drive differ.
//!
//! ## One EFI volume per signing chain
//!
//! The multi-certificate layout writes the PCA 2011 chain into `EFI2011` and
//! the CA 2023 chain into `EFI2023`, each in a volume of its own, so the
//! firmware picks a chain by picking a partition and nothing has to be chosen
//! from a menu at boot. That is why [`LayoutRequest`] carries a [`CertPlan`]
//! and why [`PartitionLayout`] holds a *list* of EFI volumes.
//!
//! ## Two ways to fill them
//!
//! Every volume needs a boot manager, a store and a kernel. [`BootPlan`] says
//! whether the kernel is written to each volume (independent) or only to the
//! first (shared), which is the difference between a second volume the size of
//! the first — see [`EFI_SIZE_MIB`] — and a 64 MiB one. Reading that size back
//! is how an upgrade tells the two apart later, which is also why only the
//! *first* volume follows the size chosen on the 设备 tab.
//!
//! ## Three engines
//!
//! `diskpart` is the modern one: it builds the data partition and carves the
//! EFI volumes out of its tail with `shrink`, which is why it needs Windows 10
//! 1703 or newer. `PECMD` and `Gdisk32` are the payload's own tools and place
//! every partition at an explicit offset instead, working inwards from the
//! disk's own size — which is why they need [`LayoutRequest::disk_size_mib`]
//! and `diskpart` does not.
//!
//! `Gdisk32` cannot place a partition at a given offset at all, and the
//! three-partition layout depends on ten megabytes of free space at the very
//! front of the disk for `fbinst`'s UD area. [`Engine::supports`] rules that
//! one combination out rather than shipping a sequence nobody could verify.
//!
//! ## One deviation, on purpose
//!
//! The legacy `diskpart` script shrank the data volume by the EFI size and
//! then created the EFI partition **without** a size, which consumes the whole
//! unallocated region. The size is written explicitly here instead, so the EFI
//! volume is exactly as large as the boot files need and everything else stays
//! on the data volume the user actually stores things on.
//!
//! ## Where the boot code goes
//!
//! `fbinst` writes an MBR of its own and the UD area is what a legacy BIOS
//! starts, so the three-partition layout leaves that MBR alone and only marks
//! the data volume active. The two-partition layout has no UD area, so BOOTICE
//! installs an `nt60` MBR there and the first EFI volume — the one holding the
//! 2011 chain, whose `bootmgr` a BIOS start would look for — is marked active
//! and given a partition boot record.

use crate::error::{self, Failure, Stage};
use crate::model::{BootPlan, BootType, CertPlan, Engine, FsType, PartitionMode};
use crate::paths;
use crate::process::{CommandSpec, Step};
use std::path::PathBuf;

/// The smallest first EFI partition this program will make, in MiB.
///
/// What it has to hold is the boot manager, the store, the fonts and a full
/// copy of the kernel — several hundred megabytes once `boot.wim` is in there,
/// which is what makes this so much larger than the eleven megabytes the boot
/// files alone would need. It is a *floor* rather than a default, and that is
/// the point: a partition that turns out to be too small cannot be grown later
/// without remaking the drive, so the one thing the settings page will not let
/// anybody ask for is less than this. Two gigabytes is what the largest layout —
/// two certificate chains, each with its own copy of the kernel — fits in with
/// room to spare.
pub const EFI_SIZE_MIN_MIB: u32 = 2048;

/// The largest size the settings page offers, and the step between sizes.
///
/// The step is what the slider moves in; the ceiling is not a limit of the
/// partition scheme but of the interface, which has to draw the control in a
/// row. Nothing downstream cares: a size anywhere in the range is planned the
/// same way, and a hand-edited configuration is clamped into it rather than
/// rejected.
pub const EFI_SIZE_MAX_MIB: u32 = 8192;
pub const EFI_SIZE_STEP_MIB: u32 = 256;

/// The first EFI partition's size when the user has not chosen one, in MiB.
pub const EFI_SIZE_MIB: u32 = EFI_SIZE_MIN_MIB;

/// The line under the size control on the 设备 tab.
///
/// Here rather than in the page because it quotes [`EFI_SIZE_MIN_MIB`], and a
/// hint that says 2048 beside a constant that says 2048 is two copies of one
/// number unless something ties them together — which is what
/// `the_size_hint_names_the_floor_it_enforces` is for.
pub const EFI_SIZE_HINT: &str =
    "最小 2048 MB；引导管理器、字体与内核副本都放在这个分区，做小了以后没法扩容";

/// Brings any requested size into the range the product will build.
///
/// Applied on the way in as well as on the way out of the settings file, so a
/// configuration edited by hand is not a special case: `efi_size_mib` cannot
/// hold a value outside [`EFI_SIZE_MIN_MIB`]–[`EFI_SIZE_MAX_MIB`] however it
/// arrived.
pub fn clamp_efi_size_mib(requested: u32) -> u32 {
    requested.clamp(EFI_SIZE_MIN_MIB, EFI_SIZE_MAX_MIB)
}

/// Size of a second or later EFI partition when the kernel is shared, in MiB.
///
/// It holds the store and the boot manager and nothing else — the kernel it
/// boots lives on the first volume — so it is small on purpose. Reading this
/// size back is how an upgrade tells a shared drive from an independent one.
pub const SHARED_EFI_SIZE_MIB: u32 = 64;

/// Volume label of the EFI partition carrying the PCA 2011 chain.
pub const EFI_LABEL: &str = "EFI2011";

/// Volume label of the EFI partition carrying the CA 2023 chain.
pub const EFI_2023_LABEL: &str = "EFI2023";

/// Space reserved ahead of the data partition in the three-partition layout,
/// in KiB — `diskpart` measures `offset=` in kilobytes, so this is exactly
/// 10 MiB, the room `fbinst` needs for its UD area.
const UD_OFFSET_KIB: u32 = 10_240;

/// Slop left between and after the partitions, in MiB.
///
/// One megabyte goes ahead of the data volume, one between each pair of
/// volumes and one at the very end. Nothing needs the space; it keeps the
/// arithmetic off the last sector of the disk and off the boundary a disk's
/// own size round-off lands on.
const LAYOUT_PAD_MIB: u64 = 3;

/// The smallest data partition worth making, in MiB.
///
/// A drive that has room for the EFI volumes and nothing else is not a PE
/// stick. Refusing it here gives the user a sentence about the disk instead of
/// a `diskpart`-style failure halfway through a format.
const MIN_DATA_MIB: u64 = 256;

/// The volume label each signing chain gets, in [`CertPlan::chains`] order.
///
/// The label is what a finished drive is read back by: an EFI volume is hidden
/// the moment it is written, so `EFI2011` and `EFI2023` are the only names by
/// which an upgrade — which has no layout to work from — can find them.
pub fn efi_labels(certs: CertPlan) -> Vec<&'static str> {
    certs
        .chains()
        .into_iter()
        .map(|ca_2023| if ca_2023 { EFI_2023_LABEL } else { EFI_LABEL })
        .collect()
}

/// The external programs the layout needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolPaths {
    /// System tool, resolved through `PATH`.
    pub diskpart: PathBuf,
    pub bootice: PathBuf,
    pub fbinst: PathBuf,
    pub fatio: PathBuf,
    /// The payload's own script host, for [`Engine::Pecmd`].
    pub pecmd: PathBuf,
    /// The fallback partitioner, for [`Engine::Gdisk32`].
    pub gdisk32: PathBuf,
    /// `ud.fba`, loaded into the hidden UD area of the three-partition layout.
    pub ud_image: PathBuf,
    /// System tool, resolved through `PATH` like `diskpart`.
    ///
    /// Only the shared-kernel plan uses it, to aim the second EFI volume's
    /// store at the first volume's kernel. It is **not** in
    /// [`ToolPaths::required_for`]: a machine without it can still build every
    /// layout this program offers, and the one arrangement that cannot work
    /// without it is not offered there in the first place. See
    /// [`crate::settings::Preferences::exposes_boot_plan`].
    pub bcdedit: PathBuf,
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
            pecmd: paths::pecmd_executable(),
            gdisk32: paths::gdisk32_executable(),
            ud_image: paths::ud_image(),
            bcdedit: paths::bcdedit_executable(),
        }
    }

    /// Every path that must exist before a job may start.
    ///
    /// Only the tools the chosen engine actually drives are required, so a
    /// payload missing `gdisk32.exe` still builds a drive on a modern system
    /// and only refuses on one that would have to fall back to it.
    pub fn required_for(&self, mode: PartitionMode, engine: Engine) -> Vec<(&'static str, &PathBuf)> {
        let mut required: Vec<(&'static str, &PathBuf)> = Vec::new();

        match mode {
            PartitionMode::Single => {
                // The whole stick is raw FAT32, laid down by `fbinst` and
                // labelled by `fatio`. No engine is involved.
                self.require(&mut required, "fbinst", &self.fbinst);
                self.require(&mut required, "fatio", &self.fatio);
            }
            PartitionMode::Ventoy => {}
            PartitionMode::Double | PartitionMode::Triple => {
                if mode == PartitionMode::Triple {
                    self.require(&mut required, "fbinst", &self.fbinst);
                    self.require(&mut required, "ud.fba", &self.ud_image);
                }
                match engine {
                    Engine::Diskpart => self.require(&mut required, "diskpart", &self.diskpart),
                    // The payload engines clear the disk with `fbinst` before
                    // `PART` or `Gdisk32` can say anything about it, and give
                    // each volume its file system with `fatio`.
                    Engine::Pecmd => {
                        self.require(&mut required, "fbinst", &self.fbinst);
                        self.require(&mut required, "fatio", &self.fatio);
                        self.require(&mut required, "PECMD", &self.pecmd);
                    }
                    Engine::Gdisk32 => {
                        self.require(&mut required, "fbinst", &self.fbinst);
                        self.require(&mut required, "fatio", &self.fatio);
                        self.require(&mut required, "Gdisk32", &self.gdisk32);
                    }
                }
            }
        }

        // BOOTICE installs the boot code on every layout that has a partition
        // table of its own.
        self.require(&mut required, "BOOTICE", &self.bootice);

        // `SHOW -` takes the drive letter off an EFI volume once it has been
        // hidden, and `PECMD` is the only tool here that can, so every layout
        // with an EFI volume needs it rather than only the engine that
        // partitions with it. At most one copy is added in either case.
        if matches!(mode, PartitionMode::Double | PartitionMode::Triple) {
            self.require(&mut required, "PECMD", &self.pecmd);
        }

        required
    }

    /// Adds a tool once, keeping the order the caller asked in.
    fn require<'a>(
        &'a self,
        required: &mut Vec<(&'static str, &'a PathBuf)>,
        name: &'static str,
        path: &'a PathBuf,
    ) {
        if !required.iter().any(|(existing, _)| *existing == name) {
            required.push((name, path));
        }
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
    /// Size of the EFI volumes after the first when the kernel is shared.
    pub shared_efi_size_mib: u32,
    /// Legacy BIOS emulation. Only the three-partition layout offers it.
    pub boot_type: BootType,
    /// Which program carries the layout out.
    pub engine: Engine,
    /// Whether every EFI volume carries its own copy of the kernel.
    pub boot_plan: BootPlan,
    /// Which signing chains get an EFI volume.
    pub certs: CertPlan,
    /// Capacity of the target disk in MiB.
    ///
    /// The two payload engines place partitions by explicit offset rather than
    /// by shrinking what is already there, so they have to know how much room
    /// they are dividing up. Reading it here keeps [`plan`] a pure function of
    /// its request, which is what lets a test assert the arithmetic.
    pub disk_size_mib: u64,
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
            shared_efi_size_mib: SHARED_EFI_SIZE_MIB,
            boot_type: BootType::UsbHdd,
            engine: Engine::Diskpart,
            boot_plan: BootPlan::Independent,
            certs: CertPlan::DefaultPca2011,
            disk_size_mib: 0,
        }
    }

    pub fn with_boot_type(mut self, boot_type: BootType) -> Self {
        self.boot_type = boot_type;
        self
    }

    pub fn with_engine(mut self, engine: Engine) -> Self {
        self.engine = engine;
        self
    }

    pub fn with_boot_plan(mut self, boot_plan: BootPlan) -> Self {
        self.boot_plan = boot_plan;
        self
    }

    pub fn with_certs(mut self, certs: CertPlan) -> Self {
        self.certs = certs;
        self
    }

    /// Sets the first EFI volume's size, brought into range.
    ///
    /// Clamped here rather than trusted: this is the only place a size from
    /// outside the crate enters the planner, and the arithmetic below — how much
    /// room the EFI volumes leave for the data partition — is arithmetic on it.
    pub fn with_efi_size(mut self, efi_size_mib: u32) -> Self {
        self.efi_size_mib = clamp_efi_size_mib(efi_size_mib);
        self
    }

    pub fn with_disk_size(mut self, disk_size_mib: u64) -> Self {
        self.disk_size_mib = disk_size_mib;
        self
    }

    /// How many EFI volumes the certificate choice calls for.
    pub fn efi_volume_count(&self) -> usize {
        self.certs.chains().len()
    }

    /// The size of each EFI volume, in the order [`CertPlan::chains`] gives.
    ///
    /// Only the first is ever large: a shared drive's later volumes hold the
    /// store and nothing else, and that is precisely what distinguishes them
    /// from an independent drive when an upgrade reads the layout back.
    pub fn efi_sizes(&self) -> Vec<u32> {
        let mut sizes = Vec::new();
        for index in 0..self.efi_volume_count() {
            if index == 0 || self.boot_plan.writes_kernel_to_every_volume() {
                sizes.push(self.efi_size_mib);
            } else {
                sizes.push(self.shared_efi_size_mib);
            }
        }
        sizes
    }

    /// The volume label for each EFI volume, in the same order.
    pub fn efi_labels(&self) -> Vec<&'static str> {
        efi_labels(self.certs)
    }

    /// Everything the EFI volumes need carved out of the disk, in MiB.
    pub fn efi_total_mib(&self) -> u32 {
        self.efi_sizes().iter().sum()
    }

    /// Room the UD area keeps free ahead of the data partition, in MiB.
    ///
    /// Only the three-partition layout has one: `fbinst` stores its UD area in
    /// the unallocated sectors at the front of the disk, so the first real
    /// partition must not start there.
    pub fn ud_area_mib(&self) -> u64 {
        if self.mode == PartitionMode::Triple {
            u64::from(UD_OFFSET_KIB) / 1024
        } else {
            0
        }
    }

    /// Where the data partition starts, in MiB.
    ///
    /// One megabyte in from the front is enough for the MBR and the alignment
    /// a flash translation layer wants; the three-partition layout starts on
    /// the far side of the UD area instead, because the space between belongs
    /// to `fbinst` and not to a file system.
    pub fn data_offset_mib(&self) -> u64 {
        self.ud_area_mib().max(1)
    }

    /// How much of the disk is spoken for before the data partition gets a
    /// share: the EFI volumes, the UD area and the padding between them.
    ///
    /// Subtracting this from [`LayoutRequest::disk_size_mib`] is what the two
    /// payload engines size the data partition with.
    pub fn reserved_mib(&self) -> u64 {
        u64::from(self.efi_total_mib()) + self.ud_area_mib() + LAYOUT_PAD_MIB
    }

    /// Where each volume sits, **zero-based**, the way BOOTICE counts.
    pub fn layout(&self) -> PartitionLayout {
        if self.mode == PartitionMode::Single {
            PartitionLayout::data_only()
        } else {
            PartitionLayout::data_then_efi(self.efi_volume_count())
        }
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

/// Where each volume sits, **zero-based**, the way BOOTICE counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionLayout {
    /// The volume the user stores things on, and the one they picked.
    pub data: i32,
    /// The EFI volumes, in the order their chains were written.
    pub efi: Vec<i32>,
}

impl PartitionLayout {
    /// A layout with no EFI volume of its own: the single-partition shape.
    fn data_only() -> Self {
        Self {
            data: 0,
            efi: Vec::new(),
        }
    }

    /// The shape every partitioned layout shares: data in front, then one EFI
    /// volume per chain. The two- and three-partition layouts differ in what
    /// sits *ahead* of the data volume, not behind it.
    fn data_then_efi(chain_count: usize) -> Self {
        Self {
            data: 0,
            efi: (1..=chain_count as i32).collect(),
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
    /// The chosen engine cannot produce the chosen layout at all.
    EngineCannotLayout { engine: Engine, mode: PartitionMode },
    /// The payload engines divide the disk up by its own size and were not
    /// told what that is.
    UnknownDiskSize,
    /// The disk is too small for the EFI volumes and a data partition both.
    DiskTooSmall { disk: u64, needed: u64 },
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
            PlanProblem::EngineCannotLayout { engine, mode } => {
                Failure::new(error::require("PD-1005")).with_detail(format!(
                    "{} 无法完成{}布局：它按顺序占用连续空间，而{}需要在磁盘前端预留 UD 区。请改用 PECMD 方案",
                    engine.label(),
                    mode.label(),
                    mode.label()
                ))
            }
            PlanProblem::UnknownDiskSize => Failure::new(error::require("PD-1001"))
                .with_detail("未能读取所选磁盘的容量，无法按偏移创建分区"),
            PlanProblem::DiskTooSmall { disk, needed } => Failure::new(error::require("PD-1005"))
                .with_detail(format!(
                    "磁盘容量不足：需要约 {needed} MiB，当前只有 {disk} MiB，请改用单分区制作"
                )),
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
///
/// The three engines lay out the same drive; only the programs they drive
/// differ. `diskpart` works by shrinking the data partition it has just made,
/// which is why it needs Windows 10 1703 or newer; the two payload engines
/// place their partitions at explicit offsets instead and therefore have to be
/// told how large the disk is. See [`LayoutRequest::disk_size_mib`].
pub fn plan(request: &LayoutRequest, tools: &ToolPaths) -> Result<Vec<Step>, PlanProblem> {
    if request.disk_index < 0 {
        return Err(PlanProblem::NoDisk);
    }
    validate_label(&request.data_label)?;

    if request.mode == PartitionMode::Ventoy {
        return Err(PlanProblem::ManagedElsewhere);
    }

    // The single-partition shape is `fbinst`'s whole disk whatever else was
    // chosen, so it does not go through an engine at all.
    if request.mode == PartitionMode::Single {
        return Ok(single(request, tools));
    }

    if !request.engine.supports(request.mode) {
        return Err(PlanProblem::EngineCannotLayout {
            engine: request.engine,
            mode: request.mode,
        });
    }

    // The payload engines work from the disk's own size rather than from what
    // is already on it, so a zero here would silently produce a layout of
    // negative length.
    let floor = request.reserved_mib() + MIN_DATA_MIB;
    if request.engine != Engine::Diskpart {
        if request.disk_size_mib == 0 {
            return Err(PlanProblem::UnknownDiskSize);
        }
        if request.disk_size_mib < floor {
            return Err(PlanProblem::DiskTooSmall {
                disk: request.disk_size_mib,
                needed: floor,
            });
        }
    }

    Ok(match request.engine {
        Engine::Diskpart => diskpart_plan(request, tools),
        Engine::Pecmd => pecmd_plan(request, tools),
        Engine::Gdisk32 => gdisk32_plan(request, tools),
    })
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

// --- the engines ------------------------------------------------------------
//
// Each engine lays out the same drive and leaves it holding the same volumes;
// only the programs they drive differ.
//
// `diskpart` builds the data partition first and carves the EFI volumes out of
// it with `shrink`, which is the one trick the other two do not have. They
// place every partition at an explicit offset instead, working inwards from
// the disk's own size, and hand whatever is left at the front to the data
// partition. That difference is the whole reason the interface only offers
// `diskpart` on Windows 10 1703 and later, and why the payload engines have to
// be told how large the disk is before they can plan anything.

/// `diskpart`: the data partition first, the EFI volumes carved out behind it.
fn diskpart_plan(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let (script, layout) = diskpart_script(request);
    let mut steps = vec![diskpart_step(&tools.diskpart, script)];
    steps.extend(post_process(request, tools, &layout));
    steps
}

/// `PECMD`: `fbinst` clears the disk, then `PART` places the partitions by
/// offset and `fatio` gives each one its file system and label.
///
/// `fatio` does the formatting rather than `PART -fs` because it addresses a
/// partition by disk and index — the same way the copy step does — so nothing
/// in this path needs a drive letter to exist first.
fn pecmd_plan(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let layout = request.layout();
    let mut steps = vec![initialise_step(request, tools)];
    steps.extend(pecmd_partition_steps(request, tools));
    steps.extend(post_process(request, tools, &layout));
    steps
}

/// `Gdisk32`: the oldest engine, kept for systems where neither `diskpart` nor
/// the payload's own `PECMD` can be relied on.
///
/// Its disk numbers are **one-based**, so every command built here adds one to
/// the index the rest of the program uses.
fn gdisk32_plan(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let layout = request.layout();
    let mut steps = vec![initialise_step(request, tools)];
    steps.extend(gdisk32_partition_steps(request, tools));
    steps.extend(post_process(request, tools, &layout));
    steps
}

/// Single partition: `fbinst` lays the whole stick out as raw FAT32, `fatio`
/// labels it and BOOTICE installs the boot code.
///
/// No engine is involved: the disk is one volume before the boot files go on
/// it, and there is no partition table to divide up. The boot files land in
/// the root, which is why this layout needs neither an EFI volume nor the two
/// extra bundled tools the partitioned layouts do.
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

/// The first thing both payload engines do: hand the disk to `fbinst`, which
/// writes a fresh MBR and a single FAT32 area, and then re-initialise the
/// partition table on top of it.
///
/// This is the step that makes those engines work at all on a disk Windows
/// will not let them touch directly — after it, the disk is a plain MBR disk
/// with one volume, and every later command is an ordinary partition edit.
fn initialise_step(request: &LayoutRequest, tools: &ToolPaths) -> Step {
    step(
        Stage::Partition,
        "初始化磁盘",
        CommandSpec::new(&tools.fbinst)
            .arg(format!("(hd{})", request.disk_index))
            .args(["format", "--force", "--raw", "--fat32", "--align"]),
    )
}

/// The hidden UD area the three-partition layout keeps for legacy BIOS boards.
///
/// `fbinst` finds room for it in the unallocated sectors at the front of the
/// disk and rewrites the MBR to start it, which is why nothing after this may
/// touch the MBR again.
fn ud_steps(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let disk = request.disk_index;
    let device = format!("(hd{disk})");

    let mut format = CommandSpec::new(&tools.fbinst).arg(&device).arg("format");
    for flag in boot_type_flags(request.boot_type_in_effect()) {
        format = format.arg(flag);
    }
    format = format.arg("--align");

    vec![
        step(Stage::Partition, "创建 UD 分区", format),
        step(
            Stage::CopyFiles,
            "写入 UD 启动文件",
            CommandSpec::new(&tools.fbinst)
                .arg(&device)
                .arg("load")
                .arg(&tools.ud_image),
        ),
    ]
}

// --- PECMD ------------------------------------------------------------------

/// A `PECMD` command line: the payload's script host runs one built-in command
/// with the arguments split the way the writer's own scripts pass them.
fn pecmd_command(tools: &ToolPaths, line: &str) -> CommandSpec {
    CommandSpec::new(&tools.pecmd).args(line.split(' '))
}

fn pecmd_step(stage: Stage, label: &'static str, tools: &ToolPaths, line: String) -> Step {
    step(stage, label, pecmd_command(tools, &line))
}

/// The partitions the `PECMD` engine places, and the order it places them in.
///
/// The EFI volumes go at the **end** of the disk and the data partition fills
/// what is left at the front. Working inwards from the tail is what makes this
/// engine safe on a disk of any size: each EFI volume gets exactly the room it
/// needs and nothing has to be shrunk afterwards. The data partition is made
/// last, so it is numbered last and a pair of swaps moves it to the front.
fn pecmd_partition_steps(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let disk = request.disk_index;
    let sizes = request.efi_sizes();
    let labels = request.efi_labels();
    let disk_size = request.disk_size_mib;

    let mut steps = vec![pecmd_step(
        Stage::Partition,
        "初始化分区表",
        tools,
        format!("PART -xup -super -force -fs0 -mbr init {disk}"),
    )];

    for (index, size) in sizes.iter().enumerate() {
        // One megabyte of daylight ahead of each volume, and ahead of the
        // data partition's own end: the arithmetic of a disk whose size has
        // been rounded to whole megabytes never lands on the last sector.
        let trailing: u64 = sizes[index..].iter().map(|size| u64::from(*size)).sum();
        let gaps = (sizes.len() - index) as u64;
        let start = disk_size - trailing - gaps;
        let partition = index + 1;

        steps.push(pecmd_step(
            Stage::Partition,
            "创建 EFI 分区",
            tools,
            format!("PART -super -force -mbr -xup {disk}#{partition} 0x0C {start}M {size}M"),
        ));
        steps.extend(format_volume_steps(request, tools, partition, "FAT32", labels[index]));
    }

    let data_partition = sizes.len() + 1;
    let data_size = disk_size - request.reserved_mib();
    steps.push(pecmd_step(
        Stage::Partition,
        "创建数据分区",
        tools,
        format!(
            "PART -super -force -mbr -xup {disk}#{data_partition} 0x07 {}M {data_size}M",
            request.data_offset_mib()
        ),
    ));
    steps.extend(format_volume_steps(
        request,
        tools,
        data_partition,
        request.effective_fs().label(),
        &request.data_label,
    ));

    steps.extend(swap_steps(request, tools, data_partition));
    steps
}

/// Give one freshly created partition its file system and its label.
///
/// `fatio` addresses a partition by disk and index, so this needs no drive
/// letter — which matters, because a letter for a volume that is about to be
/// hidden again would be one the user watches appear and vanish.
fn format_volume_steps(
    request: &LayoutRequest,
    tools: &ToolPaths,
    partition: usize,
    fs: &str,
    label: &str,
) -> Vec<Step> {
    let disk = request.disk_index.to_string();
    let partition = partition.to_string();
    vec![
        step(
            Stage::Format,
            "格式化分区",
            CommandSpec::new(&tools.fatio)
                .arg("mkfs")
                .arg(&disk)
                .arg(&partition)
                .arg(fs),
        ),
        step(
            Stage::Format,
            "设置卷标",
            CommandSpec::new(&tools.fatio)
                .arg("label")
                .arg(&disk)
                .arg(&partition)
                .arg(label),
        ),
    ]
}

/// Move the data partition to the front, where a removable disk's boot code
/// and the user's files are expected to be.
///
/// The payload engines create it last, so it is numbered last and every
/// earlier volume shifts one place down. Swapping the last entry forwards one
/// step at a time — rather than one swap of the two ends — is what keeps the
/// EFI volumes in the order their chains were written.
fn swap_steps(request: &LayoutRequest, tools: &ToolPaths, data_partition: usize) -> Vec<Step> {
    let disk = request.disk_index;
    (2..=data_partition)
        .map(|target| {
            pecmd_step(
                Stage::Partition,
                "调整分区顺序",
                tools,
                format!("PART -super -xup -swap:{target} {disk}#1"),
            )
        })
        .collect()
}

// --- Gdisk32 ----------------------------------------------------------------

/// The `Gdisk32` partitions, created tail-inwards like the `PECMD` engine's.
///
/// `Gdisk32` has no way to say where a partition starts, only how large it is
/// and whether it goes at the end of the free space, so an EFI volume is
/// placed with `/END` and the data partition is left to take whatever remains
/// at the front. It also formats as it creates, but only knows NTFS and FAT32,
/// so every volume is re-made with `fatio` — the same way `PECMD` does it, and
/// the only way the payload has of guaranteeing the EFI volumes end up FAT32
/// rather than whatever the size heuristic picks.
fn gdisk32_partition_steps(request: &LayoutRequest, tools: &ToolPaths) -> Vec<Step> {
    let disk = request.disk_index;
    // `Gdisk32` counts disks from one, unlike every other tool in the payload.
    let gdisk = disk + 1;
    let sizes = request.efi_sizes();
    let labels = request.efi_labels();

    let mut steps = vec![
        pecmd_step(
            Stage::Partition,
            "初始化分区表",
            tools,
            format!("PART -xup -super -force -fs0 -mbr init {disk}"),
        ),
        step(
            Stage::Partition,
            "清除原有分区",
            CommandSpec::new(&tools.gdisk32)
                .arg(gdisk.to_string())
                .args(["/del", "/all"]),
        ),
    ];

    for (index, size) in sizes.iter().enumerate() {
        steps.push(step(
            Stage::Partition,
            "创建 EFI 分区",
            CommandSpec::new(&tools.gdisk32)
                .arg(gdisk.to_string())
                .args(["/cre", "/pri", &format!("/sz:{size}"), "/END"]),
        ));
        steps.extend(format_volume_steps(
            request,
            tools,
            index + 1,
            "FAT32",
            labels[index],
        ));
    }

    let data_partition = sizes.len() + 1;
    steps.push(step(
        Stage::Partition,
        "创建数据分区",
        CommandSpec::new(&tools.gdisk32)
            .arg(gdisk.to_string())
            .args(["/cre", "/pri", "/for", "/NTFS", "/q"])
            .arg(format!("/v:{}", request.data_label))
            .arg("/y"),
    ));
    if request.effective_fs() != FsType::Ntfs {
        steps.extend(format_volume_steps(
            request,
            tools,
            data_partition,
            request.effective_fs().label(),
            &request.data_label,
        ));
    }

    steps.extend(swap_steps(request, tools, data_partition));
    steps
}

/// `diskpart` reads its script from stdin and needs the trailing `exit`.
fn finish(mut script: String) -> String {
    script.push_str("exit\r\n");
    script
}

fn diskpart_step(diskpart: &std::path::Path, script: String) -> Step {
    step(
        Stage::Partition,
        "创建分区并格式化",
        CommandSpec::new(diskpart).stdin(script),
    )
}

// --- diskpart scripts -------------------------------------------------------

/// The whole `diskpart` script, and the shape it leaves behind.
///
/// One script does everything: wipe the disk, lay down the data partition,
/// take the EFI volumes out of its tail and format each one. Splitting it up
/// would mean several `diskpart` runs, and every run re-enumerates the disk —
/// a window in which the volume being worked on can lose the letter it was
/// just given.
fn diskpart_script(request: &LayoutRequest) -> (String, PartitionLayout) {
    let disk = request.disk_index;
    let fs = request.effective_fs().diskpart_name();
    let sizes = request.efi_sizes();
    let labels = request.efi_labels();

    // `clean` runs twice on purpose: some devices leave an OEM or recovery
    // partition behind that a single pass does not always release.
    let mut script = format!("select disk {disk}\r\nclean\r\nclean\r\nconvert mbr\r\n");

    // The three-partition layout keeps ten megabytes at the very front for the
    // UD area `fbinst` writes into.
    if request.mode == PartitionMode::Triple {
        script.push_str(&format!(
            "create partition primary offset={UD_OFFSET_KIB}\r\n"
        ));
    } else {
        script.push_str("create partition primary\r\n");
    }
    script.push_str(&format!(
        "format fs={fs} label=\"{}\" quick\r\nassign\r\n",
        request.data_label
    ));

    // Everything the EFI volumes need comes off the tail of the volume just
    // made, so the data partition keeps whatever size is left over.
    script.push_str("select partition 1\r\n");
    script.push_str(&format!("shrink desired={}\r\n", request.efi_total_mib()));

    for (size, label) in sizes.iter().zip(&labels) {
        // Sized explicitly: an unsized `create partition primary` claims
        // whatever is unallocated, which happens to be the same region here
        // but stops being true the moment anything else is carved off.
        script.push_str(&format!("create partition primary size={size}\r\n"));
        script.push_str(&format!("format fs=FAT32 label=\"{label}\" quick\r\n"));
    }

    (finish(script), request.layout())
}

// --- BOOTICE ----------------------------------------------------------------

/// The steps that turn the partition table into something that boots.
///
/// The two layouts need different treatment, because their MBRs have different
/// owners. A three-partition drive boots through the UD area `fbinst` wrote,
/// and rewriting that MBR with an `nt60` one would undo it, so all this does is
/// mark the data volume active — the one a BIOS hands over to. A two-partition
/// drive has no UD area, so BOOTICE installs an MBR and the first EFI volume
/// takes both the boot flag and a partition boot record, which is what makes
/// the volume holding the 2011 chain startable in either firmware mode.
///
/// Every EFI volume is hidden last, and its drive letter taken away straight
/// after, because a stray letter on one invites the user to delete the boot
/// files that are the only reason the volume exists.
fn post_process(request: &LayoutRequest, tools: &ToolPaths, layout: &PartitionLayout) -> Vec<Step> {
    let disk = request.disk_index;
    let mut steps = Vec::new();

    if request.mode == PartitionMode::Triple {
        steps.push(step(
            Stage::WriteBoot,
            "激活引导分区",
            bootice_activate(tools, disk, layout.data),
        ));
        steps.extend(ud_steps(request, tools));
    } else {
        steps.push(step(
            Stage::WriteBoot,
            "写入主引导记录",
            bootice_mbr(tools, disk),
        ));
        if let Some(first) = layout.efi.first() {
            steps.push(step(
                Stage::WriteBoot,
                "激活 EFI 分区",
                bootice_activate(tools, disk, *first),
            ));
            steps.push(step(
                Stage::WriteBoot,
                "写入 EFI 分区引导记录",
                bootice_pbr(tools, disk, *first),
            ));
        }
    }

    for partition in &layout.efi {
        steps.push(step(
            Stage::WriteBoot,
            "隐藏 EFI 分区",
            bootice_hide(tools, disk, *partition),
        ));
        // Hiding changes the partition type; it does not unmount anything, and
        // a volume Windows has already mounted keeps its letter. So the letter
        // is taken away here, the way the batch this program replaces does it —
        // every `PART ... 0x1C` there is followed by a `SHOW -`. `PECMD` is the
        // only tool in the payload that can, which is why it is required on
        // every layout that has an EFI volume rather than only by its own
        // engine. Best effort, because a volume Windows never mounted has no
        // letter to take and that is not a reason to call a finished drive
        // broken.
        // BOOTICE counts a disk's partitions from zero and `PECMD` counts them
        // from one, and this list is in BOOTICE's numbering — the same one the
        // hide step above was just handed. `job::Volume::partition_number` does
        // the same translation for the layer above.
        let number = partition + 1;
        steps.push(
            pecmd_step(
                Stage::WriteBoot,
                "移除 EFI 分区盘符",
                tools,
                format!("SHOW - {disk}#{number}"),
            )
            .best_effort(),
        );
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

// --- drive letters, on loan -------------------------------------------------
//
// The shared-kernel plan is the one place a job needs a **drive letter**. A
// store names its kernel by volume — `ramdisk=[C:]\efi\boot\boot.wim` — and
// `bcdedit` has no way to write "partition 2 of disk 3" in its place, which is
// why the reference writer takes a spare letter, rewrites the store and gives
// the letter straight back. That is exactly what these two steps are for.
//
// `diskpart` lends the letter rather than the payload's own script host, so
// all three engines can do it — including the ones whose whole reason for
// existing is a machine where `PECMD` is the only tool that works. `diskpart`
// is present everywhere these layouts are; this is the one thing the payload
// engines borrow from the host.

/// Give one partition a letter for the length of a rewrite.
///
/// `partition` is a **one-based** partition number on the disk, the way
/// `diskpart` counts it.
pub fn lend_letter(diskpart: &std::path::Path, disk: i32, partition: i32, letter: char) -> Step {
    step(
        Stage::Partition,
        "分配临时盘符",
        CommandSpec::new(diskpart).stdin(finish(format!(
            "select disk {disk}\r\nselect partition {partition}\r\nassign letter={letter}\r\n"
        ))),
    )
}

/// Take that letter back, leaving the volume as hidden as it was.
pub fn return_letter(diskpart: &std::path::Path, disk: i32, partition: i32, letter: char) -> Step {
    step(
        Stage::Partition,
        "释放临时盘符",
        CommandSpec::new(diskpart).stdin(finish(format!(
            "select disk {disk}\r\nselect partition {partition}\r\nremove letter={letter}\r\n"
        ))),
    )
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

    /// A disk large enough for anything the tests ask of it, in MiB.
    const DISK_MIB: u64 = 16_384;

    fn request(mode: PartitionMode, fs: FsType) -> LayoutRequest {
        LayoutRequest::new(1, mode, fs, "PanDaPE-USB").with_disk_size(DISK_MIB)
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

    /// The `PART` arguments a payload engine writes for one volume.
    ///
    /// Built rather than written out at each call site because the offsets and
    /// sizes are arithmetic on [`EFI_SIZE_MIB`], which the 设备 tab can move: a
    /// literal in an expectation is a second copy of the layout, and the one
    /// thing that catches a wrong copy is this very comparison.
    fn part_args(number: &str, kind: &str, offset_mib: u64, size_mib: u64) -> Vec<String> {
        let mut args: Vec<String> = ["PART", "-super", "-force", "-mbr", "-xup", number, kind]
            .iter()
            .map(|value| (*value).to_owned())
            .collect();
        args.push(format!("{offset_mib}M"));
        args.push(format!("{size_mib}M"));
        args
    }

    /// The megabyte of slop between two volumes, out of [`LAYOUT_PAD_MIB`].
    ///
    /// The three that constant holds are one ahead of the data partition, one
    /// between the volumes and one after the last; this is the middle one.
    const LAYOUT_GAP_MIB: u64 = 1;

    /// Where the payload engines put the two EFI volumes on a [`DISK_MIB`] disk.
    ///
    /// Read off the request rather than recomputed. The volumes' size is a
    /// setting now, and what these tests are *for* is catching the arithmetic
    /// that follows it: a second copy of that arithmetic in the expectation
    /// would be a second thing to be wrong, and it would agree with itself.
    fn efi_offsets(asked: &LayoutRequest) -> (u64, u64) {
        let efi = u64::from(asked.efi_size_mib);
        // The data partition takes everything the volumes, the UD area and the
        // slop do not, so the first volume begins where it ends.
        let first = asked.data_offset_mib() + data_size(asked);
        (first, first + efi + LAYOUT_GAP_MIB)
    }

    /// How much room the payload engines leave the data partition.
    fn data_size(asked: &LayoutRequest) -> u64 {
        DISK_MIB - asked.reserved_mib()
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

    /// Every step that drives `program`, in the order they will run.
    fn calls<'a>(steps: &'a [Step], program: &str) -> Vec<&'a CommandSpec> {
        steps
            .iter()
            .map(|step| &step.command)
            .filter(|command| program_of(command) == program)
            .collect()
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
    fn the_diskpart_script_takes_the_efi_volume_out_of_the_data_tail() {
        let steps = plan(&request(PartitionMode::Double, FsType::Ntfs), &tools()).unwrap();
        let script = script_of(&steps[0]);

        let expected = format!(
            "select disk 1\r\n\
             clean\r\n\
             clean\r\n\
             convert mbr\r\n\
             create partition primary\r\n\
             format fs=ntfs label=\"PanDaPE-USB\" quick\r\n\
             assign\r\n\
             select partition 1\r\n\
             shrink desired={EFI_SIZE_MIB}\r\n\
             create partition primary size={EFI_SIZE_MIB}\r\n\
             format fs=FAT32 label=\"EFI2011\" quick\r\n\
             exit\r\n"
        );
        assert_eq!(script, expected);

        // The EFI volume holds the boot manager, so it is the one activated
        // and the one carrying a partition boot record.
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
    }

    #[test]
    fn a_second_chain_gets_an_efi_volume_of_its_own() {
        let steps = plan(
            &request(PartitionMode::Double, FsType::Ntfs).with_certs(CertPlan::MultiCert),
            &tools(),
        )
        .unwrap();
        let script = script_of(&steps[0]);

        // The shrink is what both volumes need together, and each is made at the
        // size the settings page chose.
        let each = EFI_SIZE_MIB;
        assert!(
            script.contains(&format!("shrink desired={}\r\n", 2 * each)),
            "{script}"
        );
        assert!(
            script.contains(&format!(
                "create partition primary size={each}\r\n\
                 format fs=FAT32 label=\"EFI2011\" quick\r\n\
                 create partition primary size={each}\r\n\
                 format fs=FAT32 label=\"EFI2023\" quick\r\n"
            )),
            "{script}"
        );

        // Each chain's volume is hidden, and the 2011 one also carries the
        // boot flag and the boot record the firmware reads first.
        let hidden: Vec<_> = steps
            .iter()
            .filter(|step| step.label == "隐藏 EFI 分区")
            .map(|step| args_of(&step.command)[0].clone())
            .collect();
        assert_eq!(hidden, vec!["/DEVICE=1:1", "/DEVICE=1:2"]);
        let activation = steps
            .iter()
            .find(|step| step.label == "激活 EFI 分区")
            .expect("a volume is activated");
        assert_eq!(args_of(&activation.command)[0], "/DEVICE=1:1");
    }

    #[test]
    fn every_hidden_efi_volume_has_its_drive_letter_taken_away() {
        // Hiding a partition changes its type; it does not unmount anything, so
        // the letter Windows handed out when the volume was formatted survives.
        // An `EFI2011` drive sitting in the user's Explorer window is an
        // invitation to delete the boot files that are the only reason the
        // volume exists, so the letter goes too — the same pairing the batch
        // this program replaces writes, where every `PART ... 0x1C` is followed
        // by a `SHOW -`.
        for engine in [Engine::Diskpart, Engine::Pecmd, Engine::Gdisk32] {
            let steps = plan(
                &request(PartitionMode::Double, FsType::Ntfs)
                    .with_certs(CertPlan::MultiCert)
                    .with_engine(engine),
                &tools(),
            )
            .unwrap();

            let cleaning: Vec<&str> = labels(&steps)
                .into_iter()
                .filter(|label| label.starts_with("隐藏") || label.starts_with("移除"))
                .collect();
            assert_eq!(
                cleaning,
                vec![
                    "隐藏 EFI 分区",
                    "移除 EFI 分区盘符",
                    "隐藏 EFI 分区",
                    "移除 EFI 分区盘符",
                ],
                "{engine:?}"
            );

            let unmounting: Vec<&Step> = steps
                .iter()
                .filter(|step| step.label == "移除 EFI 分区盘符")
                .collect();
            // Named the way `PECMD` names a partition — `disk#partition`, both
            // counted from one — and run through the payload's own script host,
            // which is the only tool in it that can do this.
            let named: Vec<Vec<String>> = unmounting
                .iter()
                .map(|step| args_of(&step.command))
                .collect();
            assert_eq!(
                named,
                vec![vec!["SHOW", "-", "1#2"], vec!["SHOW", "-", "1#3"]],
                "{engine:?}"
            );

            // A volume Windows never mounted has no letter to take, and that is
            // not a reason to call a drive that is otherwise finished broken —
            // so these steps, and only these, may fail without failing the job.
            for step in &steps {
                let unmounts = step.label == "移除 EFI 分区盘符";
                assert_eq!(step.best_effort, unmounts, "{engine:?}: {}", step.label);
            }
        }
    }

    #[test]
    fn a_shared_kernel_leaves_the_second_volume_without_one() {
        let steps = plan(
            &request(PartitionMode::Double, FsType::Ntfs)
                .with_certs(CertPlan::MultiCert)
                .with_boot_plan(BootPlan::Shared),
            &tools(),
        )
        .unwrap();
        let script = script_of(&steps[0]);

        // The kernel is the bulk of a volume, so sharing it is what makes the
        // second one this small — and that size is what an upgrade reads back.
        // It does *not* follow the 设备 tab's EFI size: the first volume does,
        // and the difference between the two is how a shared drive is told from
        // an independent one.
        let needed = EFI_SIZE_MIB + SHARED_EFI_SIZE_MIB;
        assert!(
            script.contains(&format!("shrink desired={needed}\r\n")),
            "{script}"
        );
        assert!(
            script.contains(&format!(
                "create partition primary size={SHARED_EFI_SIZE_MIB}\r\n\
                 format fs=FAT32 label=\"EFI2023\" quick\r\n"
            )),
            "{script}"
        );
    }

    #[test]
    fn a_single_certificate_layout_makes_exactly_one_efi_volume() {
        for (certs, label) in [
            (CertPlan::DefaultPca2011, EFI_LABEL),
            (CertPlan::NewCa2023, EFI_2023_LABEL),
        ] {
            for mode in [PartitionMode::Double, PartitionMode::Triple] {
                let steps = plan(&request(mode, FsType::Ntfs).with_certs(certs), &tools()).unwrap();
                let script = script_of(&steps[0]);

                assert_eq!(
                    script
                        .matches(&format!(
                            "create partition primary size={EFI_SIZE_MIB}"
                        ))
                        .count(),
                    1,
                    "{certs:?} / {mode:?}: {script}"
                );
                assert!(
                    script.contains(&format!("format fs=FAT32 label=\"{label}\" quick\r\n")),
                    "{certs:?} / {mode:?}: {script}"
                );
            }
        }
    }

    #[test]
    fn the_three_partition_layout_keeps_the_front_of_the_disk_free() {
        let steps = plan(&request(PartitionMode::Triple, FsType::ExFat), &tools()).unwrap();
        let script = script_of(&steps[0]);

        assert!(script.starts_with("select disk 1\r\nclean\r\nclean\r\n"));
        assert!(
            script.contains("create partition primary offset=10240\r\n"),
            "the UD area must be reserved ahead of the data partition: {script}"
        );
        assert!(script.contains("format fs=exfat label=\"PanDaPE-USB\" quick\r\n"));

        // `fbinst` stores the UD area in the front and rewrites the MBR to
        // start it, so nothing here may install an MBR afterwards.
        let ud_format = steps
            .iter()
            .find(|step| step.label == "创建 UD 分区")
            .expect("the UD area is created");
        assert_eq!(program_of(&ud_format.command), "fbinst.exe");
        assert_eq!(args_of(&ud_format.command), vec!["(hd1)", "format", "--align"]);
        assert!(calls(&steps, "BOOTICE.exe")
            .iter()
            .all(|command| !args_of(command).contains(&"/mbr".to_string())));

        // The data volume is what a BIOS hand-over reaches, so it is active.
        let activation = steps
            .iter()
            .find(|step| step.label == "激活引导分区")
            .expect("the data partition is activated");
        assert_eq!(args_of(&activation.command)[0], "/DEVICE=1:0");

        // …and the UD image is loaded with `load`, after the volume is marked.
        let load = steps
            .iter()
            .find(|step| step.label == "写入 UD 启动文件")
            .expect("the UD image is loaded");
        assert_eq!(args_of(&load.command)[..2], ["(hd1)", "load"]);
        assert!(args_of(&load.command)[2].ends_with("ud.fba"));
    }

    #[test]
    fn the_payload_engine_places_its_partitions_from_the_disk_size() {
        // Bound rather than inlined so the expectations below can read the same
        // request the planner was given.
        let asked = request(PartitionMode::Double, FsType::Ntfs)
            .with_engine(Engine::Pecmd)
            .with_certs(CertPlan::MultiCert);
        let steps = plan(&asked, &tools()).unwrap();

        assert_eq!(
            labels(&steps)[..13],
            [
                "初始化磁盘",
                "初始化分区表",
                "创建 EFI 分区",
                "格式化分区",
                "设置卷标",
                "创建 EFI 分区",
                "格式化分区",
                "设置卷标",
                "创建数据分区",
                "格式化分区",
                "设置卷标",
                "调整分区顺序",
                "调整分区顺序",
            ]
        );

        assert_eq!(
            args_of(&steps[0].command),
            vec!["(hd1)", "format", "--force", "--raw", "--fat32", "--align"]
        );
        assert_eq!(
            args_of(&steps[1].command),
            vec!["PART", "-xup", "-super", "-force", "-fs0", "-mbr", "init", "1"]
        );

        // Two EFI volumes off the tail, three megabytes of slop, and the data
        // partition taking everything in front of them.
        let efi = u64::from(asked.efi_size_mib);
        let (first, second) = efi_offsets(&asked);
        assert_eq!(
            args_of(&steps[2].command),
            part_args("1#1", "0x0C", first, efi)
        );
        assert_eq!(
            args_of(&steps[5].command),
            part_args("1#2", "0x0C", second, efi)
        );
        assert_eq!(
            args_of(&steps[8].command),
            part_args("1#3", "0x07", asked.data_offset_mib(), data_size(&asked))
        );

        // The data partition was made last, so two swaps walk it to the front
        // and leave the chains in the order they were written.
        assert_eq!(
            args_of(&steps[11].command),
            vec!["PART", "-super", "-xup", "-swap:2", "1#1"]
        );
        assert_eq!(
            args_of(&steps[12].command),
            vec!["PART", "-super", "-xup", "-swap:3", "1#1"]
        );

        // Every volume is formatted by `fatio`, so no step ever needs a drive
        // letter to exist first.
        assert!(
            calls(&steps, "fatio.exe")
                .iter()
                .all(|command| args_of(command)[0] == "mkfs" || args_of(command)[0] == "label"),
            "{:?}",
            calls(&steps, "fatio.exe")
        );
    }

    #[test]
    fn the_payload_engine_pushes_the_data_partition_past_the_ud_area() {
        let asked = request(PartitionMode::Triple, FsType::Ntfs)
            .with_engine(Engine::Pecmd)
            .with_certs(CertPlan::MultiCert);
        let steps = plan(&asked, &tools()).unwrap();

        // Start past the ten megabytes `fbinst` needs, and take the UD area's
        // megabytes off the size rather than out of the volumes' room: the data
        // partition is what is left after the volumes, the UD area and the slop.
        assert_eq!(
            args_of(&steps[8].command),
            part_args("1#3", "0x07", asked.data_offset_mib(), data_size(&asked))
        );
    }

    #[test]
    fn gdisk32_counts_disks_from_one_and_fills_from_the_front() {
        let steps = plan(
            &request(PartitionMode::Double, FsType::Fat32)
                .with_engine(Engine::Gdisk32)
                .with_certs(CertPlan::MultiCert),
            &tools(),
        )
        .unwrap();

        assert_eq!(labels(&steps)[..7], [
            "初始化磁盘",
            "初始化分区表",
            "清除原有分区",
            "创建 EFI 分区",
            "格式化分区",
            "设置卷标",
            "创建 EFI 分区",
        ]);

        // The program's own disk numbering is one higher than everyone else's.
        assert_eq!(args_of(&steps[2].command), vec!["2", "/del", "/all"]);
        assert_eq!(args_of(&steps[3].command)[..3], ["2", "/cre", "/pri"]);
        // Its size is the one the 设备 tab chose — and the same number the two
        // `diskpart` scripts above use, which is the point of asking for it
        // rather than writing it down twice.
        assert_eq!(
            args_of(&steps[3].command)[3..],
            [format!("/sz:{EFI_SIZE_MIB}"), "/END".to_owned()]
        );
        // Every EFI volume is re-made with `fatio`: Gdisk32's own format only
        // knows NTFS and FAT32 and picks by size.
        assert_eq!(args_of(&steps[4].command), vec!["mkfs", "1", "1", "FAT32"]);
        assert_eq!(args_of(&steps[5].command), vec!["label", "1", "1", "EFI2011"]);

        let data = steps
            .iter()
            .find(|step| step.label == "创建数据分区")
            .expect("the data partition is created");
        assert_eq!(
            args_of(&data.command),
            vec!["2", "/cre", "/pri", "/for", "/NTFS", "/q", "/v:PanDaPE-USB", "/y"]
        );
    }

    #[test]
    fn the_oldest_engine_cannot_build_the_three_partition_layout() {
        // It places partitions by successive free space and has no way to
        // reserve the front of the disk for the UD area, so it declines rather
        // than producing a drive with nowhere for `fbinst` to put one.
        let problem = plan(
            &request(PartitionMode::Triple, FsType::Ntfs).with_engine(Engine::Gdisk32),
            &tools(),
        )
        .unwrap_err();
        assert!(
            matches!(problem, PlanProblem::EngineCannotLayout { .. }),
            "{problem:?}"
        );
        assert_eq!(problem.failure().code(), "PD-1005");
        assert!(problem
            .failure()
            .context
            .detail
            .unwrap()
            .contains("Gdisk32"));
    }

    #[test]
    fn the_payload_engines_need_to_know_how_big_the_disk_is() {
        let two_chains = |engine| {
            request(PartitionMode::Double, FsType::Ntfs)
                .with_engine(engine)
                .with_certs(CertPlan::MultiCert)
        };

        let mut unknown = two_chains(Engine::Pecmd);
        unknown.disk_size_mib = 0;
        assert_eq!(plan(&unknown, &tools()).unwrap_err(), PlanProblem::UnknownDiskSize);

        // Two EFI volumes, three megabytes of padding and a data partition
        // with something to put on it. Arithmetic rather than a number, because
        // the volumes' size is a setting now and a literal here would be a
        // second copy of a constant that has already moved once.
        let needed = 2 * u64::from(EFI_SIZE_MIB) + LAYOUT_PAD_MIB + MIN_DATA_MIB;
        let mut cramped = two_chains(Engine::Pecmd);
        cramped.disk_size_mib = needed - 159;
        assert_eq!(
            plan(&cramped, &tools()).unwrap_err(),
            PlanProblem::DiskTooSmall {
                disk: needed - 159,
                needed,
            }
        );
        assert!(plan(&cramped.clone().with_disk_size(needed), &tools()).is_ok());

        // `diskpart` shrinks instead, so it never has to be told.
        let mut shrinking = request(PartitionMode::Double, FsType::Ntfs);
        shrinking.disk_size_mib = 0;
        assert!(plan(&shrinking, &tools()).is_ok());
    }

    #[test]
    fn the_efi_partition_size_is_the_users_to_choose_within_a_floor() {
        // The floor is the point. A boot volume that turns out to be too small
        // cannot be grown later without remaking the drive, so the one size the
        // product must never build is one below it — and every door into the
        // plan goes through the same clamp rather than trusting its caller.
        assert_eq!(EFI_SIZE_MIB, EFI_SIZE_MIN_MIB);
        assert_eq!(clamp_efi_size_mib(0), EFI_SIZE_MIN_MIB);
        assert_eq!(clamp_efi_size_mib(1_024), EFI_SIZE_MIN_MIB);
        assert_eq!(clamp_efi_size_mib(4_096), 4_096);
        assert_eq!(clamp_efi_size_mib(u32::MAX), EFI_SIZE_MAX_MIB);

        // Both ends of the range have to be reachable by the slider's step, or
        // the control would stop short of the range it claims to offer.
        assert_eq!(EFI_SIZE_MIN_MIB % EFI_SIZE_STEP_MIB, 0);
        assert_eq!(EFI_SIZE_MAX_MIB % EFI_SIZE_STEP_MIB, 0);

        // And the hint names the floor rather than carrying a number of its own.
        assert!(
            EFI_SIZE_HINT.contains(&EFI_SIZE_MIN_MIB.to_string()),
            "the hint does not mention the floor it enforces: {EFI_SIZE_HINT}"
        );
    }

    #[test]
    fn the_chosen_efi_size_reaches_the_plan() {
        // Both volumes take the chosen size, and the total that decides how much
        // room the data partition has follows it. This is what makes the setting
        // more than a decoration: the number the user moves is the number the
        // offsets are computed from.
        let request = LayoutRequest::new(3, PartitionMode::Double, FsType::Fat32, "PanDaPE-USB")
            .with_certs(CertPlan::MultiCert)
            .with_efi_size(EFI_SIZE_MAX_MIB);
        assert_eq!(request.efi_sizes(), vec![EFI_SIZE_MAX_MIB, EFI_SIZE_MAX_MIB]);
        assert_eq!(request.efi_total_mib(), 2 * EFI_SIZE_MAX_MIB);

        // A shared-kernel drive keeps its small later volume: the difference
        // between 64 MiB and the first volume's size is how an upgrade tells that
        // layout from an independent one, so it must not follow the setting.
        let shared = LayoutRequest::new(3, PartitionMode::Double, FsType::Fat32, "PanDaPE-USB")
            .with_certs(CertPlan::MultiCert)
            .with_boot_plan(BootPlan::Shared)
            .with_efi_size(EFI_SIZE_MAX_MIB);
        assert_eq!(
            shared.efi_sizes(),
            vec![EFI_SIZE_MAX_MIB, SHARED_EFI_SIZE_MIB]
        );
    }

    #[test]
    fn the_boot_emulation_choice_reaches_fbinst() {
        let ud_flags = |steps: &[Step]| -> Vec<String> {
            let step = steps
                .iter()
                .find(|step| step.label == "创建 UD 分区")
                .expect("the UD area is created");
            args_of(&step.command)
        };

        let zip = plan(
            &request(PartitionMode::Triple, FsType::Ntfs).with_boot_type(BootType::UsbZip),
            &tools(),
        )
        .unwrap();
        assert!(ud_flags(&zip).contains(&"--zip".to_string()));
        assert!(!ud_flags(&zip).contains(&"--chs".to_string()));

        let both = plan(
            &request(PartitionMode::Triple, FsType::Ntfs).with_boot_type(BootType::ZipChs),
            &tools(),
        )
        .unwrap();
        let flags = ud_flags(&both);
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
    fn the_required_tool_set_matches_the_layout_and_the_engine() {
        fn names(mode: PartitionMode, engine: Engine) -> Vec<&'static str> {
            tools()
                .required_for(mode, engine)
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        }

        // The single-partition shape never runs an engine, so requiring one
        // would refuse a drive the layout can build perfectly well. It has no
        // EFI volume of its own either, so it needs nothing to unmount one.
        let single = names(PartitionMode::Single, Engine::Diskpart);
        assert!(!single.contains(&"diskpart"), "{single:?}");
        assert!(!single.contains(&"PECMD"), "{single:?}");
        assert_eq!(single, vec!["fbinst", "fatio", "BOOTICE"]);

        // Each engine brings its own partitioner, and `PECMD` is on every
        // layout with an EFI volume besides — it is the only tool here that can
        // take the drive letter off one after it has been hidden. See
        // `post_process`.
        for (engine, tool) in [
            (Engine::Diskpart, "diskpart"),
            (Engine::Pecmd, "PECMD"),
            (Engine::Gdisk32, "Gdisk32"),
        ] {
            let double = names(PartitionMode::Double, engine);
            assert!(double.contains(&tool), "{engine:?}: {double:?}");
            assert!(double.contains(&"PECMD"), "{engine:?}: {double:?}");
            for other in ["diskpart", "PECMD", "Gdisk32"] {
                if other != tool && other != "PECMD" {
                    assert!(!double.contains(&other), "{engine:?}: {double:?}");
                }
            }
        }

        // The three-partition layout needs the UD image and the tool that
        // writes it; the others do not.
        for engine in [Engine::Diskpart, Engine::Pecmd] {
            let triple = names(PartitionMode::Triple, engine);
            assert!(triple.contains(&"ud.fba"), "{engine:?}: {triple:?}");
            assert!(triple.contains(&"fbinst"), "{engine:?}: {triple:?}");
            assert!(
                !names(PartitionMode::Double, engine).contains(&"ud.fba"),
                "{engine:?}"
            );
        }

        // A tool is never asked for twice, however many reasons there are to
        // want it.
        let triple = names(PartitionMode::Triple, Engine::Pecmd);
        let mut sorted = triple.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), triple.len(), "{triple:?}");
    }

    #[test]
    fn every_code_the_planner_can_raise_exists() {
        // `error::require` panics on a typo, and the builders above reach for
        // these two literals.
        assert_eq!(error::require("PD-1001").code, "PD-1001");
        assert_eq!(error::require("PD-1005").code, "PD-1005");
    }
}
