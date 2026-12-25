//! PanDa PE — the desktop entry point (Rust + CPUI).
//!
//! Windows 7 SP1 is the floor. Anything older is told in a native message box
//! before the window is created; Windows 7 compatibility itself comes from
//! YY-Thunks linked in `build.rs`, not from a downgraded Rust toolchain.

// Subsystem is set once by `build.rs` via `/SUBSYSTEM:WINDOWS,6.01` (or
// `/SUBSYSTEM:CONSOLE` for unit tests) so link.exe never sees two conflicting
// `/SUBSYSTEM` flags.

mod app;
mod dialog;
mod icons;
mod kit;
mod notice;
mod theme;
mod views;

use panda_core::brand;
use panda_core::os;

fn main() {
    if let os::Verdict::TooOld(version) = os::startup_verdict() {
        dialog::message(
            os::unsupported_title(),
            &os::unsupported_message(version),
            true,
        );

        // "确定" is the only button on that box, so the click always means
        // "show me the alternative".
        os::open_url(brand::WEBSITE_URL);
        return;
    }

    if let Err(error) = app::run() {
        dialog::message(
            brand::PRODUCT_NAME,
            &format!("界面初始化失败：{error}"),
            true,
        );
    }
}
