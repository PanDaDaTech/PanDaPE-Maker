//! Booting the prepared drive in QEMU so the user can see it work.
//!
//! The bundled `Bin\Tools\qemu.exe` is the sample's custom **QEMU-PE-Boot**
//! launcher rather than a stock `qemu-system-*` binary. Its own built-in help
//! (`usage: qemu [options]`) accepts `key=value` options only:
//!
//! ```text
//!   cpu=N, core=N      virtual CPU / core count (default 1)
//!   ram=N              memory size in MB       (default 1024)
//!   boot=bios|efi32|efi64
//!   accel=tcg|whpx     (default tcg)
//!   disk=X             physical drive number or an image file
//!   part=N             partition number inside `disk=`
//!   iso="path"         boot an ISO instead of a disk
//! ```
//!
//! Passing stock QEMU flags (`-m`, `-hda`, `-bios`, `-vga`, `-L`) to this binary
//! fails with `unknown option`. Two things make it safe and self-contained:
//!
//! * It opens physical media (`\\.\PhysicalDrive<N>`) with QEMU's
//!   `snapshot=on,copy-on-read=on` raw overlay, so guest writes never reach
//!   the real U 盘 — the same guarantee stock `-snapshot` used to give.
//! * It embeds EDK2 (`edk2-x86_64-code.fd`, `edk2-i386-code.fd`) and BIOS ROMs
//!   (`bios-256k.bin`, `vgabios-stdvga.bin`) in its own resources and unpacks
//!   them under `%LOCALAPPDATA%\QEMU-PE-Boot\firmware`, so no external firmware
//!   files or `-bios` paths are needed.

use crate::error::{self, Failure};
use crate::process::CommandSpec;
use std::path::Path;

/// Which firmware QEMU should emulate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootMode {
    /// Legacy BIOS. `boot=bios` in QEMU-PE.
    Bios,
    /// 64-bit UEFI. `boot=efi64` (uses the embedded `edk2-x86_64` firmware).
    Uefi64,
    /// 32-bit UEFI. `boot=efi32` (uses the embedded `edk2-i386` firmware).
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

    /// The QEMU-PE `boot=` option string for this mode.
    pub fn option(self) -> &'static str {
        match self {
            BootMode::Bios => "boot=bios",
            BootMode::Uefi64 => "boot=efi64",
            BootMode::Uefi32 => "boot=efi32",
        }
    }
}

/// Memory given to the virtual machine, in MiB (matches QEMU-PE's default).
pub const DEFAULT_MEMORY_MIB: u32 = 1024;

/// What to simulate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulationRequest {
    /// Zero-based physical disk number (QEMU-PE's `disk=N` uses the same numbering).
    pub disk_index: i32,
    pub mode: BootMode,
    pub memory_mib: u32,
}

impl SimulationRequest {
    pub fn new(disk_index: i32, mode: BootMode) -> Self {
        Self {
            disk_index,
            mode,
            memory_mib: DEFAULT_MEMORY_MIB,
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
}

impl SimulationProblem {
    pub fn failure(&self) -> Failure {
        let (code, detail) = match self {
            SimulationProblem::NoDisk => ("PD-1001", "无法把所选设备映射到物理磁盘，无法模拟启动".to_string()),
            SimulationProblem::MissingQemu(detail) => ("PD-1007", detail.clone()),
        };
        Failure::new(error::require(code)).with_detail(detail)
    }
}

impl From<SimulationProblem> for Failure {
    fn from(problem: SimulationProblem) -> Self {
        problem.failure()
    }
}

/// Builds the QEMU-PE invocation (e.g. `qemu.exe ram=1024 boot=efi64 accel=tcg disk=2`).
///
/// `accel=tcg` is explicit because software emulation works out of the box on
/// every supported Windows version (including Windows 7) without requiring the
/// Windows Hypervisor Platform feature. QEMU-PE itself adds the snapshot disk
/// overlay, `base=localtime` RTC, VGA display and embedded firmware.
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

    Ok(CommandSpec::new(qemu).args([
        format!("ram={}", request.memory_mib),
        request.mode.option().to_string(),
        "accel=tcg".to_string(),
        format!("disk={}", request.disk_index),
    ]))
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
    fn existing_program() -> std::path::PathBuf {
        crate::paths::executable_path()
    }

    #[test]
    fn the_bios_arguments_follow_the_qemu_pe_sample_format() {
        let request = SimulationRequest::new(1, BootMode::Bios);
        let spec = command(&request, &existing_program()).unwrap();
        let args = args_of(&spec);

        assert_eq!(args, ["ram=1024", "boot=bios", "accel=tcg", "disk=1"]);
    }

    #[test]
    fn the_uefi_arguments_use_the_qemu_pe_boot_option_without_external_bios() {
        for (mode, expected) in [(BootMode::Uefi64, "boot=efi64"), (BootMode::Uefi32, "boot=efi32")] {
            let request = SimulationRequest::new(0, mode);
            let args = args_of(&command(&request, &existing_program()).unwrap());
            assert_eq!(args, ["ram=1024", expected, "accel=tcg", "disk=0"]);
            assert!(!args.iter().any(|a| a == "-bios" || a == "-hda" || a == "-L"));
        }
    }

    #[test]
    fn memory_size_is_passed_in_megabytes() {
        let mut request = SimulationRequest::new(2, BootMode::Bios);
        request.memory_mib = 2048;
        let args = args_of(&command(&request, &existing_program()).unwrap());
        assert_eq!(args[0], "ram=2048");
        assert_eq!(args[3], "disk=2");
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
