//! The picture Windows shows for the executable, and the rights it asks for.
//!
//! Explorer reads the icon that is *inside* the file, so it has to be compiled
//! into the executable as a resource — a window can paint its own picture, a
//! file cannot. That means three steps here: paint the `.ico`, describe it in an
//! `.rc`, and hand the compiled `.res` to the linker.
//!
//! Painting it here rather than committing a `.ico` keeps one description of the
//! mark. `pandape-maker-core::icon` already owns both the geometry and the colours for
//! the `Autorun.ico` that goes onto a prepared drive, and this is the same
//! picture at the same default hue — so the file in Explorer and the file on the
//! stick cannot drift apart. The icon is always the light appearance of the
//! purple; see [`pandape_maker_core::icon::IconTint`] for why a file gets to choose.
//!
//! ## Elevation rides in the same resource file
//!
//! Every job this program exists to run — partitioning a disk, formatting a
//! volume, writing boot code — needs an administrator token, and so does the
//! bundled QEMU, whose own manifest refuses to start without one. Since the
//! `.res` is already being compiled and handed to the linker, the application
//! manifest rides along in it as resource type 24 rather than arriving by some
//! second mechanism: Windows reads it before the first instruction executes and
//! raises the consent prompt itself, so the process either starts elevated or
//! does not start. `pandape_maker_core::elevation` keeps its runtime checks as the
//! fallback for the one case below where the manifest does not make it in.
//!
//! ## It is allowed to fail
//!
//! A resource compiler is an extra tool — `rc.exe` ships with the Windows SDK,
//! not with Rust — and a machine that has a linker but no `rc.exe` can still
//! build a working program, just one wearing the default icon and, without the
//! manifest, asking for no rights at all. So a missing `rc.exe` is a warning
//! rather than an error, and the `app` job in CI checks the finished executable
//! for the accent colour so a silent loss is noticed.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// The resource id of the icon group.
///
/// Explorer takes the *lowest-numbered* group in the file, so this is 1 rather
/// than something descriptive; a higher id would still work but only as long as
/// nothing else in the image ever claims 1.
const ICON_ID: u32 = 1;

/// The name the icon is written under. ASCII, so the `.rc` below stays ASCII
/// whatever directory the build happens in.
const ICON_NAME: &str = "PanDaPE-Maker.ico";

/// `RT_MANIFEST`. Windows reads the manifest under id 1 and ignores any other,
/// so this is no freer a choice than the icon's id.
const MANIFEST_ID: u32 = 1;
/// Resource type of an application manifest.
const RT_MANIFEST: u32 = 24;
/// The name the manifest is written under, ASCII like the icon's.
const MANIFEST_NAME: &str = "app.manifest";

/// The application manifest, asking for administrator rights and native DPI scaling
/// (PerMonitorV2 on Windows 10 1703+, system DPI awareness via `dpiAware` on Windows 7).
///
/// ASCII throughout, description included: `rc.exe` reads the `.rc` as ANSI and
/// a build directory is not guaranteed to be anything friendlier. The
/// `assemblyIdentity` is what the resource compiler needs in order to accept the
/// file at all — its name is read by nothing at run time, unlike the
/// `requestedExecutionLevel` below it.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="PanDaDaTech.PanDaPE-Maker" version="1.0.0.0" processorArchitecture="*" />
  <description>PanDa PE Maker</description>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{35138b9a-5d96-4fbd-8e2d-a2440225f93a}" />
      <supportedOS Id="{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}" />
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}" />
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}" />
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
    </windowsSettings>
  </application>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>
"#;

fn main() {
    // The icon is a function of these files, so a change to either has to
    // relink. Cargo cannot see through a build script's calls on its own.
    for tracked in [
        "build.rs",
        "../pandape-maker-core/src/icon.rs",
        "../pandape-maker-core/src/tokens.rs",
        "../pandape-maker-core/src/color.rs",
    ] {
        println!("cargo:rerun-if-changed={tracked}");
    }

    // Unit-test binaries keep the console subsystem and skip YY-Thunks: a
    // Windows GUI-subsystem test executable would detach from the console and
    // hide the test harness's output.
    if env::var_os("PANDAPE_SKIP_WIN7_LINK").is_none() {
        // Only YY-Thunks' obj is passed as a link arg. `/SUBSYSTEM:WINDOWS` is
        // left to rustc's `windows_subsystem` attribute alone so link.exe gets
        // a single `/SUBSYSTEM` flag (and test binaries keep the console
        // subsystem). CI stamps the 6.1 version fields post-link, equivalent
        // to `editbin /SUBSYSTEM:WINDOWS,6.01`.
        link_win7_thunks();
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo always sets OUT_DIR"));
    let icon = out.join(ICON_NAME);

    fs::write(&icon, pandape_maker_core::icon::ico(Default::default()))
        .expect("the icon could not be written into OUT_DIR");

    fs::write(out.join(MANIFEST_NAME), MANIFEST)
        .expect("the manifest could not be written into OUT_DIR");

    // One script, two resources: the picture Explorer shows and the rights
    // Windows grants. `rc.exe` resolves both file names against its working
    // directory, which is why they are bare here.
    let script = out.join("icon.rc");
    fs::write(
        &script,
        format!(
            "{ICON_ID} ICON \"{ICON_NAME}\"\n\
             {MANIFEST_ID} {RT_MANIFEST} \"{MANIFEST_NAME}\"\n"
        ),
    )
    .expect("the resource script could not be written into OUT_DIR");

    let Some(rc) = resource_compiler() else {
        println!(
            "cargo:warning=rc.exe was not found, so {ICON_NAME} was painted but not embedded: \
             the executable will show the default icon. Install the Windows SDK, or point the \
             RC environment variable at its rc.exe."
        );
        return;
    };

    // `rc.exe` resolves a relative path against its working directory, not
    // against the script's own directory, so the script names the icon bare and
    // the directory is set here. That is also what keeps a non-ASCII build path
    // out of a file `rc.exe` reads as ANSI.
    let outcome = Command::new(&rc)
        .current_dir(&out)
        .arg("/nologo")
        .arg("/fo")
        .arg("icon.res")
        .arg("icon.rc")
        .output();

    match outcome {
        Ok(output) if output.status.success() => {
            let resource = out.join("icon.res");
            if !resource.is_file() {
                println!("cargo:warning={} reported success but wrote no icon.res", rc.display());
                return;
            }
            println!("cargo:rustc-link-arg={}", resource.display());
            // The manifest arrived inside that `.res`, so the linker must not
            // generate one of its own to sit beside it — an embedded manifest
            // and a generated one are not merged, and the generated one asks
            // for nothing.
            println!("cargo:rustc-link-arg=/MANIFEST:NO");
        }
        Ok(output) => println!(
            "cargo:warning={} failed on icon.rc: {}{}",
            rc.display(),
            String::from_utf8_lossy(&output.stdout).trim(),
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        Err(error) => println!("cargo:warning={} could not be run: {error}", rc.display()),
    }
}

/// Links YY-Thunks' Win7 shim object when `YY_THUNKS_OBJ` points at one.
///
/// Windows 7 SP1 support comes from `Chuyu-Team/YY-Thunks`, not from downgrading
/// the Rust toolchain or the Tier 3 win7 target: the program is compiled by
/// stable Rust for ordinary `x86_64-pc-windows-msvc` / `i686-pc-windows-msvc`
/// and the matching-arch shim object is handed straight to MSVC `link.exe`.
///
/// It is passed as a raw `rustc-link-arg` object path (never `rustc-link-lib`,
/// whose `=` syntax misparses a Windows `D://...` drive letter as a library
/// rename). On its own `rustc-link-arg` lands after `user32.lib`, so the CI
/// release build also wraps `link.exe` (`.github/scripts/link_wrapper.py`) to
/// lift this `.obj` to the very front of the link command line, where its
/// strong `__imp_*` definitions beat system import libraries.
fn link_win7_thunks() {
    println!("cargo:rerun-if-env-changed=YY_THUNKS_OBJ");
    println!("cargo:rerun-if-env-changed=PANDAPE_SKIP_WIN7_LINK");
    let Some(obj) = env::var_os("YY_THUNKS_OBJ").map(PathBuf::from) else {
        return;
    };
    if obj.is_file() {
        println!("cargo:rustc-link-arg={}", obj.display());
        println!("cargo:rerun-if-changed={}", obj.display());
    } else {
        panic!(
            "YY_THUNKS_OBJ points at {}, which does not exist",
            obj.display()
        );
    }
}

/// The resource compiler to use, if this machine has one.
fn resource_compiler() -> Option<PathBuf> {
    // An explicit override wins: the SDK can live anywhere, and a build server
    // may have several.
    if let Some(path) = env::var_os("RC").map(PathBuf::from) {
        if path.is_file() {
            return Some(path);
        }
    }

    if let Some(path) = env::var_os("PATH").and_then(|path| {
        env::split_paths(&path)
            .map(|directory| directory.join("rc.exe"))
            .find(|candidate| candidate.is_file())
    }) {
        return Some(path);
    }

    // `link.exe` is found by the Rust toolchain through the Visual Studio
    // installation, which does *not* put the Windows SDK's binaries on `PATH` —
    // so `rc.exe` is missing on a machine that links perfectly well. Look where
    // the SDK installs it, newest version first.
    let mut found: Vec<PathBuf> = Vec::new();
    for root in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(root) = env::var_os(root) else {
            continue;
        };
        let bin = PathBuf::from(root)
            .join("Windows Kits")
            .join("10")
            .join("bin");
        let Ok(versions) = fs::read_dir(bin) else {
            continue;
        };
        for version in versions.flatten() {
            for architecture in ["x64", "x86"] {
                let candidate = version.path().join(architecture).join("rc.exe");
                if candidate.is_file() {
                    found.push(candidate);
                }
            }
        }
    }
    // The version directories are named `10.0.<build>.0`, which sorts correctly
    // as text for any two SDKs from the same decade; an x64 compiler is also
    // sorted after the x86 one in the same version, which is the order wanted.
    found.sort();
    found.pop()
}
