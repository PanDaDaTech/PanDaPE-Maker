//! Executing a job.
//!
//! The other modules answer "what would we run?"; this one answers "do it, in
//! order, and tell the user how far along we are". It exists as a separate
//! layer for two reasons:
//!
//! * **The planner stays pure.** [`partition::plan`], [`iso::build`] and friends
//!   return command specifications without touching a disk, so they can be
//!   tested on any machine. Turning them into an executed sequence is this
//!   module's job, and it is the only place that calls [`process::run`].
//! * **The front end stays dumb.** A job is described by a [`Request`], which
//!   the interface builds once from the form, and executed by [`execute`] with a
//!   callback for progress. Nothing about ordering, retries or clean-up leaks
//!   into the UI.
//!
//! ## Two phases on purpose
//!
//! [`plan`] turns a request into a flat list of [`Action`]s *without running
//! anything*, which is what the tests assert on; [`execute`] then walks that
//! list. Because the list is complete before the first command starts, the
//! progress percentage is honest rather than a guess, and a request that cannot
//! succeed is rejected before the drive is touched.
//!
//! ## Where the files land
//!
//! The data volume is the one the user picked, so it already has a letter and
//! is named by it. The EFI volumes do not: a finished drive has them hidden,
//! and a letter for one is exactly what hiding is meant to prevent. They are
//! therefore named by their place on the disk — `\\.\HarddiskNPartitionM\` —
//! with the volume label as the fallback for a drive whose disk number is not
//! known. See [`Volume`].

use crate::device::{self, DriveInfo};
use crate::error::{self, Failure, Stage};
use crate::icon::{self, IconTint};
use crate::iso::{self, IsoRequest};
use crate::local::{self, BootIdentifiers, LocalModeRequest};
use crate::model::{BootPlan, CertPlan, FsType, JobKind, PartitionMode};
use crate::partition::{self, LayoutRequest, ToolPaths};
use crate::paths;
use crate::payload::{self, Entry};
use crate::process::{self, CommandSpec, Step};
use crate::settings::{AppState, Preferences};
use crate::ventoy::{self, Target, VentoyRequest};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The line the interface shows while a job runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// What is happening right now.
    pub caption: String,
    /// How far along, `0.0` – `1.0`.
    pub percent: f32,
}

impl Progress {
    pub fn new(caption: impl Into<String>, percent: f32) -> Self {
        Self {
            caption: caption.into(),
            percent: percent.clamp(0.0, 1.0),
        }
    }
}

/// Where a job reports to. A plain closure, so a test can collect the lines.
pub type Reporter<'a> = &'a mut dyn FnMut(Progress);

/// How long a Ventoy component update may take before it is called stuck.
///
/// Copying the boot files onto a slow stick takes minutes; anything beyond this
/// means the tool has stopped making progress rather than that the drive is
/// slow.
const VENTOY_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// How often the Ventoy status files are re-read.
const VENTOY_POLL: Duration = Duration::from_millis(400);

// --- destinations -----------------------------------------------------------

/// A volume a job writes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Volume {
    /// A volume that is already mounted, e.g. `E:\`.
    Root(PathBuf),
    /// A volume named only by its label, for the case where nothing else can
    /// identify it — a letter is not guaranteed on a machine that has not
    /// mounted it, and a partition path needs the disk and index to be known.
    Label(&'static str),
    /// One partition of a disk, addressed by where it sits rather than by a
    /// drive letter.
    ///
    /// This is the only way to reach a volume that has none: EFI volumes are
    /// hidden from Windows once the drive is finished, and are never assigned
    /// a letter while it is being made. [`Volume::resolve`] tries the raw
    /// partition path first and falls back to the label, so a volume Windows
    /// happens to have mounted is reached either way.
    Partition {
        /// Zero-based physical disk number.
        disk: i32,
        /// Zero-based partition index on that disk, the way a layout counts.
        index: i32,
        /// The label to fall back on, which is what identifies the chain the
        /// volume is supposed to be carrying.
        label: &'static str,
    },
}

/// `\\?\HarddiskNPartitionM\` — the kernel's own name for one partition.
///
/// Unlike `\\.\E:`, it exists whether or not Windows mounted the volume, which
/// is what lets a job write to an EFI partition it has just hidden. The
/// trailing separator is part of the name: it is what makes it a directory.
fn partition_path(disk: i32, index: i32) -> String {
    format!(r"\\?\Harddisk{disk}Partition{}\", index + 1)
}

impl Volume {
    /// The mount point, looked up on demand for a volume that has none.
    pub fn resolve(&self) -> Result<PathBuf, Failure> {
        match self {
            Volume::Root(root) => Ok(root.clone()),
            Volume::Partition { disk, index, label } => {
                let raw = PathBuf::from(partition_path(*disk, *index));
                if raw.is_dir() {
                    return Ok(raw);
                }
                Volume::Label(label).resolve()
            }
            Volume::Label(label) => device::enumerate()
                .into_iter()
                .find(|drive| drive.label.eq_ignore_ascii_case(label))
                .map(|drive| PathBuf::from(drive.root))
                .ok_or_else(|| {
                    failure(
                        "PD-1005",
                        format!(
                            "找不到卷标为 {label} 的分区，分区可能没有成功创建或已被隐藏"
                        ),
                    )
                }),
        }
    }

    /// The disk and the **one-based** partition number, for a volume named by
    /// its place on a disk.
    ///
    /// `diskpart` and `bcdedit` both count a disk's partitions from one, while
    /// the rest of the program counts from zero because that is how BOOTICE
    /// addresses them. The translation lives here so no caller has to remember
    /// which of the two it is holding.
    pub fn partition_number(&self) -> Option<(i32, i32)> {
        match self {
            Volume::Partition { disk, index, .. } => Some((*disk, index + 1)),
            Volume::Root(_) | Volume::Label(_) => None,
        }
    }
}

// --- requests ---------------------------------------------------------------

/// A fresh layout plus the payload that goes on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Create {
    /// Everything about the drive: how many volumes, which engine makes them,
    /// which chains go on them and whether the kernel is shared. The chain
    /// choice lives here — [`LayoutRequest::certs`] — rather than beside it,
    /// so the partitions and the files written into them cannot disagree.
    pub layout: LayoutRequest,
    /// Mount point of the data volume, e.g. `E:\`.
    pub data_root: PathBuf,
    pub tools: ToolPaths,
    /// The colours the `Autorun.ico` at the root of the data volume is painted
    /// with. See [`IsoRequest::icon`] for why this rides in the request.
    pub icon: IconTint,
}

/// An in-place kernel refresh that keeps the data volume intact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    /// The layout already on the drive, which decides where the kernel lives.
    pub layout: PartitionMode,
    /// Physical disk the prepared drive is on, when the picker has it.
    ///
    /// The recorded drive letter is enough to find the data volume but not the
    /// EFI ones: a finished drive has them hidden and letter-less, so they are
    /// reached by their position on the disk. When the device is not in the
    /// list only the label is left to go on, which still works for any drive
    /// Windows has mounted.
    pub disk_index: Option<i32>,
    /// Which chains the drive was built with. An upgrade refreshes the volumes
    /// that exist; it does not add one the drive was never made with.
    pub certs: CertPlan,
    /// Whether the drive shares one kernel between its EFI volumes.
    ///
    /// A shared drive needs refreshing the same way it was built: the second
    /// volume's store is rewritten from the template, which points at a kernel
    /// beside itself, so it has to be aimed at the first volume again.
    pub boot_plan: BootPlan,
    pub data_root: PathBuf,
    /// Also drop a fresh `PanDaPE` external bundle on the data volume.
    pub refresh_external_config: bool,
    /// The tools an upgrade needs. Only the shared plan uses them, for the
    /// store rewrite above.
    pub tools: ToolPaths,
}

/// Rewriting the boot files without touching the partitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repair {
    pub data_root: PathBuf,
}

/// Leaving one ordinary volume behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restore {
    pub disk_index: i32,
    pub label: String,
    pub fs: FsType,
    pub tools: ToolPaths,
}

/// Everything that can be asked of the engine.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Create(Box<Create>),
    Upgrade(Box<Upgrade>),
    Repair(Box<Repair>),
    Restore(Box<Restore>),
    Ventoy(Box<VentoyRequest>),
    BuildIso(Box<IsoRequest>),
    LocalInstall(Box<LocalModeRequest>),
    LocalUninstall(Box<LocalModeRequest>),
    LocalUpgrade(Box<LocalModeRequest>),
    LocalReboot(Box<LocalModeRequest>),
}

impl Request {
    /// The job this request carries out.
    pub fn job(&self) -> JobKind {
        match self {
            Request::Create(_) => JobKind::Create,
            Request::Upgrade(_) => JobKind::Upgrade,
            Request::Repair(_) => JobKind::Repair,
            Request::Restore(_) => JobKind::Restore,
            Request::Ventoy(_) => JobKind::VentoyUpdate,
            Request::BuildIso(_) => JobKind::BuildIso,
            Request::LocalInstall(_) => JobKind::LocalInstall,
            Request::LocalUninstall(_) => JobKind::LocalUninstall,
            Request::LocalUpgrade(_) => JobKind::LocalUpgrade,
            Request::LocalReboot(_) => JobKind::LocalReboot,
        }
    }
}

// --- actions ----------------------------------------------------------------

/// One EFI volume's store aimed at the kernel another volume holds.
///
/// The payload of [`Action::RetargetStore`], which documents why the aiming is
/// needed at all.
#[derive(Debug, Clone)]
pub struct Retarget {
    /// What the interface says while it runs.
    pub caption: &'static str,
    /// The volume whose kernel is being reused, and where that kernel sits
    /// inside it, spelled the way a store spells it.
    pub kernel: Volume,
    pub kernel_image: PathBuf,
    /// The volume whose store is rewritten, and where that store sits inside
    /// it.
    pub store: Volume,
    pub store_path: PathBuf,
    /// `diskpart` lends the letters; `bcdedit` rewrites the store and is a
    /// system tool rather than one of ours.
    pub tools: ToolPaths,
}

/// One step of an executed job.
#[derive(Debug, Clone)]
pub enum Action {
    /// Run an external command; a non-zero exit fails the job.
    Run(Step),
    /// Copy a payload entry list onto a volume, reporting every file.
    Copy {
        caption: &'static str,
        entries: Vec<Entry>,
        volume: Volume,
    },
    /// Replace a single file, creating the directories above it.
    Replace {
        caption: &'static str,
        source: PathBuf,
        volume: Volume,
        relative: PathBuf,
        /// A source that may legitimately be absent, so a build without it
        /// still upgrades cleanly.
        optional: bool,
    },
    /// Build the image, and optionally digest it into a side-car file.
    Image {
        caption: &'static str,
        command: CommandSpec,
        /// Present when a checksum was asked for.
        digest: Option<Box<IsoRequest>>,
    },
    /// Ventoy reports progress through three files rather than its exit code.
    Ventoy(Box<VentoyRequest>),
    LocalInstall(Box<LocalModeRequest>),
    LocalUninstall(Box<LocalModeRequest>),
    LocalUpgrade(Box<LocalModeRequest>),
    LocalReboot(Box<LocalModeRequest>),
    /// Delete files, ignoring the ones that are not there.
    Remove {
        caption: &'static str,
        files: Vec<PathBuf>,
    },
    /// Paint the `Autorun.ico` at the root of a volume.
    ///
    /// It is written rather than copied because there is no source file to copy:
    /// the icon is the brand mark in the accent the user picked, so it only
    /// exists once the job knows which accent that is.
    Autorun {
        caption: &'static str,
        volume: Volume,
        tint: IconTint,
    },
    /// Write a small text file, creating its directory.
    WriteFile {
        caption: &'static str,
        path: PathBuf,
        contents: String,
    },
    /// Aim one EFI volume's store at the kernel another volume holds.
    ///
    /// A store names its kernel by volume — `ramdisk=[C:]\efi\boot\boot.wim` —
    /// so a volume that is handed a signing chain without a kernel beside it is
    /// handed a store that points at itself and finds nothing there. This is
    /// what the shared plan does about that. See [`BootPlan::Shared`].
    ///
    /// It is an action rather than a [`Step`] because the two things it needs
    /// only exist once the drive does: the drive letters that let `bcdedit`
    /// name a volume at all, taken on loan for the length of the rewrite, and
    /// the identifier of the store's own boot entry, read out of the store
    /// rather than assumed.
    ///
    /// Boxed like the other payloads that grew past a caption and a volume: it
    /// carries four paths where most actions carry none, and one wide variant
    /// would make every action in a plan as wide as this one.
    RetargetStore(Box<Retarget>),
}

impl Action {
    /// What the interface says while this runs.
    pub fn caption(&self) -> String {
        match self {
            Action::Run(step) => step.label.to_string(),
            Action::Copy { caption, .. }
            | Action::Replace { caption, .. }
            | Action::Image { caption, .. }
            | Action::Remove { caption, .. }
            | Action::Autorun { caption, .. }
            | Action::WriteFile { caption, .. } => caption.to_string(),
            Action::RetargetStore(retarget) => retarget.caption.to_string(),
            Action::Ventoy(_) => "正在更新 Ventoy 组件".to_string(),
            Action::LocalInstall(_) => "正在写入启动项".to_string(),
            Action::LocalUninstall(_) => "正在移除启动项".to_string(),
            Action::LocalUpgrade(_) => "正在更新内核".to_string(),
            Action::LocalReboot(_) => "正在安排下次启动".to_string(),
        }
    }

    /// The stage this belongs to, which decides the error code on failure.
    pub fn stage(&self) -> Stage {
        match self {
            Action::Run(step) => step.stage,
            Action::Copy { .. } => Stage::CopyFiles,
            // A failure here is a failure to put a file on the volume, which is
            // the same thing a copy failure is and reports the same code.
            Action::Autorun { .. } => Stage::CopyFiles,
            Action::Replace { .. } => Stage::WriteBoot,
            // Aiming a store is writing the boot path, and fails for the same
            // reasons a boot manager that will not install does.
            Action::RetargetStore(_) => Stage::WriteBoot,
            Action::Image { .. } => Stage::BuildImage,
            Action::Ventoy(_) => Stage::WriteBoot,
            Action::LocalInstall(_) => Stage::RegisterBoot,
            Action::LocalUninstall(_) => Stage::Cleanup,
            Action::LocalUpgrade(_) => Stage::RegisterBoot,
            Action::LocalReboot(_) => Stage::RegisterBoot,
            Action::Remove { .. } => Stage::Cleanup,
            Action::WriteFile { .. } => Stage::Preflight,
        }
    }
}

/// The catalogue entry a failure reports.
///
/// The stage is what actually went wrong, so it drives the choice; the job only
/// breaks the ties where the same stage means something different — an upgrade
/// failing to write `boot.wim` is not the same thing as a fresh layout failing
/// to install the boot code.
pub fn code_for(job: JobKind, stage: Stage) -> &'static str {
    match stage {
        Stage::Partition => "PD-1005",
        Stage::Format => "PD-1006",
        Stage::WriteBoot => {
            if job == JobKind::Upgrade {
                "PD-2002"
            } else {
                "PD-1007"
            }
        }
        Stage::CopyFiles => "PD-2003",
        Stage::BuildImage => "PD-3002",
        Stage::Verify => "PD-3003",
        Stage::RegisterBoot => "PD-5001",
        Stage::Cleanup => "PD-1005",
        Stage::Preflight => match job {
            JobKind::BuildIso => "PD-3001",
            JobKind::LocalInstall
            | JobKind::LocalUninstall
            | JobKind::LocalUpgrade
            | JobKind::LocalReboot => "PD-5001",
            JobKind::Upgrade | JobKind::Repair => "PD-2001",
            JobKind::Restore => "PD-4001",
            _ => "PD-1001",
        },
        Stage::Probe => "PD-1001",
        Stage::Elevation => "PD-1003",
        Stage::External => "PD-1007",
    }
}

fn failure(code: &str, detail: impl Into<String>) -> Failure {
    Failure::new(error::require(code)).with_detail(detail)
}

// --- planning ---------------------------------------------------------------

/// Turns a request into the complete, ordered list of actions it implies.
///
/// Nothing is executed. The list is what the progress percentage is computed
/// from, and what the tests read.
pub fn plan(request: &Request) -> Result<Vec<Action>, Failure> {
    match request {
        Request::Create(create) => plan_create(create),
        Request::Upgrade(upgrade) => plan_upgrade(upgrade),
        Request::Repair(repair) => Ok(vec![Action::Copy {
            caption: "重写引导文件",
            entries: payload::data_entries(),
            volume: Volume::Root(repair.data_root.clone()),
        }]),
        Request::Restore(restore) => {
            let steps = partition::restore(
                restore.disk_index,
                &restore.label,
                restore.fs,
                &restore.tools,
            )?;
            Ok(steps.into_iter().map(Action::Run).collect())
        }
        Request::Ventoy(request) => Ok(vec![Action::Ventoy(request.clone())]),
        Request::BuildIso(request) => plan_iso(request),
        Request::LocalInstall(request) => Ok(vec![Action::LocalInstall(request.clone())]),
        Request::LocalUninstall(request) => Ok(vec![Action::LocalUninstall(request.clone())]),
        // The engine reads the registration out of the state file itself, so
        // planning stays a pure function of the request on every platform.
        Request::LocalUpgrade(request) => Ok(vec![Action::LocalUpgrade(request.clone())]),
        Request::LocalReboot(request) => Ok(vec![Action::LocalReboot(request.clone())]),
    }
}

fn plan_create(create: &Create) -> Result<Vec<Action>, Failure> {
    let layout = &create.layout;
    let mut actions: Vec<Action> = partition::plan(layout, &create.tools)?
        .into_iter()
        .map(Action::Run)
        .collect();

    // The data volume is the one the user picked, so it is already mounted.
    actions.push(Action::Copy {
        caption: "复制引导文件",
        entries: payload::data_entries(),
        volume: Volume::Root(create.data_root.clone()),
    });

    // The drive's own picture, in the accent the interface is wearing. It goes
    // on after the payload so it also replaces one left by an earlier run.
    actions.push(Action::Autorun {
        caption: "绘制启动图标",
        volume: Volume::Root(create.data_root.clone()),
        tint: create.icon,
    });

    actions.extend(efi_actions(layout, &create.data_root, &create.tools));

    // Hide the EFI volumes only once their files and (for a shared kernel) the
    // store retarget are on disk: a hidden MBR partition is not mounted, and
    // hiding it before the copies leaves the payload nowhere to land.
    if layout.mode.has_efi_volume() {
        actions.extend(
            partition::hide_efi_steps(
                layout.disk_index,
                layout.efi_volume_count(),
                &create.tools,
            )
            .into_iter()
            .map(Action::Run),
        );
    }

    Ok(actions)
}

/// The copies that put the boot files on the volumes the layout made.
///
/// The two shapes are genuinely different, which is why this branches rather
/// than looping. A layout with EFI volumes gives each signing chain a volume
/// of its own, addressed by its place on the disk because it never gets a
/// drive letter; the single-partition layout keeps both chains in the data
/// volume's one boot directory and hands the firmware a menu to choose with,
/// because there is nowhere else for them to go.
fn efi_actions(layout: &LayoutRequest, data_root: &Path, tools: &ToolPaths) -> Vec<Action> {
    if !layout.mode.has_efi_volume() {
        return vec![Action::Copy {
            caption: "写入 EFI 引导文件",
            entries: payload::efi_menu_entries(layout.certs),
            volume: Volume::Root(data_root.to_path_buf()),
        }];
    }

    let labels = layout.efi_labels();
    let chains = layout.certs.chains();
    let shared = shares_kernel(layout.boot_plan, chains.len());

    let mut actions: Vec<Action> = chains
        .into_iter()
        .enumerate()
        .map(|(index, ca_2023)| Action::Copy {
            caption: if ca_2023 {
                "写入 EFI 引导文件（2023）"
            } else {
                "写入 EFI 引导文件（2011）"
            },
            // Only the first volume carries the kernel unless every volume is
            // meant to boot on its own.
            entries: payload::efi_chain_entries(ca_2023, index == 0 || !shared),
            volume: Volume::Partition {
                disk: layout.disk_index,
                index: index as i32 + 1,
                label: labels[index],
            },
        })
        .collect();

    // A shared drive's second volume was handed a store and no kernel, so it is
    // aimed at the first volume's copy. This runs after the copies rather than
    // before them, because it rewrites what the copy has just put down.
    if shared {
        actions.push(retarget(
            Volume::Partition {
                disk: layout.disk_index,
                index: 1,
                label: labels[0],
            },
            Volume::Partition {
                disk: layout.disk_index,
                index: 2,
                label: labels[1],
            },
            tools,
        ));
    }

    actions
}

/// The action that aims a later EFI volume's store at the first one's kernel.
fn retarget(kernel: Volume, store: Volume, tools: &ToolPaths) -> Action {
    Action::RetargetStore(Box::new(Retarget {
        caption: "指向共享内核",
        kernel,
        kernel_image: payload::image_path(),
        store,
        store_path: payload::store_path(),
        tools: tools.clone(),
    }))
}

/// Whether the choice leaves the kernel on the first EFI volume alone.
///
/// A second volume is the whole point: with one chain there is nothing to
/// share with, so the choice means nothing and the kernel goes where it always
/// goes.
fn shares_kernel(boot_plan: BootPlan, chains: usize) -> bool {
    !boot_plan.writes_kernel_to_every_volume() && chains > 1
}

/// One EFI volume of a disk whose number may not be known.
///
/// A fresh layout always knows it — the user picked the device a moment ago —
/// while an upgrade runs off the recorded drive letter and may not. Falling
/// back to the label costs a lookup and still finds the volume.
fn efi_volume(disk: Option<i32>, index: i32, label: &'static str) -> Volume {
    match disk {
        Some(disk) => Volume::Partition { disk, index, label },
        None => Volume::Label(label),
    }
}

fn plan_upgrade(upgrade: &Upgrade) -> Result<Vec<Action>, Failure> {
    // Every PE file a prepared drive carries comes out of `Bin\boot`, and an
    // upgrade refreshes that tree whole rather than picking a file or two out
    // of it — the same entry list a fresh layout copies, onto the same volume.
    // An upgraded drive therefore ends up holding exactly what a newly made
    // one holds, which is the only version of "upgrade" that stays true as the
    // payload gains and loses files between releases.
    //
    // Neither the kernel nor the ramdisk descriptor is named here for that
    // reason: they are two files inside the tree, and singling them out is how
    // the rest of it — `BOOTMGR`, the two legacy loaders, whatever the next
    // release adds — would silently never reach a drive that was upgraded
    // instead of remade.
    let mut actions = vec![Action::Copy {
        caption: "更新引导文件",
        entries: payload::boot_entries(),
        volume: Volume::Root(upgrade.data_root.clone()),
    }];

    // The EFI volumes carry the other half of the boot files, and they are the
    // half an upgrade used to miss: they hold the boot manager for their own
    // signing chain and the store that points the firmware at the kernel.
    // They are reached by position, because a finished drive has them hidden
    // and Windows never gave them a letter.
    if upgrade.layout.has_efi_volume() {
        // `certs` describes the drive as it was built, so a chain that was
        // never written has no volume to refresh and none is invented here.
        let labels = partition::efi_labels(upgrade.certs);
        for (position, ca_2023) in upgrade.certs.chains().into_iter().enumerate() {
            let with_kernel = position == 0 || upgrade.boot_plan.writes_kernel_to_every_volume();
            actions.push(Action::Copy {
                caption: if ca_2023 {
                    "更新 EFI 引导文件（2023）"
                } else {
                    "更新 EFI 引导文件（2011）"
                },
                entries: payload::efi_chain_entries(ca_2023, with_kernel),
                volume: efi_volume(upgrade.disk_index, position as i32 + 1, labels[position]),
            });
        }

        // A shared drive is refreshed into the shape it was built in. The copy
        // above has just put the template's store back on the second volume,
        // and that store points at the volume it sits on — which is the one
        // volume on the drive without a kernel on it.
        if shares_kernel(upgrade.boot_plan, labels.len()) {
            actions.push(retarget(
                efi_volume(upgrade.disk_index, 1, labels[0]),
                efi_volume(upgrade.disk_index, 2, labels[1]),
                &upgrade.tools,
            ));
        }

        // Files and retargets are done; only now hide the volumes.
        if let Some(disk) = upgrade.disk_index {
            actions.extend(
                partition::hide_efi_steps(disk, labels.len(), &upgrade.tools)
                    .into_iter()
                    .map(Action::Run),
            );
        }
    }

    if upgrade.refresh_external_config {
        actions.push(Action::Copy {
            caption: "更新外部配置",
            entries: payload::external_entries(),
            volume: Volume::Root(upgrade.data_root.clone()),
        });
    }

    Ok(actions)
}

fn plan_iso(request: &IsoRequest) -> Result<Vec<Action>, Failure> {
    let mut actions = plan_staging(request);

    let command = iso::build(request, &paths::oscdimg_executable())?;
    actions.push(Action::Image {
        caption: "生成镜像",
        command,
        digest: digest_for(request),
    });

    Ok(actions)
}

/// The steps that fill the staging directory, which is where a mounted image
/// stops being different from a prepared volume.
///
/// Split out from [`plan_iso`] because packing needs `oscdimg` and the payload
/// to be present, and what the staging steps *are* is worth being able to
/// assert on any machine.
fn plan_staging(request: &IsoRequest) -> Vec<Action> {
    // The image root is the same tree a prepared volume gets, so it is staged
    // through the same entry list rather than a second description of it.
    vec![
        Action::Copy {
            caption: "准备镜像文件",
            entries: payload::data_entries(),
            volume: Volume::Root(request.source_dir.clone()),
        },
        // A mounted image gets the same picture a prepared drive does, and it
        // is drawn after the staging copy so the image carries this run's
        // accent rather than whatever a previous run left in the staging tree.
        Action::Autorun {
            caption: "绘制启动图标",
            volume: Volume::Root(request.source_dir.clone()),
            tint: request.icon,
        },
    ]
}

/// The checksum side-car, when one was asked for.
///
/// It rides along with the packing action instead of being a second pass over
/// the image, so hashing costs nothing extra on a build that already reads the
/// whole tree.
fn digest_for(request: &IsoRequest) -> Option<Box<IsoRequest>> {
    request.write_checksum.then(|| Box::new(request.clone()))
}

// --- running ----------------------------------------------------------------

/// Runs a request to completion.
///
/// `report` is called before every action with a position in the list, and
/// again per copied file inside a copy, so the progress bar moves on big
/// payloads rather than jumping between actions.
pub fn execute(request: &Request, report: Reporter<'_>) -> Result<(), Failure> {
    let job = request.job();
    let actions = plan(request)?;
    let total = actions.len().max(1) as f32;

    for (index, action) in actions.iter().enumerate() {
        let start = index as f32 / total;
        let span = 1.0 / total;
        report(Progress::new(action.caption(), start));
        run_action(action, job, start, span, report)?;
    }

    report(Progress::new("完成", 1.0));
    Ok(())
}

fn run_action(
    action: &Action,
    job: JobKind,
    start: f32,
    span: f32,
    report: Reporter<'_>,
) -> Result<(), Failure> {
    match action {
        Action::Run(step) => run_step(step, job),
        Action::Copy {
            entries,
            volume,
            caption,
        } => {
            let root = volume.resolve()?;
            // One report per file keeps the bar alive over `boot.wim`.
            let mut files = 0u64;
            let outcome = payload::install(entries, &root, &mut |path| {
                files += 1;
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| root.display().to_string());
                report(Progress::new(
                    format!("{caption}: {name}"),
                    // Creep towards the end of this action without reaching it.
                    start + span * (1.0 - 1.0 / (1.0 + files as f32 / 8.0)),
                ));
            });
            match outcome {
                Ok(_) => Ok(()),
                Err(problem) => Err(problem.into()),
            }
        }
        Action::Autorun {
            volume,
            tint,
            caption,
        } => {
            let root = volume.resolve()?;
            let path = root.join(icon::AUTORUN);
            // No interim progress: painting the seven sizes takes about as long
            // as writing them, and both are over before the caption could be
            // read. The action's own line is already on screen.
            fs::write(&path, icon::ico(*tint)).map_err(|error| {
                failure(
                    code_for(job, Stage::CopyFiles),
                    format!("{caption}失败: 无法写入 {} ({error})", path.display()),
                )
            })
        }
        Action::Replace {
            source,
            volume,
            relative,
            optional,
            caption,
        } => {
            if *optional && !source.is_file() {
                return Ok(());
            }
            if !source.is_file() {
                return Err(failure(
                    code_for(job, Stage::WriteBoot),
                    format!("{caption}失败: 内置文件缺失 {}", source.display()),
                ));
            }
            let destination = volume.resolve()?.join(relative);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent).map_err(|error| {
                    failure(
                        code_for(job, Stage::WriteBoot),
                        format!("{caption}失败: 无法创建 {} ({error})", parent.display()),
                    )
                })?;
            }
            fs::copy(source, &destination).map_err(|error| {
                failure(
                    code_for(job, Stage::WriteBoot),
                    format!("{caption}失败: {} ({error})", destination.display()),
                )
            })?;
            Ok(())
        }
        Action::RetargetStore(retarget) => run_retarget(
            &retarget.kernel,
            &retarget.kernel_image,
            &retarget.store,
            &retarget.store_path,
            &retarget.tools,
            job,
        ),
        Action::Image {
            command, digest, ..
        } => {
            let output = process::run(command);
            if !output.started || output.exit_code != 0 {
                return Err(failure(
                    code_for(job, Stage::BuildImage),
                    describe_failure("生成镜像失败", &output),
                ));
            }
            if let Some(request) = digest {
                write_checksum(request)?;
            }
            Ok(())
        }
        Action::Ventoy(request) => run_ventoy(request, start, span, report),
        Action::LocalInstall(request) => run_local_install(request),
        Action::LocalUninstall(request) => run_local_uninstall(request),
        Action::LocalUpgrade(request) => run_local_upgrade(request),
        Action::LocalReboot(request) => run_local_reboot(request),
        Action::Remove { files, .. } => {
            for path in files {
                payload::remove_if_present(path).map_err(|error| {
                    failure("PD-1005", format!("无法删除 {} ({error})", path.display()))
                })?;
            }
            Ok(())
        }
        Action::WriteFile { path, contents, .. } => {
            if let Some(parent) = path.parent() {
                paths::ensure_dir(parent).map_err(|error| {
                    failure(
                        code_for(job, Stage::Preflight),
                        format!("无法创建 {} ({error})", parent.display()),
                    )
                })?;
            }
            fs::write(path, contents).map_err(|error| {
                failure(
                    code_for(job, Stage::Preflight),
                    format!("无法写入 {} ({error})", path.display()),
                )
            })
        }
    }
}

fn run_step(step: &Step, job: JobKind) -> Result<(), Failure> {
    let output = process::run(&step.command);
    if output.started && output.exit_code == 0 {
        return Ok(());
    }
    // A best-effort step is one whose failure leaves the drive exactly as the
    // user wants it — taking a letter off an EFI volume Windows never mounted.
    // See `Step::best_effort`.
    if step.best_effort {
        return Ok(());
    }
    Err(failure(
        code_for(job, step.stage),
        describe_failure(step.label, &output),
    ))
}

// --- aiming a store at another volume's kernel ------------------------------

/// Takes the drive letters a rewrite needs, aims the store at the kernel, and
/// gives the letters back.
///
/// The giving back is not conditional. A letter left on a partition that is
/// about to be hidden is a volume the user watches appear and then wonders
/// about, and a rewrite that failed is not a reason to leave one there.
fn run_retarget(
    kernel: &Volume,
    kernel_image: &Path,
    store: &Volume,
    store_path: &Path,
    tools: &ToolPaths,
    job: JobKind,
) -> Result<(), Failure> {
    let mut lender = LetterLender::new(&tools.diskpart);
    let outcome = aim_store(
        &mut lender,
        kernel,
        kernel_image,
        store,
        store_path,
        tools,
        job,
    );
    lender.give_back(job);
    outcome
}

/// The drive letters currently on loan, and the partitions they came from.
///
/// A struct rather than a bare `Vec` so that nothing can borrow a letter
/// without the caller having something to hand back at the end: every mount
/// goes through [`LetterLender::mount`], which either uses a letter the volume
/// already has or takes one and records where from.
struct LetterLender<'a> {
    /// `diskpart`, which lends them.
    diskpart: &'a Path,
    /// The free letters, in the order they should be taken.
    spare: Vec<char>,
    /// Each loan, as the disk and one-based partition it was made to.
    lent: Vec<(i32, i32, char)>,
}

impl<'a> LetterLender<'a> {
    fn new(diskpart: &'a Path) -> Self {
        Self {
            diskpart,
            spare: spare_letters(),
            lent: Vec::new(),
        }
    }

    /// The root of `volume`, borrowing a letter when it has none.
    fn mount(&mut self, volume: &Volume, job: JobKind) -> Result<PathBuf, Failure> {
        match volume {
            Volume::Root(root) => Ok(root.clone()),
            // A volume Windows has already mounted is used where it stands, so
            // the letter the user knows it by is the one that gets written.
            Volume::Label(label) => Volume::Label(label).resolve(),
            Volume::Partition { .. } => {
                let (disk, partition) = volume
                    .partition_number()
                    .expect("the arm above is the only one with a place on a disk");
                let letter = self.spare.pop().ok_or_else(|| {
                    failure(
                        code_for(job, Stage::WriteBoot),
                        format!("没有空闲的盘符可以借给第 {partition} 分区，请先断开一两个网络驱动器再试"),
                    )
                })?;
                let step = partition::lend_letter(self.diskpart, disk, partition, letter);
                run_step(&step, job)?;
                self.lent.push((disk, partition, letter));
                Ok(PathBuf::from(format!("{letter}:\\")))
            }
        }
    }

    /// Hands every letter back, newest first.
    fn give_back(&mut self, job: JobKind) {
        for (disk, partition, letter) in std::mem::take(&mut self.lent).into_iter().rev() {
            let step = partition::return_letter(self.diskpart, disk, partition, letter);
            // A letter that will not come back is not worth failing a job over:
            // the drive boots either way, and one can be removed by hand.
            let _ = run_step(&step, job);
        }
    }
}

/// Points one store at the kernel another volume holds.
fn aim_store(
    lender: &mut LetterLender<'_>,
    kernel: &Volume,
    kernel_image: &Path,
    store: &Volume,
    store_path: &Path,
    tools: &ToolPaths,
    job: JobKind,
) -> Result<(), Failure> {
    let kernel_root = lender.mount(kernel, job)?;
    let store_root = lender.mount(store, job)?;

    // Nothing may be pointed at a kernel that is not there. Checking beats
    // trusting the plan: the two volumes are written in one order and aimed in
    // another, and getting that wrong is a drive that only fails once someone
    // tries to boot it.
    let image = kernel_root.join(kernel_image);
    if !image.is_file() {
        return Err(failure(
            code_for(job, Stage::WriteBoot),
            format!("共享内核的卷上没有 {}，无法指向它", image.display()),
        ));
    }
    let kernel_letter = root_letter(&kernel_root)?;
    let store_file = store_root.join(store_path);

    let report = process::run(&bcdedit_query(&tools.bcdedit, &store_file));
    if !report.started || report.exit_code != 0 {
        return Err(failure(
            code_for(job, Stage::WriteBoot),
            describe_failure("无法读取 EFI 启动存储", &report),
        ));
    }

    let entries = boot_entries_in(&report.output);
    if entries.is_empty() {
        return Err(failure(
            code_for(job, Stage::WriteBoot),
            format!(
                "{} 里没有可以指向的启动项，无法共享内核",
                store_file.display()
            ),
        ));
    }

    let commands = retarget_commands(&tools.bcdedit, &store_file, &entries, kernel_letter, kernel_image);
    for command in commands {
        let output = process::run(&command);
        if !output.started || output.exit_code != 0 {
            return Err(failure(
                code_for(job, Stage::WriteBoot),
                describe_failure("指向共享内核失败", &output),
            ));
        }
    }

    Ok(())
}

/// The letters nothing is using, in the order they should be taken.
///
/// From `Z` down, because the letters a user is likeliest to have plans for
/// are the ones near the front, and one of these sits on a hidden partition
/// for a second or two at most.
fn spare_letters() -> Vec<char> {
    let taken: Vec<char> = device::enumerate()
        .into_iter()
        .map(|drive| drive.letter)
        .collect();

    ('D'..='Z')
        .rev()
        .filter(|letter| !taken.iter().any(|used| used.eq_ignore_ascii_case(letter)))
        .collect()
}

/// The letter a volume is mounted at — `E:\` gives `E`.
fn root_letter(root: &Path) -> Result<char, Failure> {
    root.to_string_lossy()
        .chars()
        .next()
        .filter(|letter| letter.is_ascii_alphabetic())
        .ok_or_else(|| {
            failure(
                "PD-1007",
                format!("无法确定 {} 的盘符，不能把它写进启动存储", root.display()),
            )
        })
}

/// `bcdedit /store <store> /enum osloader`.
fn bcdedit_query(bcdedit: &Path, store: &Path) -> CommandSpec {
    CommandSpec::new(bcdedit)
        .args(["/store"])
        .arg(store)
        .args(["/enum", "osloader"])
}

/// The `bcdedit` calls that aim a store at another volume's kernel.
///
/// Two per boot entry — the firmware reads one and Windows re-reads the other,
/// and a store carrying one but not the other boots once and then stops — plus
/// one for the ramdisk options, which say where the descriptor beside the
/// kernel is read from. The path in each one stays exactly as the template
/// spells it; only the volume in front of it changes.
///
/// The options are named as `{ramdiskoptions}` rather than by the GUID that
/// follows the comma in the store. That name is one of `bcdedit`'s own
/// aliases, it always resolves to the options object beside the entry, and
/// using it means not reading a GUID out of the report only to paste it back
/// in.
fn retarget_commands(
    bcdedit: &Path,
    store: &Path,
    entries: &[String],
    kernel_letter: char,
    kernel_image: &Path,
) -> Vec<CommandSpec> {
    let demand = format!(r"ramdisk=[{kernel_letter}:]\{}", kernel_image.display());
    let mut commands = Vec::new();

    for entry in entries {
        for field in ["device", "osdevice"] {
            commands.push(
                CommandSpec::new(bcdedit)
                    .args(["/store"])
                    .arg(store)
                    .args(["/set"])
                    .arg(entry)
                    .args([field, demand.as_str()]),
            );
        }
    }

    commands.push(
        CommandSpec::new(bcdedit)
            .args(["/store"])
            .arg(store)
            .args(["/set", "{ramdiskoptions}", "ramdisksdidevice"])
            .arg(format!("partition={kernel_letter}:")),
    );

    commands
}

/// The boot entries a store holds, read out of `bcdedit /enum osloader`.
///
/// The report is localized — `标识符` on a Chinese machine, `identifier`
/// elsewhere — so the field names cannot be what this goes by. Every entry is
/// printed as a block under a line of dashes and the identifier opens the
/// block, which leaves the separator and the *shape* of the value as the two
/// things that hold in any language.
fn boot_entries_in(report: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    let mut opening_line = false;

    for line in report.lines() {
        let trimmed = line.trim();
        if is_rule(trimmed) {
            opening_line = true;
            continue;
        }
        if !opening_line || trimmed.is_empty() {
            continue;
        }
        // Only the first line of a block is the identifier. Everything after
        // it — the device, the description — names other objects, and aiming
        // the kernel at one of those would be aiming it at nothing.
        opening_line = false;
        if let Some(identifier) = trailing_identifier(trimmed) {
            if !entries.contains(&identifier) {
                entries.push(identifier);
            }
        }
    }

    entries
}

/// The line of dashes `bcdedit` prints above every entry.
fn is_rule(line: &str) -> bool {
    line.len() >= 5 && line.chars().all(|character| character == '-')
}

/// The `{...}` a line ends with, when it is a boot entry's own identifier.
///
/// `{bootmgr}` and `{ramdiskoptions}` are aliases rather than entries, and
/// neither can be aimed at a kernel, so a value without the dashes of a GUID
/// is not one of these.
fn trailing_identifier(line: &str) -> Option<String> {
    let last = line.split_whitespace().next_back()?;
    let inner = last.strip_prefix('{')?.strip_suffix('}')?;
    (!inner.is_empty() && inner.contains('-')).then(|| last.to_string())
}

/// A one-line explanation that prefers what the tool actually said.
fn describe_failure(what: &str, output: &process::CommandOutput) -> String {
    let code = if output.started {
        format!("退出代码 {}", output.exit_code)
    } else {
        match output.win32_error {
            Some(value) => format!("无法启动程序: {}", error::describe_win32(value)),
            None => "无法启动程序".to_string(),
        }
    };
    match tail(&output.output) {
        Some(text) => format!("{what}: {code}\n{text}"),
        None => format!("{what}: {code}"),
    }
}

/// The last few lines of a tool's output, which is where it explains itself.
fn tail(output: &str) -> Option<String> {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let start = lines.len().saturating_sub(4);
    Some(lines[start..].join("\n"))
}

fn write_checksum(request: &IsoRequest) -> Result<(), Failure> {
    let output = process::run(&iso::checksum_command(request));
    let digest = if output.started && output.exit_code == 0 {
        iso::parse_checksum(&output.output)
    } else {
        None
    };
    let digest = digest.ok_or_else(|| {
        iso::checksum_failure(format!(
            "无法计算 {} 的校验值: {}",
            request.checksum.label(),
            describe_failure("certutil", &output)
        ))
    })?;

    let path = request.checksum_path();
    fs::write(&path, iso::checksum_file_contents(&digest, &request.output_path)).map_err(
        |error| iso::checksum_failure(format!("无法写入 {} ({error})", path.display())),
    )
}

/// Runs the Ventoy command line and follows its status files to the end.
fn run_ventoy(
    request: &VentoyRequest,
    start: f32,
    span: f32,
    report: Reporter<'_>,
) -> Result<(), Failure> {
    let files = request.files();
    paths::ensure_dir(&request.working_directory)
        .map_err(|error| failure("PD-1007", format!("无法创建工作目录 ({error})")))?;
    // A stale `cli_done.txt` from a previous run would be read as this run's
    // result, so the status files are cleared first.
    let _ = ventoy::clear_status(&files);

    let command = ventoy::command(request, &paths::ventoy_executable())?;
    let launched = process::spawn_detached(&command);
    if !launched.started {
        return Err(failure(
            "PD-1007",
            describe_failure("无法启动 Ventoy2Disk.exe", &launched),
        ));
    }

    let deadline = Instant::now() + VENTOY_TIMEOUT;
    loop {
        match ventoy::read_status(&files) {
            ventoy::Status::Succeeded => return Ok(()),
            ventoy::Status::Failed => {
                let log = fs::read_to_string(&files.log).unwrap_or_default();
                return Err(failure(
                    "PD-1007",
                    format!(
                        "Ventoy 组件更新失败{}",
                        tail(&log)
                            .map(|text| format!(":\n{text}"))
                            .unwrap_or_default()
                    ),
                ));
            }
            ventoy::Status::Running { percent } => {
                report(Progress::new(
                    format!("正在更新 Ventoy 组件 {percent}%"),
                    start + span * (percent as f32 / 100.0),
                ));
            }
            ventoy::Status::Idle => {}
        }

        if Instant::now() >= deadline {
            return Err(failure(
                "PD-1007",
                "Ventoy 组件更新超时，请确认设备仍然连接后重试",
            ));
        }
        std::thread::sleep(VENTOY_POLL);
    }
}

/// Stages the kernel, registers the entry, and records what it created.
fn run_local_install(request: &LocalModeRequest) -> Result<(), Failure> {
    let bcdedit = paths::bcdedit_executable();
    // The loader file name differs between BIOS and UEFI firmware, and only
    // `bcdedit` can say which one this machine boots with.
    let probe = process::run(&local::probe_loader_command(&bcdedit));
    let loader_path = local::loader_path_from_report(&probe.output);

    let plan = local::install(
        request,
        BootIdentifiers::generate(),
        loader_path,
        &bcdedit,
    )?;

    for file in &plan.files {
        if let Some(parent) = file.destination.parent() {
            paths::ensure_dir(parent).map_err(|error| {
                failure("PD-5001", format!("无法创建 {} ({error})", parent.display()))
            })?;
        }
        fs::copy(&file.source, &file.destination).map_err(|error| {
            failure(
                "PD-5001",
                format!("无法复制 {} ({error})", file.destination.display()),
            )
        })?;
    }

    for step in &plan.steps {
        run_step(step, JobKind::LocalInstall)?;
    }

    // Written last: the file is what makes the entry uninstallable, so it must
    // not exist unless the registration succeeded.
    let contents = local::state_contents(&plan.identifiers);
    if let Some(parent) = plan.state_file.parent() {
        paths::ensure_dir(parent)
            .map_err(|error| failure("PD-5001", format!("无法创建 {} ({error})", parent.display())))?;
    }
    fs::write(&plan.state_file, contents).map_err(|error| {
        failure(
            "PD-5001",
            format!("无法写入 {} ({error})", plan.state_file.display()),
        )
    })
}

fn run_local_uninstall(request: &LocalModeRequest) -> Result<(), Failure> {
    let identifiers = read_registration(request)?;

    let plan = local::uninstall(request, &identifiers, &paths::bcdedit_executable());
    for step in &plan.steps {
        run_step(step, JobKind::LocalUninstall)?;
    }
    for path in &plan.files {
        payload::remove_if_present(path)
            .map_err(|error| failure("PD-5001", format!("无法删除 {} ({error})", path.display())))?;
    }
    let _ = payload::remove_if_present(&plan.state_file);
    Ok(())
}

/// Replaces the staged kernel behind a registration that already exists.
fn run_local_upgrade(request: &LocalModeRequest) -> Result<(), Failure> {
    let identifiers = read_registration(request)?;
    let plan = local::upgrade(request, &identifiers, &paths::bcdedit_executable())?;

    for file in &plan.files {
        fs::copy(&file.source, &file.destination).map_err(|error| {
            failure(
                "PD-5001",
                format!("无法替换 {} ({error})", file.destination.display()),
            )
        })?;
    }

    for step in &plan.steps {
        run_step(step, JobKind::LocalUpgrade)?;
    }

    // Rewritten with the identifiers that were already there: an upgrade must
    // not change which entry the machine boots from.
    let contents = local::state_contents(&identifiers);
    fs::write(&plan.state_file, contents).map_err(|error| {
        failure(
            "PD-5001",
            format!("无法写入 {} ({error})", plan.state_file.display()),
        )
    })
}

/// Hands the next boot to the registered entry, then restarts the machine.
///
/// There is nothing to clean up if the restart command is refused: the machine
/// simply stays on, and `bootsequence` is consumed by the next boot either way.
fn run_local_reboot(request: &LocalModeRequest) -> Result<(), Failure> {
    let identifiers = read_registration(request)?;
    let plan = local::reboot(
        &identifiers,
        &paths::bcdedit_executable(),
        &paths::shutdown_executable(),
    )?;

    for step in &plan.steps {
        run_step(step, JobKind::LocalReboot)?;
    }
    Ok(())
}

/// The registration the state file records.
///
/// The three operations that only work on an installed machine all need it and
/// all have to say the same thing when it is gone.
fn read_registration(request: &LocalModeRequest) -> Result<BootIdentifiers, Failure> {
    let state_file = local::state_file(&request.install_directory);
    let text = fs::read_to_string(&state_file).unwrap_or_default();
    let identifiers = local::parse_state(&text);

    if identifiers.is_complete() {
        return Ok(identifiers);
    }

    // Nothing was registered by us, or the record is gone. The screen says so
    // before this runs, so reaching here means the file changed under us.
    Err(failure(
        "PD-5001",
        format!("找不到安装记录 {}", state_file.display()),
    ))
}

// --- building a request from the form ---------------------------------------

/// Everything the interface knows when a job starts.
#[derive(Debug)]
pub struct Inputs<'a> {
    pub preferences: &'a Preferences,
    pub state: &'a AppState,
    /// The chosen device, when the job is pointed at one.
    pub device: Option<&'a DriveInfo>,
}

/// Turns a job and the current form into the request the engine runs.
///
/// This is the only bridge between the interface and the engine, which keeps
/// the "which device, which mode, which label" decisions in one testable
/// place instead of spread across the widgets.
pub fn build(kind: JobKind, inputs: &Inputs<'_>) -> Result<Request, Failure> {
    let preferences = inputs.preferences;

    match kind {
        JobKind::Create => {
            let device = require_device(inputs, "请先在“目标设备”里选择一个要制作的 U 盘")?;
            let disk = device.physical_disk;
            if disk < 0 {
                return Err(failure(
                    "PD-1001",
                    "无法把所选卷映射到物理磁盘，已中止以免写错设备",
                ));
            }
            let layout = LayoutRequest::new(
                disk,
                preferences.partition_mode,
                preferences.effective_fs(),
                preferences.usb_label.clone(),
            )
            .with_boot_type(preferences.boot_type)
            .with_engine(preferences.effective_engine())
            .with_certs(preferences.cert_plan)
            .with_boot_plan(preferences.effective_boot_plan())
            // The size of the first EFI volume is the one number on the 设备 tab
            // that changes what this job *writes* rather than how it looks, so
            // it is handed to the planner here and nowhere else.
            .with_efi_size(preferences.efi_size_mib)
            // The payload engines divide the disk up by its own size instead of
            // shrinking what is on it, so they are told the capacity here; the
            // `diskpart` engine ignores it.
            .with_disk_size(device.total_bytes / (1024 * 1024));

            Ok(Request::Create(Box::new(Create {
                layout,
                data_root: volume_root(device),
                tools: ToolPaths::bundled(),
                // The stick wears the same accent the window does, in the light
                // appearance — see `icon::IconTint`.
                icon: IconTint::for_hue(preferences.hue),
            })))
        }

        JobKind::Upgrade => {
            if !inputs.state.prepared {
                return Err(failure(
                    "PD-2001",
                    "当前没有已制作的 PanDa PE 启动盘，请先使用“开始制作”",
                ));
            }
            let layout = inputs.state.prepared_mode.unwrap_or(preferences.partition_mode);
            Ok(Request::Upgrade(Box::new(Upgrade {
                layout,
                // The picker may hold nothing — an upgrade runs off the
                // recorded letter — so the disk number is optional.
                disk_index: inputs
                    .device
                    .map(|device| device.physical_disk)
                    .filter(|disk| *disk >= 0),
                // What the drive was built with, which is what its volumes
                // hold — not what the form is set to now.
                certs: inputs.state.prepared_cert.unwrap_or(preferences.cert_plan),
                boot_plan: inputs
                    .state
                    .prepared_boot_plan
                    .unwrap_or(BootPlan::Independent),
                data_root: prepared_root(inputs, layout)?,
                refresh_external_config: true,
                tools: ToolPaths::bundled(),
            })))
        }

        JobKind::Repair => {
            let device = require_device(inputs, "请先在“目标设备”里选择一个要修复的 U 盘")?;
            Ok(Request::Repair(Box::new(Repair {
                data_root: volume_root(device),
            })))
        }

        JobKind::Restore => {
            let device = require_device(inputs, "请先在“目标设备”里选择一个要还原的 U 盘")?;
            if device.physical_disk < 0 {
                return Err(failure(
                    "PD-1001",
                    "无法把所选卷映射到物理磁盘，已中止以免写错设备",
                ));
            }
            Ok(Request::Restore(Box::new(Restore {
                disk_index: device.physical_disk,
                label: preferences.usb_label.clone(),
                fs: preferences.effective_fs(),
                tools: ToolPaths::bundled(),
            })))
        }

        JobKind::VentoyUpdate => {
            let device = require_device(inputs, "请先在“目标设备”里选择一个装有 Ventoy 的 U 盘")?;
            // The volume letter is what the user picked; Ventoy is told to
            // resolve it back to the physical disk itself.
            let mut request = VentoyRequest::new(
                ventoy::Action::Upgrade,
                Target::DriveLetter(device.letter),
            );
            request.working_directory = ventoy::default_working_directory();
            Ok(Request::Ventoy(Box::new(request)))
        }

        JobKind::Simulate => Err(failure(
            "PD-1001",
            "模拟启动由前端直接交给模拟器，不经过作业引擎",
        )),

        // 自定义 writes an image that is already on disk, so it has no device
        // to plan against and no form to read; the front end hands it straight
        // to `custom::write`.
        JobKind::Customize => Err(failure(
            "PD-6001",
            "写入内核由自定义页直接发起，不经过制作表单",
        )),

        // A download is one command against a URL; there is no device and no
        // form to read, so the front end hands it straight to `kernel::fetch`.
        JobKind::FetchKernel => Err(failure(
            "PD-6008",
            "下载内核由自定义页直接发起，不经过制作表单",
        )),

        JobKind::BuildIso => {
            let output = preferences.iso_output.trim();
            if output.is_empty() {
                return Err(failure("PD-3001", "请先为生成的镜像选择一个输出位置"));
            }
            let path = PathBuf::from(output);

            // Both folders this job is about to use have to be there before the
            // plan is compiled, and neither is anybody else's to create.
            //
            // The destination is named by the dated default — `D:\输出\...` —
            // which a machine that has never built an image does not have, and
            // `oscdimg` writes one file and makes no directory above it. The
            // staging tree is worse than merely absent: `iso::build` insists the
            // image source exists, and the plan being compiled here is what
            // fills it, so without this the very first image a machine ever
            // builds fails its own preflight against its own scratch folder.
            //
            // A folder that cannot be made is the same class of problem as one
            // that cannot be written, and reports the same code instead of an
            // `oscdimg` exit code.
            let staging = staging_directory();
            prepare_folder("输出目录", &parent_of(&path))?;
            prepare_folder("暂存目录", &staging)?;

            let mut request = IsoRequest::new(staging, path, preferences.iso_label.clone())
                .with_icon(IconTint::for_hue(preferences.hue));
            request.cert_2023 = preferences.iso_cert_2023;
            request.write_checksum = preferences.iso_write_checksum;
            request.checksum = preferences.iso_checksum;
            Ok(Request::BuildIso(Box::new(request)))
        }

        JobKind::LocalInstall
        | JobKind::LocalUninstall
        | JobKind::LocalUpgrade
        | JobKind::LocalReboot => {
            let request = LocalModeRequest {
                install_directory: local::default_install_directory(),
                menu_name: preferences.local_menu_name.clone(),
                wait_seconds: preferences.local_wait_seconds,
                source_wim: paths::boot_wim(),
                source_sdi: paths::boot_sdi(),
            };
            Ok(match kind {
                JobKind::LocalInstall => Request::LocalInstall(Box::new(request)),
                JobKind::LocalUninstall => Request::LocalUninstall(Box::new(request)),
                JobKind::LocalUpgrade => Request::LocalUpgrade(Box::new(request)),
                JobKind::LocalReboot => Request::LocalReboot(Box::new(request)),
                _ => unreachable!("the arm above only admits the four local jobs"),
            })
        }
    }
}

/// Where the image tree is staged before `oscdimg` packs it.
pub fn staging_directory() -> PathBuf {
    paths::store_dir().join("iso-stage")
}

/// Creates a folder a job is about to write into, or explains why it cannot.
///
/// `name` is what the user sees — 输出目录, 暂存目录 — and the system error goes
/// after it, because "cannot create" and "cannot create because the drive is
/// full" are different problems to be told about.
fn prepare_folder(name: &str, folder: &Path) -> Result<(), Failure> {
    paths::ensure_dir(folder).map_err(|error| {
        failure(
            "PD-3001",
            format!("无法创建{name} {} ({error})", folder.display()),
        )
    })
}

fn require_device<'a>(inputs: &Inputs<'a>, message: &str) -> Result<&'a DriveInfo, Failure> {
    inputs
        .device
        .ok_or_else(|| failure("PD-1001", message.to_string()))
}

fn volume_root(device: &DriveInfo) -> PathBuf {
    let text = device.root.trim_end_matches('\\');
    PathBuf::from(format!("{text}\\"))
}

/// The data volume of an already-prepared drive.
///
/// The device is preferred because it is live; the recorded letter is the
/// fallback for when the stick has just been re-inserted and the drive list has
/// not caught up.
fn prepared_root(inputs: &Inputs<'_>, layout: PartitionMode) -> Result<PathBuf, Failure> {
    if let Some(device) = inputs.device {
        return Ok(volume_root(device));
    }
    let recorded = inputs.state.prepared_target.trim();
    if recorded.is_empty() {
        return Err(failure(
            "PD-2001",
            if layout == PartitionMode::Ventoy {
                "找不到已制作的 Ventoy 启动盘，请重新插入设备"
            } else {
                "找不到已制作的启动盘，请重新插入设备"
            },
        ));
    }
    let letter = recorded.trim_end_matches('\\');
    Ok(PathBuf::from(format!("{letter}\\")))
}

/// Whether a device is needed before a job can even be planned.
pub fn requires_device(kind: JobKind) -> bool {
    matches!(
        kind,
        JobKind::Create | JobKind::Repair | JobKind::Restore | JobKind::VentoyUpdate
    )
}

/// The path the completion screen highlights, when there is one.
pub fn reveal_target(request: &Request) -> Option<PathBuf> {
    match request {
        Request::BuildIso(iso) => Some(iso.output_path.clone()),
        _ => None,
    }
}

/// Whether a source file the job depends on is missing.
///
/// Checked before a job starts so the user hears about a stripped-down build
/// before a drive has been wiped, rather than after.
pub fn missing_payload(request: &Request) -> Option<String> {
    let required: Vec<PathBuf> = match request {
        Request::Create(_) | Request::Repair(_) | Request::Upgrade(_) | Request::BuildIso(_) => {
            vec![paths::boot_dir()]
        }
        Request::LocalInstall(_) | Request::LocalUpgrade(_) => {
            vec![paths::boot_wim(), paths::boot_sdi()]
        }
        Request::Ventoy(_) => vec![paths::ventoy_executable()],
        Request::Restore(_) | Request::LocalUninstall(_) | Request::LocalReboot(_) => Vec::new(),
    };
    required
        .into_iter()
        .find(|path| !path.exists())
        .map(|path| path.display().to_string())
}

/// Convenience for the front end: the folder an output path lives in.
pub fn parent_of(path: &Path) -> PathBuf {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CATALOGUE;
    use crate::model::{BootType, CertPlan, ChecksumAlgorithm};
    use std::fs as std_fs;

    fn sandbox(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "pandape-job-{tag}-{}-{}",
            std::process::id(),
            crate::os::timestamp_compact()
        ));
        let _ = std_fs::remove_dir_all(&dir);
        std_fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn device(disk: i32, letter: char, root: &str) -> DriveInfo {
        DriveInfo {
            letter,
            root: root.to_string(),
            label: "TEST".to_string(),
            file_system: "FAT32".to_string(),
            model: "Test Stick".to_string(),
            physical_disk: disk,
            total_bytes: 32 * 1024 * 1024 * 1024,
            free_bytes: 30 * 1024 * 1024 * 1024,
            bus: device::BusType::Usb,
            drive_type: 2,
            media: device::MediaType::Unknown,
            disk_bytes: 0,
        }
    }

    fn create_request(mode: PartitionMode) -> Request {
        create_with(
            LayoutRequest::new(3, mode, FsType::Fat32, "PanDaPE-USB")
                .with_boot_type(BootType::UsbHdd)
                .with_disk_size(32 * 1024),
        )
    }

    fn create_with(layout: LayoutRequest) -> Request {
        Request::Create(Box::new(Create {
            layout,
            data_root: PathBuf::from(r"E:\"),
            tools: ToolPaths::bundled(),
            icon: IconTint::default(),
        }))
    }

    /// Every volume the plan copies boot files onto, in order.
    fn copy_volumes(actions: &[Action]) -> Vec<Volume> {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Copy { volume, .. } => Some(volume.clone()),
                _ => None,
            })
            .collect()
    }

    /// The entry list of one copy, found by the caption the progress line
    /// shows — the copies onto the data and EFI volumes are the same shape, so
    /// the volume alone does not tell them apart.
    fn entries_captioned<'a>(actions: &'a [Action], caption: &str) -> &'a [Entry] {
        actions
            .iter()
            .find_map(|action| match action {
                Action::Copy {
                    caption: text,
                    entries,
                    ..
                } if *text == caption => Some(entries.as_slice()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no copy captioned {caption}"))
    }

    /// Whether any copy carries a source with this file name.
    fn copies_any(entries: &[Entry], name: &str) -> bool {
        entries.iter().any(|entry| entry.source.ends_with(name))
    }

    /// The stage each action belongs to, in order — the shape a plan test reads.
    fn stages(actions: &[Action]) -> Vec<Stage> {
        actions.iter().map(Action::stage).collect()
    }

    fn captions(actions: &[Action]) -> Vec<String> {
        actions.iter().map(Action::caption).collect()
    }

    #[test]
    fn a_fresh_layout_runs_the_partition_plan_before_copying_anything() {
        let request = create_request(PartitionMode::Double);
        let actions = plan(&request).unwrap();

        // Layout and boot-code commands come first, then the payload copies,
        // and EFI hiding runs only after the last copy has landed.
        assert_eq!(actions[0].stage(), Stage::Partition);
        let first_copy = actions
            .iter()
            .position(|action| matches!(action, Action::Copy { .. }))
            .expect("a fresh layout copies files");
        let last_copy = actions
            .iter()
            .rposition(|action| matches!(
                action,
                Action::Copy { .. } | Action::Autorun { .. }
            ))
            .expect("a fresh layout writes payload files");

        for action in &actions[..first_copy] {
            assert!(matches!(action, Action::Run(_)), "commands come first");
        }
        assert!(
            actions[first_copy..=last_copy].iter().all(|action| matches!(
                action,
                Action::Copy { .. } | Action::Autorun { .. } | Action::RetargetStore(_)
            )),
            "got {:?}",
            captions(&actions[first_copy..=last_copy])
        );
        assert!(
            actions[last_copy + 1..]
                .iter()
                .all(|action| matches!(action, Action::Run(_))),
            "only finishing commands (hiding EFI) follow the copies: {:?}",
            captions(&actions[last_copy + 1..])
        );

        let volumes: Vec<&Volume> = actions
            .iter()
            .filter_map(|action| match action {
                Action::Copy { volume, .. } => Some(volume),
                _ => None,
            })
            .collect();
        assert_eq!(
            volumes,
            vec![
                &Volume::Root(PathBuf::from(r"E:\")),
                // The EFI volume is reached by its place on the disk (with
                // its label as fallback); it is hidden after this copy.
                &Volume::Partition {
                    disk: 3,
                    index: 1,
                    label: "EFI2011",
                },
            ]
        );

        // The data volume gets the drive's picture, and only the data volume:
        // an EFI partition is not something Explorer draws.
        let icons: Vec<&Volume> = actions
            .iter()
            .filter_map(|action| match action {
                Action::Autorun { volume, .. } => Some(volume),
                _ => None,
            })
            .collect();
        assert_eq!(icons, vec![&Volume::Root(PathBuf::from(r"E:\"))]);
    }

    #[test]
    fn the_single_partition_layout_has_no_efi_volume() {
        let actions = plan(&create_request(PartitionMode::Single)).unwrap();

        // One volume for everything: the boot files live inside the data
        // partition, so no copy is addressed by disk position or by label.
        for volume in copy_volumes(&actions) {
            assert_eq!(volume, Volume::Root(PathBuf::from(r"E:\")));
        }

        // What goes there is the menu — one directory holding a chain and the
        // shim and GRUB that start it — because a layout with one volume has
        // no partition for the firmware to be pointed at instead.
        let menu = entries_captioned(&actions, "写入 EFI 引导文件");
        assert!(copies_any(menu, "grub.cfg"));
        assert!(copies_any(menu, "grubx64.efi"));
    }

    #[test]
    fn each_certificate_chain_gets_a_volume_of_its_own() {
        // The whole point of 多证书支持: two chains, two partitions, and the
        // firmware picks one by picking a partition rather than from a menu.
        let actions = plan(&create_with(
            LayoutRequest::new(3, PartitionMode::Double, FsType::Fat32, "PanDaPE-USB")
                .with_disk_size(32 * 1024)
                .with_certs(CertPlan::MultiCert),
        ))
        .unwrap();

        assert_eq!(
            copy_volumes(&actions),
            vec![
                Volume::Root(PathBuf::from(r"E:\")),
                Volume::Partition {
                    disk: 3,
                    index: 1,
                    label: "EFI2011",
                },
                Volume::Partition {
                    disk: 3,
                    index: 2,
                    label: "EFI2023",
                },
            ]
        );

        // Each volume gets its own chain's boot manager and nothing of the
        // other's, and each carries a kernel of its own.
        for (caption, wanted, unwanted) in [
            ("写入 EFI 引导文件（2011）", "2011.efi", "2023.efi"),
            ("写入 EFI 引导文件（2023）", "2023.efi", "2011.efi"),
        ] {
            let entries = entries_captioned(&actions, caption);
            assert!(copies_any(entries, wanted), "{wanted} is missing");
            assert!(!copies_any(entries, unwanted), "{unwanted} should not be here");
            assert!(
                copies_any(entries, "boot.wim"),
                "an independent volume carries its own kernel"
            );
        }
    }

    #[test]
    fn a_shared_kernel_is_written_to_one_volume_only() {
        let actions = plan(&create_with(
            LayoutRequest::new(3, PartitionMode::Double, FsType::Fat32, "PanDaPE-USB")
                .with_disk_size(32 * 1024)
                .with_certs(CertPlan::MultiCert)
                .with_boot_plan(BootPlan::Shared),
        ))
        .unwrap();

        // The second volume's store is pointed at the first volume's kernel, so
        // a copy of it there would be several hundred megabytes of dead weight
        // — and the size it is created at is what tells the two arrangements
        // apart when the drive is read back later.
        assert!(copies_any(
            entries_captioned(&actions, "写入 EFI 引导文件（2011）"),
            "boot.wim"
        ));
        assert!(!copies_any(
            entries_captioned(&actions, "写入 EFI 引导文件（2023）"),
            "boot.wim"
        ));
    }

    #[test]
    fn a_shared_drive_aims_its_second_store_at_the_first_volume() {
        let actions = plan(&create_with(
            LayoutRequest::new(3, PartitionMode::Double, FsType::Fat32, "PanDaPE-USB")
                .with_disk_size(32 * 1024)
                .with_certs(CertPlan::MultiCert)
                .with_boot_plan(BootPlan::Shared),
        ))
        .unwrap();

        let (kernel, store, image, store_path) = actions
            .iter()
            .find_map(|action| match action {
                Action::RetargetStore(retarget) => Some((
                    &retarget.kernel,
                    &retarget.store,
                    &retarget.kernel_image,
                    &retarget.store_path,
                )),
                _ => None,
            })
            .expect("a shared drive has to point its second volume somewhere");

        // The kernel stays on the first volume and the store that gets
        // rewritten is the second — the order the chains were written in, which
        // is what ties `EFI2011` to the volume holding the kernel.
        assert_eq!(
            kernel,
            &Volume::Partition {
                disk: 3,
                index: 1,
                label: "EFI2011",
            }
        );
        assert_eq!(
            store,
            &Volume::Partition {
                disk: 3,
                index: 2,
                label: "EFI2023",
            }
        );

        // The two names are the ones the copies above have just written, so the
        // store can point at a kernel that is really there.
        assert_eq!(image, &payload::image_path());
        assert_eq!(store_path, &payload::store_path());

        // It runs after the copies that put the stores down, and before the
        // EFI volumes are hidden at the end of the job.
        let retarget_pos = actions
            .iter()
            .position(|action| matches!(action, Action::RetargetStore(_)))
            .unwrap();
        let last_copy = actions
            .iter()
            .rposition(|action| matches!(action, Action::Copy { .. }))
            .unwrap();
        let first_hide = actions
            .iter()
            .position(|action| action.caption() == "隐藏 EFI 分区")
            .expect("a double layout hides its EFI volume");
        assert!(last_copy < retarget_pos && retarget_pos < first_hide);
        assert_eq!(actions[retarget_pos].stage(), Stage::WriteBoot);
        assert!(matches!(
            actions.last(),
            Some(Action::Run(step)) if step.label == "移除 EFI 分区盘符"
        ));
    }

    #[test]
    fn a_drive_with_nothing_to_share_never_rewrites_a_store() {
        let without = |boot_plan, certs| {
            plan(&create_with(
                LayoutRequest::new(3, PartitionMode::Double, FsType::Fat32, "PanDaPE-USB")
                    .with_disk_size(32 * 1024)
                    .with_certs(certs)
                    .with_boot_plan(boot_plan),
            ))
            .unwrap()
        };

        let aims_at_a_store =
            |actions: &[Action]| actions.iter().any(|a| matches!(a, Action::RetargetStore(_)));

        // Every volume carries its own kernel, so every store points at the
        // volume it sits on and none of them needs aiming anywhere.
        assert!(!aims_at_a_store(&without(BootPlan::Independent, CertPlan::MultiCert)));
        // One chain means one EFI volume, so there is nothing to share with and
        // the choice means nothing.
        assert!(!aims_at_a_store(&without(BootPlan::Shared, CertPlan::DefaultPca2011)));
        // A layout whose boot files live inside the data partition has no
        // volume of its own to point at either.
        let menu = plan(&create_with(
            LayoutRequest::new(3, PartitionMode::Single, FsType::Fat32, "PanDaPE-USB")
                .with_disk_size(32 * 1024)
                .with_certs(CertPlan::MultiCert)
                .with_boot_plan(BootPlan::Shared),
        ))
        .unwrap();
        assert!(!aims_at_a_store(&menu));
    }

    #[test]
    fn an_upgrade_refreshes_a_shared_drive_back_into_its_own_shape() {
        // The refresh copies the template's store onto the second volume, and
        // that store points at the volume it sits on — the one volume on the
        // drive without a kernel. So the refresh has to aim it again, or a
        // shared drive stops booting the first time it is upgraded.
        let actions = plan(&Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Double,
            disk_index: None,
            certs: CertPlan::MultiCert,
            boot_plan: BootPlan::Shared,
            data_root: PathBuf::from(r"E:\"),
            refresh_external_config: false,
            tools: ToolPaths::bundled(),
        })))
        .unwrap();

        let (kernel, store) = actions
            .iter()
            .find_map(|action| match action {
                Action::RetargetStore(retarget) => Some((&retarget.kernel, &retarget.store)),
                _ => None,
            })
            .expect("a shared drive has to be aimed on the way back in too");
        // The drive letter is all an upgrade has, so the volumes are named by
        // their labels — the one thing on them that survives being hidden.
        assert_eq!(kernel, &Volume::Label("EFI2011"));
        assert_eq!(store, &Volume::Label("EFI2023"));
    }

    #[test]
    fn the_boot_entries_are_read_out_of_a_report_in_any_language() {
        // `bcdedit` prints localized field names, so neither the heading above
        // an entry nor the name of its identifier field is what the reader can
        // go by. These are the two shapes the same report takes.
        let chinese = "Windows 启动加载器\r\n\
             --------------------\r\n\
             标识符                  {7a1b2c3d-4e5f-6789-abcd-ef0123456789}\r\n\
             device                  ramdisk=[C:]\\efi\\boot\\boot.wim,{7619dcc8-fafe-11d9-b411-000476eba25f}\r\n\
             description             Windows PE\r\n\
             \r\n\
             Windows 启动加载器\r\n\
             --------------------\r\n\
             标识符                  {9f8e7d6c-5b4a-3210-fedc-ba9876543210}\r\n\
             device                  partition=C:\r\n";

        assert_eq!(
            boot_entries_in(chinese),
            vec![
                "{7a1b2c3d-4e5f-6789-abcd-ef0123456789}".to_string(),
                "{9f8e7d6c-5b4a-3210-fedc-ba9876543210}".to_string(),
            ]
        );

        let english = "Windows Boot Loader\r\n\
                       -------------------\r\n\
                       identifier              {7a1b2c3d-4e5f-6789-abcd-ef0123456789}\r\n\
                       device                  ramdisk=[C:]\\efi\\boot\\boot.wim,{7619dcc8-fafe-11d9-b411-000476eba25f}\r\n";
        assert_eq!(
            boot_entries_in(english),
            vec!["{7a1b2c3d-4e5f-6789-abcd-ef0123456789}".to_string()]
        );

        // The ramdisk options a `device` line names are an alias, not an entry,
        // and aiming a kernel at one would be aiming it at nothing — which is
        // why the reader stops at the first line of each block.
        assert!(!boot_entries_in(english)
            .iter()
            .any(|entry| entry.contains("7619dcc8")));

        // A store with no entry in it is one nothing can be aimed at, and that
        // has to be distinguishable from a store that could not be read.
        assert!(boot_entries_in("Windows 启动管理器\r\n--------------------\r\n").is_empty());
        assert!(boot_entries_in("").is_empty());
    }

    #[test]
    fn aiming_a_store_rewrites_both_devices_and_the_ramdisk_volume() {
        let store = PathBuf::from(r"Y:\EFI\BOOT\bcd");
        let identifier = "{7a1b2c3d-4e5f-6789-abcd-ef0123456789}".to_string();
        let commands = retarget_commands(
            Path::new("bcdedit.exe"),
            &store,
            std::slice::from_ref(&identifier),
            'Z',
            &payload::image_path(),
        );

        let lines: Vec<String> = commands.iter().map(CommandSpec::describe).collect();
        assert_eq!(lines.len(), 3, "got {lines:?}");

        // The firmware reads one of these and Windows re-reads the other; a
        // store carrying one but not the other boots once and then stops.
        for (line, field) in lines.iter().zip(["device", "osdevice"]) {
            assert!(
                line.contains(&format!(" /set {identifier} {field} ")),
                "got {line}"
            );
            assert!(
                line.contains(r"ramdisk=[Z:]\efi\boot\boot.wim"),
                "got {line}"
            );
            assert!(line.contains(r"Y:\EFI\BOOT\bcd"), "got {line}");
        }

        // The descriptor sits beside the kernel, and the store says which
        // volume to read it from one element along from the entry.
        assert!(
            lines[2].contains("/set {ramdiskoptions} ramdisksdidevice partition=Z:"),
            "got {}",
            lines[2]
        );
    }

    #[test]
    fn a_borrowed_letter_comes_from_the_back_of_the_alphabet() {
        let spare = spare_letters();
        let in_use: Vec<char> = device::enumerate()
            .into_iter()
            .map(|drive| drive.letter)
            .collect();

        // Whatever is already mounted is never offered, which is what keeps the
        // rewrite from taking a letter a drive of the user's own is using.
        assert!(
            spare
                .iter()
                .all(|letter| !in_use.iter().any(|used| used.eq_ignore_ascii_case(letter))),
            "offered a letter that is taken: {spare:?} against {in_use:?}"
        );
        // From `Z` down, so the letters a user is likeliest to have plans for
        // are the last ones touched; and never `A`, `B` or `C`.
        let highest_free = ('D'..='Z')
            .rev()
            .find(|letter| !in_use.iter().any(|used| used.eq_ignore_ascii_case(letter)));
        assert_eq!(spare.first().copied(), highest_free);
        assert!(spare.iter().all(|letter| ('D'..='Z').contains(letter)));
        assert!(spare.windows(2).all(|pair| pair[0] > pair[1]), "got {spare:?}");

        // A root gives up its letter, and that letter is what gets written into
        // the store.
        assert_eq!(root_letter(Path::new(r"Z:\")), Ok('Z'));
        assert!(root_letter(Path::new(r"\\?\Harddisk3Partition2\")).is_err());
    }

    #[test]
    fn a_partition_is_numbered_the_way_diskpart_counts_it() {
        // `diskpart` and `bcdedit` count a disk's partitions from one; the rest
        // of the program counts from zero because that is how BOOTICE addresses
        // them, and a layout's first EFI volume sits behind the data volume.
        assert_eq!(
            Volume::Partition {
                disk: 3,
                index: 1,
                label: "EFI2011",
            }
            .partition_number(),
            Some((3, 2))
        );
        // A volume nobody can place on a disk has no number to lend a letter
        // to, which is the case the lender has to fall back to a label for.
        assert_eq!(Volume::Root(PathBuf::from(r"E:\")).partition_number(), None);
        assert_eq!(Volume::Label("EFI2011").partition_number(), None);
    }

    #[test]
    fn the_single_certificate_layout_writes_only_the_chain_it_chose() {
        // The switch has to mean something: a single-chain drive must not carry
        // the other chain, and must still have exactly one EFI volume.
        for (certs, label, caption, wanted, unwanted) in [
            (
                CertPlan::DefaultPca2011,
                "EFI2011",
                "写入 EFI 引导文件（2011）",
                "2011.efi",
                "2023.efi",
            ),
            (
                CertPlan::NewCa2023,
                "EFI2023",
                "写入 EFI 引导文件（2023）",
                "2023.efi",
                "2011.efi",
            ),
        ] {
            let actions = plan(&create_with(
                LayoutRequest::new(3, PartitionMode::Double, FsType::Fat32, "PanDaPE-USB")
                    .with_disk_size(32 * 1024)
                    .with_certs(certs),
            ))
            .unwrap();

            assert_eq!(
                copy_volumes(&actions),
                vec![
                    Volume::Root(PathBuf::from(r"E:\")),
                    Volume::Partition {
                        disk: 3,
                        index: 1,
                        label,
                    },
                ],
                "{certs:?}"
            );

            let entries = entries_captioned(&actions, caption);
            assert!(copies_any(entries, wanted), "{certs:?}");
            assert!(
                !copies_any(entries, unwanted),
                "{certs:?} wrote {unwanted} even though it was not asked for"
            );
        }
    }

    #[test]
    fn an_upgrade_refreshes_the_whole_boot_tree_from_bin_boot() {
        let single = Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Single,
            disk_index: Some(3),
            certs: CertPlan::DefaultPca2011,
            boot_plan: BootPlan::Independent,
            data_root: PathBuf::from(r"E:\"),
            refresh_external_config: false,
            tools: ToolPaths::bundled(),
        }));
        let hidden = Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Double,
            disk_index: Some(3),
            certs: CertPlan::DefaultPca2011,
            boot_plan: BootPlan::Independent,
            data_root: PathBuf::from(r"E:\"),
            refresh_external_config: false,
            tools: ToolPaths::bundled(),
        }));

        let single = plan(&single).unwrap();
        let hidden = plan(&hidden).unwrap();

        // The PE files are the contents of `Bin\boot`, so an upgrade copies
        // that directory onto the data volume — the same entry list, onto the
        // same volume, as a fresh layout. Naming individual files instead is
        // what let everything beside the kernel go stale on a drive that was
        // upgraded rather than remade.
        for actions in [&single, &hidden] {
            match &actions[0] {
                Action::Copy {
                    entries, volume, ..
                } => {
                    assert_eq!(entries.len(), 1);
                    assert!(
                        entries[0].source.ends_with("boot"),
                        "got {}",
                        entries[0].source.display()
                    );
                    // An empty destination is the volume root.
                    assert!(entries[0].destination.as_os_str().is_empty());
                    assert!(entries[0].required);
                    assert_eq!(volume, &Volume::Root(PathBuf::from(r"E:\")));
                }
                other => panic!("expected a whole-tree copy, got {other:?}"),
            }
        }

        // The single-partition shape keeps its boot files inside the data
        // volume, so the data copy is the whole of what it has.
        assert_eq!(single.len(), 1);
        // A partitioned one also has EFI volumes to refresh — one per chain,
        // reached by position because a finished drive hides them after the
        // copies (the trailing `Run` steps do that hiding).
        assert_eq!(
            hidden
                .iter()
                .filter(|action| matches!(action, Action::Copy { .. }))
                .count(),
            2
        );
        assert_eq!(
            copy_volumes(&hidden),
            vec![
                Volume::Root(PathBuf::from(r"E:\")),
                Volume::Partition {
                    disk: 3,
                    index: 1,
                    label: "EFI2011",
                },
            ]
        );

        // Nothing is partitioned: an upgrade never touches the layout.
        for actions in [&single, &hidden] {
            assert!(stages(actions)
                .iter()
                .all(|stage| *stage != Stage::Partition));
        }
    }

    #[test]
    fn the_dual_boot_plan_orders_chains_copies_and_hiding() {
        for (boot_plan, second_gets_kernel) in [
            (BootPlan::Independent, true),
            (BootPlan::Shared, false),
        ] {
            let layout = LayoutRequest::new(
                3,
                PartitionMode::Double,
                FsType::ExFat,
                "PanDaPE-USB",
            )
            .with_disk_size(32 * 1024)
            .with_engine(crate::model::Engine::Diskoa)
            .with_certs(CertPlan::MultiCert)
            .with_boot_plan(boot_plan);
            let actions = plan(&create_with(layout)).unwrap();

            // `clean` is immediately followed by MBR initialisation so a
            // previously-GPT stick cannot keep a GPT header.
            match &actions[1] {
                Action::Run(step) => assert_eq!(
                    step.command
                        .arguments
                        .iter()
                        .map(|arg| arg.to_string_lossy().into_owned())
                        .collect::<Vec<_>>(),
                    vec!["create".to_string(), "3".to_string(), "mbr".to_string()]
                ),
                other => panic!("expected create mbr command, got {other:?}"),
            }

            // 2011 chain first, 2023 second, in slots 2 and 3 behind data.
            assert_eq!(
                copy_volumes(&actions),
                vec![
                    Volume::Root(PathBuf::from(r"E:\")),
                    Volume::Partition {
                        disk: 3,
                        index: 1,
                        label: "EFI2011",
                    },
                    Volume::Partition {
                        disk: 3,
                        index: 2,
                        label: "EFI2023",
                    },
                ]
            );
            assert!(copies_any(
                entries_captioned(&actions, "写入 EFI 引导文件（2011）"),
                "boot.wim"
            ));
            assert_eq!(
                copies_any(
                    entries_captioned(&actions, "写入 EFI 引导文件（2023）"),
                    "boot.wim"
                ),
                second_gets_kernel
            );

            // Hiding runs strictly after every copy, icon and store retarget.
            let last_write = actions
                .iter()
                .rposition(|action| matches!(
                    action,
                    Action::Copy { .. }
                        | Action::Autorun { .. }
                        | Action::RetargetStore(_)
                ))
                .unwrap();
            let first_hide = actions
                .iter()
                .position(|action| action.caption() == "隐藏 EFI 分区")
                .unwrap();
            assert!(last_write < first_hide);
        }
    }

    #[test]
    fn an_upgrade_can_refresh_the_external_configuration() {
        let make = |refresh_external_config| {
            Request::Upgrade(Box::new(Upgrade {
                layout: PartitionMode::Double,
                disk_index: None,
                certs: CertPlan::DefaultPca2011,
                boot_plan: BootPlan::Independent,
                data_root: PathBuf::from(r"E:\"),
                refresh_external_config,
                tools: ToolPaths::bundled(),
            }))
        };

        assert_eq!(
            plan(&make(true)).unwrap().len(),
            plan(&make(false)).unwrap().len() + 1
        );
        assert!(captions(&plan(&make(true)).unwrap())
            .iter()
            .any(|caption| caption == "更新外部配置"));
    }

    #[test]
    fn an_upgrade_without_the_device_in_the_list_falls_back_to_the_label() {
        // An upgrade runs off the recorded drive letter, so the physical disk
        // may not be known. The label still finds the volume on any drive
        // Windows has mounted, which is the best that can be done — and is
        // exactly what the writer's own tools fall back to.
        let actions = plan(&Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Double,
            disk_index: None,
            certs: CertPlan::MultiCert,
            boot_plan: BootPlan::Shared,
            data_root: PathBuf::from(r"E:\"),
            refresh_external_config: false,
            tools: ToolPaths::bundled(),
        })))
        .unwrap();

        assert_eq!(
            copy_volumes(&actions),
            vec![
                Volume::Root(PathBuf::from(r"E:\")),
                Volume::Label("EFI2011"),
                Volume::Label("EFI2023"),
            ]
        );
        // The drive shares one kernel, so the refresh does too.
        assert!(copies_any(
            entries_captioned(&actions, "更新 EFI 引导文件（2011）"),
            "boot.wim"
        ));
        assert!(!copies_any(
            entries_captioned(&actions, "更新 EFI 引导文件（2023）"),
            "boot.wim"
        ));
    }

    #[test]
    fn only_the_actions_with_a_source_that_may_be_absent_are_optional() {
        let actions = plan(&create_request(PartitionMode::Double)).unwrap();
        // A fresh layout has nothing optional: every entry must be there.
        assert!(actions.iter().all(|action| !matches!(
            action,
            Action::Replace { optional: true, .. }
        )));

        let upgrade = plan(&Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Single,
            disk_index: Some(3),
            certs: CertPlan::DefaultPca2011,
            boot_plan: BootPlan::Independent,
            data_root: PathBuf::from(r"E:\"),
            refresh_external_config: true,
            tools: ToolPaths::bundled(),
        })))
        .unwrap();
        let optional: Vec<bool> = upgrade
            .iter()
            .filter_map(|action| match action {
                Action::Copy { caption, entries, .. } if *caption == "更新外部配置" => {
                    Some(entries.iter().all(|entry| !entry.required))
                }
                _ => None,
            })
            .collect();
        // The external `PanDaPE` bundle is the only thing an upgrade may skip
        // when it is absent; the boot tree is always required.
        assert_eq!(optional, vec![true]);
    }

    #[test]
    fn a_best_effort_step_is_allowed_to_fail() {
        // The step this exists for takes the drive letter off an EFI volume,
        // and a volume Windows never mounted has none to take. The drive is
        // finished either way, so a failure there is stepped over rather than
        // shown as the reason a complete drive "failed".
        let failing = || {
            Step::new(
                Stage::WriteBoot,
                "移除 EFI 分区盘符",
                CommandSpec::new("cmd.exe").args(["/c", "exit 3"]),
            )
        };
        assert!(run_step(&failing(), JobKind::Create).is_err());
        assert!(run_step(&failing().best_effort(), JobKind::Create).is_ok());
    }

    #[test]
    fn a_repair_only_rewrites_the_boot_files() {
        let actions = plan(&Request::Repair(Box::new(Repair {
            data_root: PathBuf::from(r"E:\"),
        })))
        .unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(stages(&actions), vec![Stage::CopyFiles]);
        assert_eq!(captions(&actions), vec!["重写引导文件".to_string()]);
    }

    #[test]
    fn restoring_leaves_one_ordinary_volume() {
        let actions = plan(&Request::Restore(Box::new(Restore {
            disk_index: 1,
            label: "BACKUP".to_string(),
            fs: FsType::Ntfs,
            tools: ToolPaths::bundled(),
        })))
        .unwrap();

        assert_eq!(actions.len(), 1, "restoring is a single diskpart script");
        assert_eq!(stages(&actions), vec![Stage::Cleanup]);
        match &actions[0] {
            Action::Run(step) => {
                let script = step.command.stdin.as_deref().unwrap();
                assert!(script.contains("select disk 1"), "got {script}");
                assert!(script.contains("clean"), "got {script}");
                assert!(script.contains(r#"format fs=ntfs label="BACKUP""#));
            }
            other => panic!("expected a command, got {other:?}"),
        }
    }

    #[test]
    fn a_ventoy_update_is_a_single_action_that_drives_itself() {
        let request = Request::Ventoy(Box::new(VentoyRequest::new(
            ventoy::Action::Upgrade,
            Target::DriveLetter('E'),
        )));
        let actions = plan(&request).unwrap();
        assert_eq!(actions.len(), 1);
        assert!(matches!(actions[0], Action::Ventoy(_)));
        assert_eq!(actions[0].caption(), "正在更新 Ventoy 组件");
    }

    #[test]
    fn an_iso_is_refused_before_a_single_byte_is_staged() {
        // Planning is total: it either lays out the whole run or refuses. Packing
        // needs the bundled boot images, and a test machine has none, so the
        // refusal lands while planning — before the staging copy has written
        // anything. That is the whole point of planning first: a missing
        // oscdimg is not discovered after several hundred megabytes have been
        // staged and then thrown away again.
        let stage = sandbox("iso-stage");
        let mut request = IsoRequest::new(&stage, stage.join("out.iso"), "PanDaPE-ISO");
        request.write_checksum = true;

        match plan(&Request::BuildIso(Box::new(request.clone()))) {
            Err(failure) => {
                assert_eq!(failure.code(), "PD-3002");
                let detail = failure.context.detail.unwrap_or_default();
                assert!(
                    detail.contains("etfsboot.com"),
                    "the failure has to name the file that is missing, got {detail}"
                );
            }
            Ok(actions) => panic!("expected the missing boot image to be noticed: {actions:?}"),
        }

        assert!(
            !request.output_path.exists(),
            "planning must never produce an image"
        );
        let _ = std_fs::remove_dir_all(&stage);
    }

    #[test]
    fn the_image_root_carries_the_icon_the_request_asked_for() {
        let stage = sandbox("iso-icon");
        let accent = IconTint::for_hue(180.0);
        let request =
            IsoRequest::new(&stage, stage.join("out.iso"), "PanDaPE-ISO").with_icon(accent);

        // The staging steps are what a test can hold still: packing an image
        // needs `oscdimg` and the boot files, and neither is here.
        let actions = plan_staging(&request);
        let tint = actions
            .iter()
            .find_map(|action| match action {
                Action::Autorun { tint, .. } => Some(*tint),
                _ => None,
            })
            .expect("an image gets a drive picture");
        assert_eq!(tint, accent);
        assert_ne!(tint, IconTint::default(), "the hue has to survive the plan");

        // The staging directory *is* the image root, and it is the only place
        // `oscdimg` looks.
        let roots = actions
            .iter()
            .filter_map(|action| match action {
                Action::Autorun { volume, .. } => Some(volume.clone()),
                _ => None,
            })
            .collect::<Vec<Volume>>();
        assert_eq!(roots, vec![Volume::Root(stage.clone())]);

        // The icon is drawn after the payload, so a re-run cannot pack whatever
        // the previous accent left in the staging directory.
        let order = captions(&actions);
        assert_eq!(
            order,
            vec!["准备镜像文件".to_string(), "绘制启动图标".to_string()]
        );

        let _ = std_fs::remove_dir_all(&stage);
    }

    #[test]
    fn the_autorun_picture_reaches_the_root_of_the_volume() {
        // A plan that names the picture is only half of it: this runs the action
        // and looks at what landed on disk. `Volume::Root` resolves to the
        // directory itself, so a temporary one stands in for a mounted drive and
        // the write can be checked without one.
        let stage = sandbox("autorun-write");
        let accent = IconTint::for_hue(210.0);
        let action = Action::Autorun {
            caption: "绘制启动图标",
            volume: Volume::Root(stage.clone()),
            tint: accent,
        };

        // The action raises no interim line of its own — painting the seven
        // sizes and writing them both finish before one could be read — so the
        // reporter should stay untouched apart from the caption the runner shows.
        let mut lines: Vec<String> = Vec::new();
        let mut report = |progress: Progress| lines.push(progress.caption.clone());
        run_action(&action, JobKind::BuildIso, 0.0, 1.0, &mut report).unwrap();
        assert!(lines.is_empty(), "unexpected interim progress: {lines:?}");

        let path = stage.join(icon::AUTORUN);
        assert!(path.is_file(), "nothing was written to {}", path.display());
        // Byte for byte what the painter returns: a file that merely resembles
        // the accent is a colour bug that would only show on someone's drive.
        assert_eq!(std_fs::read(&path).unwrap(), icon::ico(accent));
        assert_ne!(
            std_fs::read(&path).unwrap(),
            icon::ico(IconTint::default()),
            "the hue has to survive the trip to disk"
        );

        let _ = std_fs::remove_dir_all(&stage);
    }

    #[test]
    fn the_checksum_side_car_follows_the_choice_on_the_iso_page() {
        let stage = sandbox("iso-nodigest");
        let mut request = IsoRequest::new(&stage, stage.join("out.iso"), "PanDaPE-ISO");

        request.write_checksum = false;
        assert!(
            digest_for(&request).is_none(),
            "no side-car was asked for, so the packer runs alone"
        );

        request.write_checksum = true;
        request.checksum = ChecksumAlgorithm::Md5;
        let digest = digest_for(&request).expect("the side-car travels with the packer");
        assert_eq!(digest.checksum_path(), stage.join("out.iso.md5"));
        assert_eq!(digest.output_path, request.output_path);

        let _ = std_fs::remove_dir_all(&stage);
    }

    #[test]
    fn every_code_the_engine_can_raise_exists_in_the_catalogue() {
        let jobs = [
            JobKind::Create,
            JobKind::Upgrade,
            JobKind::Repair,
            JobKind::VentoyUpdate,
            JobKind::Restore,
            JobKind::BuildIso,
            JobKind::LocalInstall,
            JobKind::LocalUninstall,
        ];
        let stages = [
            Stage::Probe,
            Stage::Elevation,
            Stage::Preflight,
            Stage::Partition,
            Stage::Format,
            Stage::WriteBoot,
            Stage::CopyFiles,
            Stage::Cleanup,
            Stage::BuildImage,
            Stage::Verify,
            Stage::RegisterBoot,
            Stage::External,
        ];
        for job in jobs {
            for stage in stages {
                let code = code_for(job, stage);
                assert!(
                    CATALOGUE.iter().any(|entry| entry.code == code),
                    "{job} at {stage:?} maps to {code}, which is not in the catalogue"
                );
            }
        }
    }

    #[test]
    fn the_error_code_follows_the_stage_that_failed() {
        // The same command failing during a fresh layout and during an upgrade
        // is not the same problem for the user.
        assert_eq!(code_for(JobKind::Create, Stage::Partition), "PD-1005");
        assert_eq!(code_for(JobKind::Create, Stage::Format), "PD-1006");
        assert_eq!(code_for(JobKind::Create, Stage::WriteBoot), "PD-1007");
        assert_eq!(code_for(JobKind::Upgrade, Stage::WriteBoot), "PD-2002");
        assert_eq!(code_for(JobKind::BuildIso, Stage::BuildImage), "PD-3002");
        assert_eq!(code_for(JobKind::BuildIso, Stage::Verify), "PD-3003");
        assert_eq!(code_for(JobKind::LocalInstall, Stage::RegisterBoot), "PD-5001");
    }

    #[test]
    fn a_job_whose_device_is_missing_is_refused_before_planning() {
        let preferences = Preferences::default();
        let state = AppState::default();
        let inputs = Inputs {
            preferences: &preferences,
            state: &state,
            device: None,
        };

        for kind in [
            JobKind::Create,
            JobKind::Repair,
            JobKind::Restore,
            JobKind::VentoyUpdate,
        ] {
            let error = build(kind, &inputs).unwrap_err();
            assert_eq!(error.code(), "PD-1001", "{kind} should ask for a device");
            assert!(requires_device(kind));
        }

        // An upgrade is refused for a different reason: there is nothing on the
        // drive to upgrade.
        let error = build(JobKind::Upgrade, &inputs).unwrap_err();
        assert_eq!(error.code(), "PD-2001");
        assert!(!requires_device(JobKind::Upgrade));
    }

    #[test]
    fn building_a_fresh_layout_reads_the_form_and_never_the_catalogue_defaults() {
        let mut preferences = Preferences {
            partition_mode: PartitionMode::Triple,
            cert_plan: CertPlan::MultiCert,
            boot_type: BootType::UsbZip,
            usb_label: "我的盘".to_string(),
            ..Preferences::default()
        };
        preferences.set_fs_type(FsType::Ntfs);
        let state = AppState::default();
        let stick = device(2, 'F', r"F:\");

        let request = build(
            JobKind::Create,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: Some(&stick),
            },
        )
        .unwrap();

        match request {
            Request::Create(create) => {
                assert_eq!(create.layout.disk_index, 2, "the physical disk, not the letter");
                assert_eq!(create.layout.mode, PartitionMode::Triple);
                assert_eq!(create.layout.data_label, "我的盘");
                assert_eq!(create.layout.fs, FsType::Ntfs);
                assert_eq!(create.layout.boot_type, BootType::UsbZip);
                assert_eq!(create.layout.certs, CertPlan::MultiCert);
                assert_eq!(
                    create.layout.disk_size_mib,
                    32 * 1024,
                    "the payload engines divide the disk up by its own size"
                );
                assert!(
                    create.layout.engine.supports(PartitionMode::Triple),
                    "the engine the form resolved must be able to build the layout it chose"
                );
                assert_eq!(create.data_root, PathBuf::from(r"F:\"));
            }
            other => panic!("expected a create request, got {other:?}"),
        }
    }

    #[test]
    fn building_an_upgrade_uses_the_layout_already_on_the_drive() {
        let preferences = Preferences {
            partition_mode: PartitionMode::Single,
            ..Preferences::default()
        };
        let state = AppState {
            prepared: true,
            prepared_mode: Some(PartitionMode::Double),
            prepared_target: "G:".to_string(),
            ..AppState::default()
        };

        // No device in the list: the recorded letter has to carry it.
        let request = build(
            JobKind::Upgrade,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: None,
            },
        )
        .unwrap();

        match request {
            Request::Upgrade(upgrade) => {
                assert_eq!(
                    upgrade.layout,
                    PartitionMode::Double,
                    "the drive decides where the kernel is, not the form"
                );
                assert_eq!(upgrade.data_root, PathBuf::from(r"G:\"));
            }
            other => panic!("expected an upgrade request, got {other:?}"),
        }
    }

    #[test]
    fn building_a_restore_keeps_the_volume_files_are_kept_on() {
        let preferences = Preferences {
            usb_label: "BACKUP".to_string(),
            ..Preferences::default()
        };
        let state = AppState::default();
        let stick = device(1, 'H', r"H:\");

        let request = build(
            JobKind::Restore,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: Some(&stick),
            },
        )
        .unwrap();

        match request {
            Request::Restore(restore) => {
                assert_eq!(restore.disk_index, 1);
                assert_eq!(restore.label, "BACKUP");
            }
            other => panic!("expected a restore request, got {other:?}"),
        }
    }

    #[test]
    fn simulating_is_not_the_engines_business() {
        let preferences = Preferences::default();
        let state = AppState::default();
        let error = build(
            JobKind::Simulate,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: None,
            },
        )
        .unwrap_err();
        assert_eq!(error.code(), "PD-1001");
    }

    #[test]
    fn an_empty_output_path_is_refused_for_an_iso() {
        let mut preferences = Preferences {
            iso_output: "   ".to_string(),
            ..Preferences::default()
        };
        let state = AppState::default();
        let error = build(
            JobKind::BuildIso,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: None,
            },
        )
        .unwrap_err();
        assert_eq!(error.code(), "PD-3001");

        // A path inside the sandbox rather than the design's `D:\输出`: the
        // request builder now makes the folder above the image, so a real path
        // here would leave a directory behind on whichever machine runs the
        // tests.
        let output = sandbox("iso-output").join("x.iso");
        preferences.iso_output = output.display().to_string();
        let request = build(
            JobKind::BuildIso,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: None,
            },
        )
        .unwrap();
        match request {
            Request::BuildIso(iso) => {
                assert_eq!(iso.output_path, output);
                assert_eq!(iso.volume_label, preferences.iso_label);
                assert_eq!(iso.source_dir, staging_directory());
            }
            other => panic!("expected an image request, got {other:?}"),
        }
    }

    #[test]
    fn the_folder_the_image_lands_in_is_created_before_anything_is_staged() {
        // The dated default is `D:\输出\PanDaPE-ISO-<date>.iso`, and a machine
        // that has never built an image does not have that folder. Nothing else
        // creates it — `oscdimg` writes one file and makes no directory — so
        // leaving it to the packer failed every first run with "输出路径不可写"
        // against a path the application itself had filled in.
        let root = sandbox("iso-output-missing");
        let output = root.join("一层").join("二层").join("PanDaPE-ISO.iso");
        assert!(!output.parent().unwrap().exists());

        let preferences = Preferences {
            iso_output: output.display().to_string(),
            ..Preferences::default()
        };
        let state = AppState::default();
        build(
            JobKind::BuildIso,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: None,
            },
        )
        .unwrap();

        assert!(output.parent().unwrap().is_dir(), "{}", output.display());
    }

    #[test]
    fn the_staging_tree_exists_before_the_image_is_planned() {
        // `iso::build` refuses a request whose source directory is not there,
        // and that directory is exactly what the plan being compiled fills. The
        // order used to be the wrong way round, so on a machine that had never
        // built an image the job failed its own preflight against its own
        // scratch folder — PD-3001 about the *output* path, because that is the
        // path the failure screen shows, while the folder it actually objected
        // to was this one.
        //
        // The staging tree is derived from the executable's `data` directory,
        // which `store_dir()` already creates while it resolves, so running
        // this leaves one more directory beside it under `target`.
        let preferences = Preferences {
            iso_output: sandbox("iso-staging-output").join("x.iso").display().to_string(),
            ..Preferences::default()
        };
        let state = AppState::default();
        let request = build(
            JobKind::BuildIso,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: None,
            },
        )
        .unwrap();

        let staging = staging_directory();
        match request {
            Request::BuildIso(iso) => assert_eq!(iso.source_dir, staging),
            other => panic!("expected an image request, got {other:?}"),
        }
        assert!(staging.is_dir(), "{}", staging.display());
    }

    #[test]
    fn a_folder_that_cannot_be_created_is_an_output_location_failure() {
        // A file standing where the folder should be is the one case preflight
        // cannot repair, and it has to reach the user as PD-3001 — the same
        // thing every other unusable output location reports — rather than as
        // whatever `oscdimg` says about it.
        let root = sandbox("iso-output-blocked");
        let blocker = root.join("blocked");
        std_fs::write(&blocker, b"not a folder").unwrap();

        let preferences = Preferences {
            iso_output: blocker.join("x.iso").display().to_string(),
            ..Preferences::default()
        };
        let state = AppState::default();
        let error = build(
            JobKind::BuildIso,
            &Inputs {
                preferences: &preferences,
                state: &state,
                device: None,
            },
        )
        .unwrap_err();

        assert_eq!(error.code(), "PD-3001");
        let detail = error.context.detail.unwrap_or_default();
        assert!(detail.contains("无法创建输出目录"), "got {detail:?}");
        assert!(detail.contains("blocked"), "got {detail:?}");
    }

    #[test]
    fn the_local_mode_request_carries_the_bundled_kernel() {
        let preferences = Preferences {
            local_menu_name: "维护系统".to_string(),
            local_wait_seconds: 9,
            ..Preferences::default()
        };
        let state = AppState::default();

        for kind in [
            JobKind::LocalInstall,
            JobKind::LocalUninstall,
            JobKind::LocalUpgrade,
            JobKind::LocalReboot,
        ] {
            let request = build(
                kind,
                &Inputs {
                    preferences: &preferences,
                    state: &state,
                    device: None,
                },
            )
            .unwrap();
            assert_eq!(request.job(), kind);
            let inner = match &request {
                Request::LocalInstall(local)
                | Request::LocalUninstall(local)
                | Request::LocalUpgrade(local)
                | Request::LocalReboot(local) => local,
                other => panic!("expected a local-mode request, got {other:?}"),
            };
            assert_eq!(inner.menu_name, "维护系统");
            assert_eq!(inner.wait_seconds, 9);
            assert_eq!(inner.source_wim, paths::boot_wim());
            assert!(inner.install_directory.is_absolute());
        }
    }

    #[test]
    fn every_local_job_plans_to_its_own_action() {
        for (kind, expected) in [
            (JobKind::LocalInstall, "install"),
            (JobKind::LocalUninstall, "uninstall"),
            (JobKind::LocalUpgrade, "upgrade"),
            (JobKind::LocalReboot, "reboot"),
        ] {
            let request = build(
                kind,
                &Inputs {
                    preferences: &Preferences::default(),
                    state: &AppState::default(),
                    device: None,
                },
            )
            .unwrap();

            let actions = plan(&request).unwrap();
            assert_eq!(actions.len(), 1, "{kind} should be one action");
            let seen = match &actions[0] {
                Action::LocalInstall(_) => "install",
                Action::LocalUninstall(_) => "uninstall",
                Action::LocalUpgrade(_) => "upgrade",
                Action::LocalReboot(_) => "reboot",
                other => panic!("expected a local action, got {other:?}"),
            };
            assert_eq!(seen, expected);
            // Four operations sharing one caption would read as one operation.
            assert!(!actions[0].caption().is_empty());
        }
    }

    #[test]
    fn a_missing_payload_is_noticed_before_a_drive_is_touched() {
        // The test machine has no `Bin` folder next to the executable, which is
        // exactly the situation this guard exists for.
        let request = create_request(PartitionMode::Double);
        assert!(missing_payload(&request).is_some());

        // Restoring writes no bundled file at all, so it is always allowed.
        let restore = Request::Restore(Box::new(Restore {
            disk_index: 0,
            label: "X".to_string(),
            fs: FsType::Fat32,
            tools: ToolPaths::bundled(),
        }));
        assert!(missing_payload(&restore).is_none());
    }

    #[test]
    fn the_output_folder_is_what_the_completion_screen_reveals() {
        let request = Request::BuildIso(Box::new(IsoRequest::new(
            r"C:\stage",
            r"D:\输出\x.iso",
            "PanDaPE-ISO",
        )));
        assert_eq!(
            reveal_target(&request),
            Some(PathBuf::from(r"D:\输出\x.iso"))
        );
        assert_eq!(parent_of(Path::new(r"D:\输出\x.iso")), PathBuf::from(r"D:\输出"));
        // A bare file name has no parent, and the folder to open is the
        // current one.
        assert_eq!(parent_of(Path::new("x.iso")), PathBuf::from("."));
    }

    #[test]
    fn a_volume_is_resolved_by_its_label_and_says_so_when_it_is_missing() {
        // Nothing on this machine is labelled this, so the failure is the one
        // the user would see if `diskpart` had quietly created nothing.
        let error = Volume::Label("__PANDAPE_NO_SUCH_VOLUME__")
            .resolve()
            .unwrap_err();
        assert_eq!(error.code(), "PD-1005");
        assert!(error
            .context
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("__PANDAPE_NO_SUCH_VOLUME__"));

        // A root is already known and needs no lookup.
        assert_eq!(
            Volume::Root(PathBuf::from(r"E:\")).resolve().unwrap(),
            PathBuf::from(r"E:\")
        );
    }

    #[test]
    fn executing_a_job_reports_every_phase_in_order() {
        // Nothing here may be allowed to reach a real tool: a restore would
        // hand `diskpart` a `clean` on a physical disk, and a test must never
        // be able to wipe the machine it runs on. The Ventoy path is used
        // instead because it refuses before launching anything when the
        // bundled `Ventoy2Disk.exe` is absent, which it always is here.
        let request = Request::Ventoy(Box::new(VentoyRequest::new(
            ventoy::Action::Upgrade,
            Target::DriveLetter('E'),
        )));

        let mut seen: Vec<f32> = Vec::new();
        let mut captions: Vec<String> = Vec::new();
        let outcome = execute(&request, &mut |progress| {
            seen.push(progress.percent);
            captions.push(progress.caption);
        });

        let error = outcome.expect_err("the bundled Ventoy is not present to run");
        assert_eq!(error.code(), "PD-1007");
        assert!(!seen.is_empty(), "the caption is shown before the command");
        assert!(
            seen.windows(2).all(|pair| pair[0] <= pair[1]),
            "progress must never go backwards: {seen:?}"
        );
        assert!(seen.iter().all(|value| (0.0..=1.0).contains(value)));
        assert_eq!(captions[0], "正在更新 Ventoy 组件");
    }

    #[test]
    fn a_job_with_nothing_to_do_still_reports_completion() {
        let request = Request::Repair(Box::new(Repair {
            data_root: sandbox("repair"),
        }));
        let mut last = Progress::new("", 0.0);
        // The payload is absent, so this fails — after reporting the copy.
        let outcome = execute(&request, &mut |progress| last = progress);
        assert!(outcome.is_err());
        assert_eq!(last.caption, "重写引导文件");
        assert_eq!(last.percent, 0.0);
        let _ = std_fs::remove_dir_all(match &request {
            Request::Repair(repair) => repair.data_root.clone(),
            _ => unreachable!(),
        });
    }
}
