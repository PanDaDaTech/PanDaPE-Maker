//! PanDa PE — the desktop entry point.
//!
//! Windows 7 SP1 is the floor. Anything older never reaches iced: the gate
//! runs first, tells the user in a native message box, and sends them to the
//! web site for the supported-system matrix. Doing this *before* the renderer
//! starts matters, because the failure on XP would otherwise be a crash inside
//! a window nobody can read.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dialog;
mod icons;
mod notice;
mod pages;
mod runner;
mod style;
mod theme;
mod widgets;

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
