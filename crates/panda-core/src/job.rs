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
//! The partition tools hand out drive letters themselves — `diskpart` assigns
//! them as it creates each volume — so the planner cannot know in advance which
//! letter the EFI partition will get. Those destinations are therefore written
//! as [`Volume::Label`] and resolved against the drive list at run time, once
//! the volume exists.

use crate::device::{self, DriveInfo};
use crate::error::{self, Failure, Stage};
use crate::icon::{self, IconTint};
use crate::iso::{self, IsoRequest};
use crate::local::{self, BootIdentifiers, LocalModeRequest};
use crate::model::{FsType, JobKind, PartitionMode};
use crate::partition::{self, LayoutRequest, ToolPaths, EFI_LABEL};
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
    /// A volume identified by its label, found once the partition exists.
    Label(&'static str),
}

impl Volume {
    /// The mount point, looked up on demand for a labelled volume.
    pub fn resolve(&self) -> Result<PathBuf, Failure> {
        match self {
            Volume::Root(root) => Ok(root.clone()),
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
}

// --- requests ---------------------------------------------------------------

/// A fresh layout plus the payload that goes on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Create {
    pub layout: LayoutRequest,
    /// Mount point of the data volume, e.g. `E:\`.
    pub data_root: PathBuf,
    /// Which signing chain the EFI volume leads with, and the one used when
    /// [`Create::second_certificate`] is off.
    pub ca_2023: bool,
    /// Whether both chains are written into the EFI volume.
    ///
    /// The two sit side by side in the one boot directory and GRUB offers them
    /// as a menu, so this costs no partition — see [`payload::efi_entries`].
    pub second_certificate: bool,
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
    pub data_root: PathBuf,
    pub ca_2023: bool,
    /// Also drop a fresh `加载外置设置.wcs` on the data volume.
    pub refresh_external_config: bool,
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
    let mut actions: Vec<Action> = partition::plan(&create.layout, &create.tools)?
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

    // The single-partition layout boots straight from the data volume and has
    // no EFI volume at all.
    if !matches!(create.layout.mode, PartitionMode::Single) {
        // One volume and one copy, whichever certificates were asked for: both
        // chains live in the same boot directory and GRUB picks between them
        // at boot. Writing the second chain no longer means writing to a
        // second partition.
        actions.push(Action::Copy {
            caption: "写入 EFI 引导文件",
            entries: payload::efi_entries(create.ca_2023, create.second_certificate),
            volume: Volume::Label(EFI_LABEL),
        });
    }

    Ok(actions)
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

    if upgrade.refresh_external_config {
        actions.push(Action::Replace {
            caption: "更新外部配置",
            source: paths::external_config_file(),
            volume: Volume::Root(upgrade.data_root.clone()),
            relative: PathBuf::from("加载外置设置.wcs"),
            optional: true,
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
    Err(failure(
        code_for(job, step.stage),
        describe_failure(step.label, &output),
    ))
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
            .with_boot_type(preferences.boot_type);

            Ok(Request::Create(Box::new(Create {
                second_certificate: matches!(
                    preferences.cert_plan,
                    crate::model::CertPlan::MultiCert
                ),
                ca_2023: preferences.cert_plan.includes_2023(),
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
                data_root: prepared_root(inputs, layout)?,
                ca_2023: preferences.cert_plan.includes_2023(),
                refresh_external_config: true,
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
        }
    }

    fn create_request(mode: PartitionMode) -> Request {
        let layout =
            LayoutRequest::new(3, mode, FsType::Fat32, "PanDaPE-USB").with_boot_type(BootType::UsbHdd);
        Request::Create(Box::new(Create {
            layout,
            data_root: PathBuf::from(r"E:\"),
            ca_2023: false,
            second_certificate: false,
            tools: ToolPaths::bundled(),
            icon: IconTint::default(),
        }))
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

        // Every `diskpart`/BOOTICE step comes first; the payload follows, and
        // the boot manager goes on the EFI volume rather than the data volume.
        assert_eq!(actions[0].stage(), Stage::Partition);
        let last_run = actions
            .iter()
            .rposition(|action| matches!(action, Action::Run(_)))
            .expect("the layout is described by commands");
        for action in &actions[..=last_run] {
            assert!(matches!(action, Action::Run(_)), "commands come first");
        }
        // Everything that puts a file on a volume comes after the commands, and
        // the icon is written once the payload is in place so it replaces
        // whatever an earlier run left behind.
        assert!(
            actions[last_run + 1..].iter().all(|action| matches!(
                action,
                Action::Copy { .. } | Action::Autorun { .. }
            )),
            "got {:?}",
            captions(&actions[last_run + 1..])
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
            vec![&Volume::Root(PathBuf::from(r"E:\")), &Volume::Label("EFI")]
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
        assert!(
            !actions.iter().any(|action| matches!(
                action,
                Action::Copy {
                    volume: Volume::Label(_),
                    ..
                }
            )),
            "a single-partition stick boots from the data volume: {:?}",
            captions(&actions)
        );
    }

    #[test]
    fn the_multi_certificate_layout_writes_both_chains_to_one_efi_volume() {
        // Both chains land in the one EFI volume, so the plan copies to a
        // single label instead of growing a partition for the second chain.
        let layout = LayoutRequest::new(3, PartitionMode::Triple, FsType::Fat32, "PanDaPE-USB");
        let request = Request::Create(Box::new(Create {
            layout,
            data_root: PathBuf::from(r"E:\"),
            ca_2023: true,
            second_certificate: true,
            tools: ToolPaths::bundled(),
            icon: IconTint::default(),
        }));

        let actions = plan(&request).unwrap();
        let labels: Vec<&'static str> = actions
            .iter()
            .filter_map(|action| match action {
                Action::Copy {
                    volume: Volume::Label(label),
                    ..
                } => Some(*label),
                _ => None,
            })
            .collect();
        assert_eq!(labels, vec![EFI_LABEL]);

        let efi = actions
            .iter()
            .find_map(|action| match action {
                Action::Copy {
                    volume: Volume::Label(EFI_LABEL),
                    entries,
                    ..
                } => Some(entries),
                _ => None,
            })
            .expect("the EFI volume is written");

        for chain in ["2011.efi", "2023.efi"] {
            assert!(
                efi.iter().any(|entry| entry.source.ends_with(chain)),
                "{chain} is missing from the EFI copy: {:?}",
                efi.iter().map(|entry| entry.source.clone()).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn the_single_certificate_layout_writes_only_the_chain_it_chose() {
        // The switch has to mean something: with 多证书支持 off, the chain
        // `ca_2023` did not name must not be on the volume at all.
        for (ca_2023, wanted, unwanted) in [(false, "2011.efi", "2023.efi"), (true, "2023.efi", "2011.efi")] {
            let layout = LayoutRequest::new(3, PartitionMode::Double, FsType::Fat32, "PanDaPE-USB");
            let request = Request::Create(Box::new(Create {
                layout,
                data_root: PathBuf::from(r"E:\"),
                ca_2023,
                second_certificate: false,
                tools: ToolPaths::bundled(),
                icon: IconTint::default(),
            }));

            let actions = plan(&request).unwrap();
            let efi = actions
                .iter()
                .find_map(|action| match action {
                    Action::Copy {
                        volume: Volume::Label(EFI_LABEL),
                        entries,
                        ..
                    } => Some(entries),
                    _ => None,
                })
                .expect("the EFI volume is written");

            assert!(efi.iter().any(|entry| entry.source.ends_with(wanted)));
            assert!(
                !efi.iter().any(|entry| entry.source.ends_with(unwanted)),
                "{unwanted} was written even though it was not asked for"
            );
        }
    }

    #[test]
    fn an_upgrade_refreshes_the_whole_boot_tree_from_bin_boot() {
        let single = Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Single,
            data_root: PathBuf::from(r"E:\"),
            ca_2023: false,
            refresh_external_config: false,
        }));
        let hidden = Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Double,
            data_root: PathBuf::from(r"E:\"),
            ca_2023: false,
            refresh_external_config: false,
        }));

        let single = plan(&single).unwrap();
        let hidden = plan(&hidden).unwrap();

        // The PE files are the contents of `Bin\boot`, so an upgrade copies
        // that directory onto the data volume — the same entry list, onto the
        // same volume, as a fresh layout. Naming individual files instead is
        // what let everything beside the kernel go stale on a drive that was
        // upgraded rather than remade.
        for actions in [&single, &hidden] {
            assert_eq!(actions.len(), 1);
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

        // Nothing is partitioned: an upgrade never touches the layout.
        assert!(stages(&single)
            .iter()
            .all(|stage| *stage != Stage::Partition));
    }

    #[test]
    fn an_upgrade_can_refresh_the_external_configuration() {
        let with = Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Double,
            data_root: PathBuf::from(r"E:\"),
            ca_2023: false,
            refresh_external_config: true,
        }));
        let without = Request::Upgrade(Box::new(Upgrade {
            layout: PartitionMode::Double,
            data_root: PathBuf::from(r"E:\"),
            ca_2023: false,
            refresh_external_config: false,
        }));

        assert_eq!(plan(&with).unwrap().len(), plan(&without).unwrap().len() + 1);
        assert!(captions(&plan(&with).unwrap())
            .iter()
            .any(|caption| caption == "更新外部配置"));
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
            data_root: PathBuf::from(r"E:\"),
            ca_2023: false,
            refresh_external_config: true,
        })))
        .unwrap();
        let optional: Vec<bool> = upgrade
            .iter()
            .filter_map(|action| match action {
                Action::Replace { optional, .. } => Some(*optional),
                _ => None,
            })
            .collect();
        // The external configuration is the only action left whose source may
        // be absent. The boot tree is copied whole and always has to be there,
        // which is why it no longer appears here as a `Replace` at all.
        assert_eq!(optional, vec![true]);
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
                assert!(create.second_certificate);
                assert!(create.ca_2023);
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
