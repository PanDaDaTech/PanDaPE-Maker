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
    /// The external configuration file is optional — a build without it is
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

/// Everything the data partition carries.
///
/// `Bin\boot` already has the shape the volume wants — `BOOTMGR`, the `BOOT`
/// directory holding the kernel and the ramdisk descriptor, and the two legacy
/// loaders — so it is copied as a whole instead of file by file. It is shipped
/// that way for exactly this reason.
///
/// This is [`boot_entries`] plus the external configuration file, which only a
/// fresh layout and a repair drop without asking. An upgrade keeps it separate
/// because rewriting it discards whatever the user put there.
pub fn data_entries() -> Vec<Entry> {
    let mut entries = boot_entries();
    // Dropped at the root so a prepared drive can pick up external
    // configuration without being remade.
    entries.push(Entry::optional(
        crate::paths::external_config_file(),
        "加载外置设置.wcs",
    ));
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

/// Files the EFI boot directory carries whichever chain is selected.
///
/// `bootx64.efi` is the shim the firmware actually starts, `grubx64.efi` the
/// loader the shim hands over to, `grub.cfg` the menu that loader shows,
/// `boot.stl` the revocation list it checks, and `bcd`/`boot.sdi` the store
/// and ramdisk descriptor both chains read. None of them belongs to a
/// particular certificate, so none of them moves when the choice changes.
const EFI_SHARED: [&str; 6] = [
    "bootx64.efi",
    "grubx64.efi",
    "grub.cfg",
    "boot.stl",
    "bcd",
    "boot.sdi",
];

/// What the EFI system partition carries.
///
/// One EFI volume holds both signing chains, laid out exactly as the
/// `2011_2023双证书启动模板` ships them: the shim starts GRUB, GRUB shows a
/// menu, and each entry chain-loads the boot manager for that chain. So it is
/// the firmware that chooses a certificate at boot — from a menu — instead of
/// the tooling choosing a partition up front, and a multi-certificate drive
/// no longer needs a second EFI volume beside the first.
///
/// `ca_2023` and `dual` are the interface's two switches: `dual` is
/// `多证书支持`, and with it off the one chain `ca_2023` names is written.
pub fn efi_entries(ca_2023: bool, dual: bool) -> Vec<Entry> {
    let mut names: Vec<&str> = EFI_SHARED.to_vec();
    if dual {
        names.push("2011.efi");
        names.push("2023.efi");
    } else {
        names.push(if ca_2023 { "2023.efi" } else { "2011.efi" });
    }

    let boot = crate::paths::efi_boot_dir();
    names
        .into_iter()
        .map(|name| {
            Entry::required(
                boot.join(name),
                PathBuf::from(r"EFI\BOOT").join(name),
            )
        })
        .collect()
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
        assert_eq!(entries.len(), 2);
        // The boot tree goes to the root of the volume, untouched…
        assert!(entries[0].source.ends_with("boot"));
        assert!(entries[0].destination.as_os_str().is_empty());
        assert!(entries[0].required);
        // …and the external configuration is the only optional member, so a
        // build without it still produces a working drive.
        assert!(!entries[1].required);
        assert_eq!(
            entries[1].destination,
            PathBuf::from("加载外置设置.wcs")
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

        // `data_entries` is this plus the external configuration, and nothing
        // else — the two must not drift apart.
        let data = data_entries();
        assert_eq!(data.len(), entries.len() + 1);
        assert_eq!(data[0], entries[0]);
        assert!(!data[1].required);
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
    fn the_efi_payload_follows_the_signing_chain() {
        // Single-certificate builds carry the one chain they name, plus every
        // file that is not chain-specific.
        for (ca_2023, expected) in [(false, "2011.efi"), (true, "2023.efi")] {
            let entries = efi_entries(ca_2023, false);
            assert_eq!(entries.len(), EFI_SHARED.len() + 1);

            let chosen = entries.last().unwrap();
            assert!(
                chosen.source.ends_with(expected),
                "got {}",
                chosen.source.display()
            );
            assert_eq!(chosen.destination, PathBuf::from(r"EFI\BOOT").join(expected));
        }
    }

    #[test]
    fn a_multi_certificate_build_carries_both_chains_in_one_partition() {
        // Both chains land in the same boot directory, which is what lets the
        // layout drop its second EFI volume: the choice moves to GRUB's menu.
        let entries = efi_entries(true, true);
        assert_eq!(entries.len(), EFI_SHARED.len() + 2);

        for chain in ["2011.efi", "2023.efi"] {
            assert!(
                entries
                    .iter()
                    .any(|entry| entry.destination == PathBuf::from(r"EFI\BOOT").join(chain)),
                "{chain} is missing from the multi-certificate payload"
            );
        }
    }

    #[test]
    fn every_efi_file_keeps_the_name_the_template_gives_it() {
        // `grub.cfg` and `bcd` name their neighbours, so a renamed file is a
        // drive that stops booting. Source stem and destination name have to
        // agree for every entry, in every combination of the two switches.
        for ca_2023 in [false, true] {
            for dual in [false, true] {
                for entry in efi_entries(ca_2023, dual) {
                    assert!(entry.required);
                    assert_eq!(
                        entry.source.file_name(),
                        entry.destination.file_name(),
                        "{} was renamed on the way to {}",
                        entry.source.display(),
                        entry.destination.display()
                    );
                    assert!(entry.destination.starts_with(r"EFI\BOOT"));
                }
            }
        }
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
