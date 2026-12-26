//! Copying the built-in payload onto a prepared volume.
//!
//! The partition planner leaves the media with the right shape; this module
//! puts the files on it. Both halves are deliberately separate because they
//! fail for completely different reasons — a partition table fails at the
//! disk, a copy fails at the file system — and the interface reports them with
//! different codes.
//!
//! Every source file is described relative to the `Bin` directory so the same
//! description works for the portable layout, which is what the packaging step
//! produces.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// One payload entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Where the file comes from, inside the program directory.
    pub source: PathBuf,
    /// Where it goes, relative to the root of the target volume.
    pub destination: PathBuf,
    /// Whether a missing source is an error.
    ///
    /// The external `PanDaPE` bundle is optional — a build without it is
    /// perfectly usable — while the boot files never are.
    pub required: bool,
}

impl Entry {
    fn required(source: PathBuf, destination: impl Into<PathBuf>) -> Self {
        Self {
            source,
            destination: destination.into(),
            required: true,
        }
    }

    fn optional(source: PathBuf, destination: impl Into<PathBuf>) -> Self {
        Self {
            source,
            destination: destination.into(),
            required: false,
        }
    }
}

/// The built-in boot components on their own.
///
/// This is the whole of what "the PE files" means: `BOOTMGR`, the `BOOT`
/// directory with the kernel and the ramdisk descriptor inside it, and the two
/// legacy loaders. A fresh layout, a repair and an in-place upgrade all take
/// their files from here, so a drive that has been upgraded holds exactly what
/// a drive that was made yesterday holds.
pub fn boot_entries() -> Vec<Entry> {
    vec![Entry::required(crate::paths::boot_dir(), PathBuf::new())]
}

/// The external `PanDaPE` bundle and the chain-switching tool.
///
/// `Bin\data\PanDaPE` is the user's local external-tools folder (ignored by
/// git and never bundled by CI). Once the user copies external tools into it,
/// it is copied **whole** to `\PanDaPE` on the data volume — its own
/// `PanDaPE.ini` expects `%CurDir%\Drivers`, `ExtTools` and `HotPEModule`
/// beside it. Members are optional, so a checkout without it still works.
pub fn external_entries() -> Vec<Entry> {
    vec![
        Entry::optional(crate::paths::external_config_dir(), "PanDaPE"),
        Entry::optional(
            crate::paths::payload_dir().join("启动盘 EFI 签名替换.exe"),
            "启动盘 EFI 签名替换.exe",
        ),
    ]
}

/// Everything the data partition carries.
///
/// `Bin\boot` already has the shape the volume wants — `BOOTMGR`, the `BOOT`
/// directory holding the kernel and the ramdisk descriptor, and the two legacy
/// loaders — so it is copied as a whole instead of file by file. It is shipped
/// that way for exactly this reason.
///
/// This is [`boot_entries`] plus [`external_entries`], which only a fresh
/// layout and a repair drop without asking. An upgrade keeps them separate
/// because rewriting `PanDaPE` discards whatever the user put inside it.
pub fn data_entries() -> Vec<Entry> {
    let mut entries = boot_entries();
    entries.extend(external_entries());
    entries
}

/// Data-volume entries for a chosen kernel source: the whole `Bin\boot` tree is
/// copied first, then `kernel_source` overwrites `BOOT\boot.wim` in the same copy
/// pass, and selected external driver packs land directly in `PanDaPE\Drivers`.
pub fn data_entries_for_kernel(kernel_source: &Path, external_drivers: &[PathBuf]) -> Vec<Entry> {
    let mut entries = data_entries();
    entries.push(Entry::required(
        kernel_source.to_path_buf(),
        PathBuf::from(KERNEL),
    ));
    for pack in external_drivers {
        if let Some(name) = pack.file_name() {
            entries.push(Entry::required(
                pack.clone(),
                PathBuf::from("PanDaPE").join("Drivers").join(name),
            ));
        }
    }
    entries
}

/// Where the kernel ends up inside a prepared volume.
///
/// [`data_entries`] copies the *contents* of `Bin\boot` to the volume root, so
/// the source at `Bin\boot\BOOT\boot.wim` becomes `\BOOT\boot.wim`. The
/// in-place upgrade uses this to find the file it has to replace.
pub const KERNEL: &str = r"BOOT\boot.wim";

/// Where the ramdisk descriptor ends up inside a prepared volume.
pub const DESCRIPTOR: &str = r"BOOT\boot.sdi";

/// The one directory UEFI firmware looks in, relative to a volume root.
const EFI_BOOT: &str = r"EFI\BOOT";

/// Where the store looks for the kernel, as the template's own `bcd` spells
/// it.
///
/// FAT32 is case-insensitive, so this names the same directory as [`EFI_BOOT`]
/// — it is written the way the store writes it so the two are easy to compare
/// when something stops booting.
const EFI_IMAGE: &str = r"efi\boot";

/// Where a store looks for the kernel, spelled the way a store spells it.
///
/// Relative path on an EFI volume where the optional kernel image is written.
pub(crate) fn image_path() -> PathBuf {
    PathBuf::from(EFI_IMAGE).join("boot.wim")
}

/// The boot manager and its language file for one chain.
///
/// `Bin\Pack` ships flat `bootmgfw.efi` (PCA 2011) and `bootmgfw_EX.efi` (CA
/// 2023), each with its `.mui`. Firmware looks up `EFI\BOOT\BOOTX64.EFI`,
/// so the chain's manager is written under that name and its `.mui` goes to
/// `EFI\BOOT\ZH-CN\BOOTX64.EFI.MUI`.
fn boot_manager_entries(ca_2023: bool) -> Vec<Entry> {
    vec![
        Entry::required(
            crate::paths::uefi_boot_manager(ca_2023),
            PathBuf::from(EFI_BOOT).join("BOOTX64.EFI"),
        ),
        Entry::required(
            crate::paths::uefi_boot_manager_mui(ca_2023),
            PathBuf::from(EFI_BOOT).join("ZH-CN").join("BOOTX64.EFI.MUI"),
        ),
    ]
}

/// The kernel placed beside the EFI boot manager (`efi\boot\boot.wim`).
///
/// It comes from `Bin\boot\BOOT` — one file in one place on the build machine,
/// however many volumes a particular layout writes it to.
/// What one EFI volume carries when it is given exactly one chain.
///
/// Only the chain's boot manager and `.mui` plus (optionally) the kernel image:
/// no `bcd` / `boot.sdi` / `boot.stl` store templates are shipped, because the
/// user supplies their own ISO boot shell (`Bin\boot`).
pub fn efi_chain_entries(ca_2023: bool, with_kernel: bool) -> Vec<Entry> {
    efi_chain_entries_from(ca_2023, with_kernel, &crate::paths::boot_wim())
}

/// Same as [`efi_chain_entries`], but takes `boot.wim` from `kernel_source`.
pub fn efi_chain_entries_from(ca_2023: bool, with_kernel: bool, kernel_source: &Path) -> Vec<Entry> {
    let mut entries = boot_manager_entries(ca_2023);
    if with_kernel {
        entries.push(Entry::required(
            kernel_source.to_path_buf(),
            PathBuf::from(EFI_IMAGE).join("boot.wim"),
        ));
    }
    entries
}

/// What the single-partition layout's boot directory carries.
///
/// No GRUB menu and no shim: the firmware boots `EFI\BOOT\BOOTX64.EFI`
/// directly (with the store supplied by the user's ISO boot shell).
pub fn efi_single_entries_from(certs: crate::model::CertPlan, kernel_source: &Path) -> Vec<Entry> {
    let ca_2023 = matches!(certs, crate::model::CertPlan::NewCa2023);
    efi_chain_entries_from(ca_2023, true, kernel_source)
}

/// Why a copy did not complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyProblem {
    /// A file that has to be there is missing from the program directory.
    Missing(String),
    /// The destination refused the write.
    Refused { path: String, message: String },
}

impl CopyProblem {
    /// The failure the interface shows.
    pub fn failure(&self) -> crate::error::Failure {
        match self {
            CopyProblem::Missing(detail) => {
                crate::error::Failure::new(crate::error::require("PD-3002"))
                    .with_detail(format!("内置文件缺失: {detail}"))
            }
            CopyProblem::Refused { path, message } => {
                crate::error::Failure::new(crate::error::require("PD-1006"))
                    .with_detail(format!("写入 {path} 失败: {message}"))
            }
        }
    }
}

impl From<CopyProblem> for crate::error::Failure {
    fn from(problem: CopyProblem) -> Self {
        problem.failure()
    }
}

/// Checks that every required source exists before anything is written.
///
/// Running this first is what keeps a half-written volume from being the
/// outcome of a missing payload file.
pub fn verify_sources(entries: &[Entry]) -> Result<(), CopyProblem> {
    for entry in entries {
        if entry.required && !entry.source.exists() {
            return Err(CopyProblem::Missing(entry.source.display().to_string()));
        }
    }
    Ok(())
}

/// Recursively copies `source` into `destination`, creating directories as
/// needed, and returns the number of files written.
///
/// `on_file` is called with the destination-relative path of each file just
/// before it is copied, which is what drives the progress line.
pub fn copy_tree(
    source: &Path,
    destination: &Path,
    on_file: &mut dyn FnMut(&Path),
) -> Result<u64, CopyProblem> {
    let mut written = 0u64;

    if source.is_file() {
        return copy_file(source, destination, on_file);
    }

    if !source.is_dir() {
        return Err(CopyProblem::Missing(source.display().to_string()));
    }

    let listing = fs::read_dir(source).map_err(|error| CopyProblem::Refused {
        path: source.display().to_string(),
        message: error.to_string(),
    })?;

    // Sorting keeps the run reproducible, which makes a log worth reading.
    let mut children: Vec<PathBuf> = Vec::new();
    for child in listing {
        let child = child.map_err(|error| CopyProblem::Refused {
            path: source.display().to_string(),
            message: error.to_string(),
        })?;
        children.push(child.path());
    }
    children.sort();

    for child in children {
        let name = child
            .file_name()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        // Git/zip directory placeholders are never copied onto a prepared drive.
        if name.as_os_str() == ".gitkeep" || name.as_os_str() == "PanDaPE-Tools-Here.txt" {
            continue;
        }
        written += copy_tree(&child, &destination.join(name), on_file)?;
    }

    Ok(written)
}

fn copy_file(
    source: &Path,
    destination: &Path,
    on_file: &mut dyn FnMut(&Path),
) -> Result<u64, CopyProblem> {
    on_file(destination);
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| CopyProblem::Refused {
            path: parent.display().to_string(),
            message: error.to_string(),
        })?;
    }
    // `fs::copy` maps onto `CopyFileW`, which keeps the executable bit and,
    // unlike a read/write round trip, does not need the whole file in memory —
    // `boot.wim` is hundreds of megabytes.
    fs::copy(source, destination).map_err(|error| CopyProblem::Refused {
        path: destination.display().to_string(),
        message: format!("{} ({error})", crate::error::describe_win32(error.raw_os_error().unwrap_or(0) as u32)),
    })?;
    Ok(1)
}

/// Copies one entry list onto `root`, reporting each file through `on_file`.
pub fn install(
    entries: &[Entry],
    root: &Path,
    on_file: &mut dyn FnMut(&Path),
) -> Result<u64, CopyProblem> {
    verify_sources(entries)?;

    let mut written = 0u64;
    for entry in entries {
        if !entry.source.exists() {
            // Only ever reached by an optional entry.
            continue;
        }
        written += copy_tree(&entry.source, &root.join(&entry.destination), on_file)?;
    }
    Ok(written)
}

/// Removes a file, ignoring the case where it was never there.
pub fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CertPlan;
    use std::fs;

    fn sandbox(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "pandape-payload-{tag}-{}-{}",
            std::process::id(),
            crate::os::timestamp_compact()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_tree_is_copied_whole_and_in_order() {
        let source = sandbox("tree-source");
        fs::create_dir_all(source.join("BOOT").join("zh-CN")).unwrap();
        fs::write(source.join("BOOTMGR"), b"mgr").unwrap();
        fs::write(source.join("BOOT").join("boot.wim"), b"wim").unwrap();
        fs::write(source.join("BOOT").join("zh-CN").join("boot.mui"), b"mui").unwrap();

        let target = sandbox("tree-target");
        let mut seen: Vec<String> = Vec::new();
        let written = copy_tree(&source, &target, &mut |path| {
            seen.push(
                path.strip_prefix(&target)
                    .unwrap()
                    .display()
                    .to_string(),
            );
        })
        .unwrap();

        assert_eq!(written, 3);
        assert!(target.join("BOOTMGR").exists());
        assert!(target.join(r"BOOT\boot.wim").exists());
        assert!(target.join(r"BOOT\zh-CN\boot.mui").exists());
        // Sorted traversal, so `BOOT` is entered before `BOOTMGR` and the log
        // reads the same way twice.
        assert_eq!(
            seen,
            vec![
                r"BOOT\boot.wim".to_string(),
                r"BOOT\zh-CN\boot.mui".to_string(),
                "BOOTMGR".to_string(),
            ]
        );

        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&target);
    }

    #[test]
    fn a_single_file_lands_on_its_exact_path() {
        let source = sandbox("file-source");
        let file = source.join("ud.fba");
        fs::write(&file, b"image").unwrap();

        let target = sandbox("file-target");
        let mut count = 0;
        let written = copy_tree(&file, &target.join("UD").join("ud.fba"), &mut |_| count += 1)
            .unwrap();

        assert_eq!(written, 1);
        assert_eq!(count, 1);
        assert_eq!(fs::read(target.join(r"UD\ud.fba")).unwrap(), b"image");

        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&target);
    }

    #[test]
    fn a_missing_required_source_is_caught_before_anything_is_written() {
        let entries = vec![Entry::required(
            PathBuf::from(r"C:\definitely\not\here\BOOTMGR"),
            "BOOTMGR",
        )];

        let root = sandbox("verify-root");
        match install(&entries, &root, &mut |_| {}) {
            Err(CopyProblem::Missing(path)) => assert!(path.contains("BOOTMGR")),
            other => panic!("expected a missing-file problem, got {other:?}"),
        }
        // Nothing was created, which is the whole point of verifying first.
        assert!(fs::read_dir(&root).unwrap().next().is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_optional_source_is_skipped_when_absent() {
        let source = sandbox("optional-source");
        let block = source.join("BOOT");
        fs::create_dir_all(&block).unwrap();
        fs::write(block.join("BOOTMGR"), b"mgr").unwrap();

        let entries = vec![
            Entry::required(block.join("BOOTMGR"), "BOOTMGR"),
            Entry::optional(source.join("加载外置设置.wcs"), "加载外置设置.wcs"),
        ];

        let root = sandbox("optional-root");
        let written = install(&entries, &root, &mut |_| {}).unwrap();
        assert_eq!(written, 1);
        assert!(root.join("BOOTMGR").exists());
        assert!(!root.join("加载外置设置.wcs").exists());

        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_optional_source_is_not_an_error() {
        let entries = vec![Entry::optional(
            PathBuf::from(r"C:\nope\加载外置设置.wcs"),
            "加载外置设置.wcs",
        )];
        assert!(verify_sources(&entries).is_ok());
    }

    #[test]
    fn the_payload_describes_where_each_part_lands() {
        let entries = data_entries();
        assert_eq!(entries.len(), 3);
        // The boot tree goes to the root of the volume, untouched…
        assert!(entries[0].source.ends_with("boot"));
        assert!(entries[0].destination.as_os_str().is_empty());
        assert!(entries[0].required);
        // …and the external PanDaPE folder plus chain-switching tool are
        // optional, so a checkout without them still produces a working drive.
        assert!(!entries[1].required);
        assert_eq!(entries[1].destination, PathBuf::from("PanDaPE"));
        assert!(entries[1].source.ends_with(r"data\PanDaPE"));
        assert!(!entries[2].required);
        assert_eq!(
            entries[2].destination,
            PathBuf::from("启动盘 EFI 签名替换.exe")
        );
    }

    #[test]
    fn the_boot_tree_is_the_whole_of_the_pe_files() {
        // An upgrade copies this list, so what it holds is what an upgraded
        // drive gets. It has to be the directory itself rather than a handful
        // of files picked out of it.
        let entries = boot_entries();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].source.ends_with("boot"));
        assert!(entries[0].destination.as_os_str().is_empty());
        assert!(entries[0].required);

        // `data_entries` is this plus the external PanDaPE bundle, and nothing
        // else — the two must not drift apart.
        let external = external_entries();
        let data = data_entries();
        assert_eq!(data.len(), entries.len() + external.len());
        assert_eq!(data[0], entries[0]);
        assert!(data[1..].iter().all(|entry| !entry.required));
    }

    #[test]
    fn an_empty_destination_means_the_volume_root() {
        let source = sandbox("root-source");
        fs::create_dir_all(source.join("BOOT")).unwrap();
        fs::write(source.join("BOOTMGR"), b"mgr").unwrap();

        let entries = vec![Entry::required(source.clone(), PathBuf::new())];
        let root = sandbox("root-target");
        let written = install(&entries, &root, &mut |_| {}).unwrap();

        assert_eq!(written, 1);
        assert!(root.join("BOOTMGR").exists());

        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_efi_volume_carries_its_chain_under_the_one_name_firmware_reads() {
        for (ca_2023, expected) in [(false, "bootmgfw.efi"), (true, "bootmgfw_EX.efi")] {
            let entries = efi_chain_entries(ca_2023, true);
            assert_eq!(entries.len(), 3);

            let manager = entries
                .iter()
                .find(|entry| entry.destination == PathBuf::from(r"EFI\BOOT\BOOTX64.EFI"))
                .expect("the boot manager lands on the path firmware reads");
            assert!(
                manager.source.ends_with(expected),
                "got {}",
                manager.source.display()
            );
            assert!(entries.iter().any(|entry| {
                entry.destination == PathBuf::from(r"EFI\BOOT\ZH-CN\BOOTX64.EFI.MUI")
            }));
        }
    }

    #[test]
    fn an_efi_volume_carries_the_kernel_at_the_kernel_image_path() {
        // The kernel on an EFI volume lives at `image_path()`, sourced from
        // `Bin\boot\BOOT` where the ISO shell tree keeps it.
        let entries = efi_chain_entries(false, true);
        let kernel = entries
            .iter()
            .find(|entry| entry.destination == PathBuf::from(r"efi\boot\boot.wim"))
            .expect("the kernel is part of an EFI volume");
        assert!(
            kernel.source.ends_with(r"boot\BOOT\boot.wim"),
            "got {}",
            kernel.source.display()
        );
    }

    #[test]
    fn a_shared_kernel_volume_leaves_the_image_to_the_first_one() {
        // A volume given `with_kernel = false` gets only its boot chain and
        // no kernel image of its own.
        let entries = efi_chain_entries(true, false);
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .all(|entry| !entry.destination.ends_with("boot.wim")),
            "a shared volume must not carry a kernel of its own"
        );
    }

    #[test]
    fn the_single_partition_layout_boots_directly_without_grub() {
        for plan in [CertPlan::DefaultPca2011, CertPlan::NewCa2023, CertPlan::MultiCert] {
            let entries = efi_single_entries_from(plan, &crate::paths::boot_wim());
            assert_eq!(entries.len(), 3, "{plan:?}");
            assert!(entries
                .iter()
                .any(|entry| entry.destination == PathBuf::from(r"EFI\BOOT\BOOTX64.EFI")));
            assert!(!entries.iter().any(|entry| entry
                .source
                .file_name()
                .is_some_and(|name| name.to_string_lossy().contains("grub"))));
        }
        assert!(efi_single_entries_from(CertPlan::NewCa2023, &crate::paths::boot_wim())
            .iter()
            .any(|entry| entry.source.ends_with("bootmgfw_EX.efi")));
        assert!(efi_single_entries_from(CertPlan::DefaultPca2011, &crate::paths::boot_wim())
            .iter()
            .any(|entry| entry.source.ends_with("bootmgfw.efi")));
    }

    #[test]
    fn every_efi_file_lands_under_the_boot_directory() {
        // Whatever the layout, nothing may be written outside `\EFI\BOOT`:
        // firmware looks nowhere else. FAT32 is case-insensitive, so the
        // store's lower-case spelling of the path names the same directory.
        for entries in [
            efi_chain_entries(false, true),
            efi_chain_entries(true, true),
            efi_chain_entries(false, false),
            efi_single_entries_from(CertPlan::MultiCert, &crate::paths::boot_wim()),
        ] {
            for entry in entries {
                assert!(entry.required);
                assert!(
                    entry.destination.starts_with(r"EFI\BOOT")
                        || entry.destination.starts_with(r"efi\boot"),
                    "{} escapes the boot directory",
                    entry.destination.display()
                );
            }
        }
    }


    #[test]
    fn the_kernel_lands_where_image_path_says() {
        let entries = efi_chain_entries(false, true);
        assert!(
            entries.iter().any(|entry| entry.destination == image_path()),
            "the kernel is not where `image_path` says: {}",
            image_path().display()
        );
        assert!(
            entries.iter().all(|entry| !entry.destination.ends_with("bcd")),
            "no store bcd template is written to the EFI volume"
        );
    }

    #[test]
    fn removing_an_absent_file_is_not_an_error() {
        let dir = sandbox("remove");
        removed(&dir.join("nothing.txt"));
        let _ = fs::remove_dir_all(&dir);
    }

    fn removed(path: &Path) {
        assert!(remove_if_present(path).is_ok());
    }

    #[test]
    fn the_copy_problem_maps_onto_a_catalogue_code() {
        let missing = CopyProblem::Missing("BOOTMGR".to_string());
        assert_eq!(missing.failure().code(), "PD-3002");
        let refused = CopyProblem::Refused {
            path: r"E:\BOOT".to_string(),
            message: "拒绝访问".to_string(),
        };
        assert_eq!(refused.failure().code(), "PD-1006");
    }
}
