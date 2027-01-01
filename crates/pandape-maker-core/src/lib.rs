//! PanDa PE core.
//!
//! Everything that is not pixels lives here: device discovery, partition
//! planning, image building, local-mode boot registration, QEMU simulation and
//! the Ventoy component upgrade path.
//!
//! The crate has **no third-party dependencies** and no UI dependency, so the
//! same logic is shared by the desktop front end and by the test suite.
//!
//! ## Platform split
//!
//! * Pure logic (planning, argument construction, parsing, colour maths,
//!   animation curves, configuration) compiles and is unit tested on any host.
//! * Anything that talks to Windows is behind [`cfg(windows)`]. Those modules
//!   declare the Win32 entry points they use by hand instead of pulling in a
//!   bindings crate, which keeps the dependency graph empty.

#![deny(clippy::todo)]

#[cfg(not(windows))]
compile_error!(
    "PanDa PE targets Windows only. Build with a *-windows-* target \
     (see rust-toolchain.toml and .github/workflows/build.yml)."
);

pub mod brand;
pub mod color;
pub mod error;
pub mod icon;
pub mod model;
pub mod motion;
pub mod notice;
pub mod settings;
pub mod tokens;
pub mod wide;

// --- Windows-facing modules ------------------------------------------------

pub mod archive;
pub mod chrome;
pub mod device;
pub mod disk;
pub mod elevation;
pub mod os;
pub mod paths;
pub mod process;
pub mod signature;

// --- Task builders (pure: they produce plans, they do not execute) ---------

pub mod custom;
pub mod driver_backup;
pub mod iso;
pub mod kernel;
pub mod job;
pub mod local;
pub mod partition;
pub mod payload;
pub mod qemu;
pub mod session;
pub mod ventoy;

mod json;

pub use error::{ErrorDef, Failure, Stage};
pub use model::*;
