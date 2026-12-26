//! PanDa PE — the desktop entry point (Rust + CPUI).
//!
//! Windows 7 SP1 is the floor. Anything older is told in a native message box
//! before the window is created; Windows 7 compatibility itself comes from
//! YY-Thunks linked in `build.rs`, not from a downgraded Rust toolchain.

// Keeps rustc's WinMain entry-point wrapper; `/SUBSYSTEM:WINDOWS` comes solely
// from this attribute (build.rs only supplies YY-Thunks' obj). The 6.1 version
// stamp is written into the PE optional header right after linking, the same
// bytes `editbin /SUBSYSTEM:WINDOWS,6.01` writes.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dialog;
mod icons;
mod kit;
mod motion;
mod notice;
mod theme;
mod views;

use pandape_maker_core::brand;
use pandape_maker_core::os;

fn main() {
    pandape_maker_core::chrome::ensure_dpi_aware();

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
