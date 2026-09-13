//! Booting the prepared drive in QEMU so the user can see it work.
//!
//! Two details matter more than the argument list:
//!
//! * `-snapshot` is not optional. Without it QEMU would write to the physical
//!   drive it was handed — a simulation must never be able to damage the media
//!   it is simulating.
//! * the disk is addressed as `\\.\PhysicalDrive<n>`, the same zero-based
//!   number the partition planner uses, so the two always agree.
//!
//! QEMU is started detached and the caller does not wait for it; that is what
//! "模拟启动" means.

use crate::error::{self, Failure};
use crate::paths;
use crate::process::CommandSpec;
use std::path::{Path, PathBuf};

/// Which firmware QEMU should emulate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootMode {
    /// Legacy BIOS. No firmware image needed.
    Bios,
    /// 64-bit UEFI. Needs a firmware image.
    Uefi64,
    /// 32-bit UEFI. Needs a firmware image.
    Uefi32,
}

impl BootMode {
    /// The two choices the interface offers.
    pub const OFFERED: [BootMode; 2] = [BootMode::Bios, BootMode::Uefi64];

    pub fn label(self) -> &'static str {
        match self {
            BootMode::Bios => "BIOS",
            BootMode::Uefi64 => "UEFI (x64)",
            BootMode::Uefi32 => "UEFI (x86)",
        }
    }

    /// Whether this mode needs a `-bios` firmware image.
    ///
    /// Answering "yes" for anything that is not [`BootMode::Bios`] is the safe
    /// default: a mode that turns out not to need firmware only gets an extra
    /// file check, while the opposite mistake would start QEMU without one.
    pub fn needs_firmware(self) -> bool {
        !matches!(self, BootMode::Bios)
    }
}

/// Memory given to the virtual machine, in MiB.
pub const DEFAULT_MEMORY_MIB: u32 = 512;

/// What to simulate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulationRequest {
    /// Zero-based physical disk number.
    pub disk_index: i32,
    pub mode: BootMode,
    pub memory_mib: u32,
    /// Passed as `-L`, so QEMU finds its own data files.
    pub firmware_directory: Option<PathBuf>,
    /// Passed as `-bios`. Must be set for the UEFI modes.
    pub uefi_firmware: Option<PathBuf>,
}

impl SimulationRequest {
    pub fn new(disk_index: i32, mode: BootMode) -> Self {
        Self {
            disk_index,
            mode,
            memory_mib: DEFAULT_MEMORY_MIB,
            firmware_directory: Some(paths::tools_dir()),
            uefi_firmware: None,
        }
    }
}

/// Why the simulator cannot be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimulationProblem {
    /// The drive could not be mapped to a physical disk.
    NoDisk,
    /// `qemu.exe` is not where it should be.
    MissingQemu(String),
    /// A UEFI mode was asked for without a firmware image.
    MissingFirmware(String),
}

impl SimulationProblem {
    pub fn failure(&self) -> Failure {
        let (code, detail) = match self {
            SimulationProblem::NoDisk => ("PD-1001", "无法把所选设备映射到物理磁盘，无法模拟启动".to_string()),
            SimulationProblem::MissingQemu(detail)
            | SimulationProblem::MissingFirmware(detail) => ("PD-1007", detail.clone()),
        };
        Failure::new(error::require(code)).with_detail(detail)
    }
}

impl From<SimulationProblem> for Failure {
    fn from(problem: SimulationProblem) -> Self {
        problem.failure()
    }
}

/// `\\.\PhysicalDrive<n>`
pub fn drive_path(disk_index: i32) -> String {
    format!(r"\\.\PhysicalDrive{disk_index}")
}

/// Builds the QEMU invocation.
///
/// The output goes to a window, so the caller uses a detached spawn; `CommandSpec`
/// here only describes the arguments.
pub fn command(request: &SimulationRequest, qemu: &Path) -> Result<CommandSpec, SimulationProblem> {
    if request.disk_index < 0 {
        return Err(SimulationProblem::NoDisk);
    }
    if !qemu.is_file() {
        return Err(SimulationProblem::MissingQemu(format!(
            "模拟器缺失: {}",
            qemu.display()
        )));
    }

    let mut spec = CommandSpec::new(qemu);

    if let Some(directory) = &request.firmware_directory {
        if !directory.as_os_str().is_empty() {
            spec = spec.args(["-L"]).arg(directory);
        }
    }

    spec = spec
        .args(["-m"])
        .arg(request.memory_mib.to_string())
        .args(["-hda"])
        .arg(drive_path(request.disk_index))
        // The guest must see the user's clock, and `-snapshot` keeps every write
        // inside QEMU's own overlay so the physical media is never touched.
        .args(["-localtime", "-snapshot"]);

    match request.mode {
        // A plain VGA adapter is what a Windows PE expects from a BIOS machine.
        BootMode::Bios => spec = spec.args(["-vga", "std"]),
        BootMode::Uefi64 | BootMode::Uefi32 => {
            let firmware = request.uefi_firmware.as_ref().filter(|p| p.is_file());
            match firmware {
                Some(path) => spec = spec.args(["-bios"]).arg(path),
                None => {
                    return Err(SimulationProblem::MissingFirmware(format!(
                        "未找到 {} 模拟所需的 UEFI 固件，无法启动模拟器",
                        request.mode.label()
                    )))
                }
            }
        }
    }

    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(spec: &CommandSpec) -> Vec<String> {
        spec.arguments
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect()
    }

    /// `command` refuses to build without a real `qemu.exe`, so the tests point
    /// it at this process's own executable, which certainly exists.
    fn existing_program() -> PathBuf {
        paths::executable_path()
    }

    #[test]
    fn the_bios_arguments_match_the_recovered_invocation() {
        let request = SimulationRequest::new(1, BootMode::Bios);
        let spec = command(&request, &existing_program()).unwrap();
        let args = args_of(&spec);

        assert_eq!(args[0], "-L");
        assert!(args[1].ends_with(r"Bin\tools"), "got {}", args[1]);
        assert_eq!(
            &args[2..],
            ["-m", "512", "-hda", r"\\.\PhysicalDrive1", "-localtime", "-snapshot", "-vga", "std"]
        );
    }

    #[test]
    fn the_uefi_arguments_use_the_firmware_image() {
        let mut request = SimulationRequest::new(0, BootMode::Uefi64);
        request.uefi_firmware = Some(existing_program());
        let args = args_of(&command(&request, &existing_program()).unwrap());

        assert!(args.contains(&"-bios".to_string()));
        assert!(!args.contains(&"-vga".to_string()), "UEFI uses -bios, not -vga");
        // `-snapshot` survives in every mode.
        assert!(args.contains(&"-snapshot".to_string()));
    }

    #[test]
    fn the_drive_path_is_physical_not_a_volume() {
        // QEMU needs the whole disk; a volume path would expose only one
        // partition and the boot code would be invisible to the guest.
        assert_eq!(drive_path(0), r"\\.\PhysicalDrive0");
        assert_eq!(drive_path(7), r"\\.\PhysicalDrive7");
        assert!(!drive_path(2).contains(':'));
    }

    #[test]
    fn the_snapshot_flag_is_never_omitted() {
        for mode in BootMode::OFFERED {
            let mut request = SimulationRequest::new(3, mode);
            request.uefi_firmware = Some(existing_program());
            let args = args_of(&command(&request, &existing_program()).unwrap());
            assert!(
                args.contains(&"-snapshot".to_string()),
                "{mode:?} lost the write-protection flag"
            );
        }
    }

    #[test]
    fn a_uefi_mode_without_firmware_is_refused() {
        let request = SimulationRequest::new(1, BootMode::Uefi64);
        let problem = command(&request, &existing_program()).unwrap_err();
        assert!(
            matches!(problem, SimulationProblem::MissingFirmware(_)),
            "{problem:?}"
        );
        assert_eq!(problem.failure().code(), "PD-1007");
    }

    #[test]
    fn a_missing_emulator_is_reported_by_name() {
        let request = SimulationRequest::new(1, BootMode::Bios);
        let problem = command(&request, Path::new(r"C:\nope\qemu.exe")).unwrap_err();
        assert!(matches!(problem, SimulationProblem::MissingQemu(_)));
        assert_eq!(problem.failure().code(), "PD-1007");
    }

    #[test]
    fn an_unmapped_drive_is_refused() {
        let request = SimulationRequest::new(-1, BootMode::Bios);
        let problem = command(&request, &existing_program()).unwrap_err();
        assert_eq!(problem, SimulationProblem::NoDisk);
        assert_eq!(problem.failure().code(), "PD-1001");
    }

    #[test]
    fn the_offered_modes_are_bios_and_uefi_x64() {
        assert_eq!(
            BootMode::OFFERED.map(BootMode::label),
            ["BIOS", "UEFI (x64)"]
        );
    }
}
