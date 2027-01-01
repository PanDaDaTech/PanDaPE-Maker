//! The CPUI application shell: window chrome, rail, island notices, custom
//! modal dialog layer, background jobs and wall-clock animations.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use cpui::{
    Align, App, AppControl, Appearance, Color, CursorIcon, Key, Options, Style, Theme, Ui,
    Waker, Window,
};

use pandape_maker_core::archive;
use pandape_maker_core::brand;
use pandape_maker_core::chrome;
use pandape_maker_core::custom::{self, Custom};
use pandape_maker_core::job::{self, Inputs};
use pandape_maker_core::kernel;
use pandape_maker_core::model::{JobKind, Section, ThemeMode, ToastKind};
use pandape_maker_core::motion as pmotion;
use pandape_maker_core::process;
use pandape_maker_core::session::{Dialog, Message as Core, Session, Toast, ToastAction};
use pandape_maker_core::tokens::metrics;
use pandape_maker_core::{os, paths, qemu};

use crate::dialog as native_dialog;
use crate::icons::{self, Glyph};
use crate::kit;
use crate::motion::{EASE_TAU, Ease, Spring};
use crate::notice;
use crate::theme::Skin;
use crate::views;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomView {
    Closed,
    Home,
    Appearance,
    Registry,
    Drivers,
}

#[derive(Debug)]
pub enum Action {
    Core(Core),
    Navigate(Section),
    Back,
    CustomView(CustomView),
    SaveCustomKernel,
    RevealPath(std::path::PathBuf),
    AddDriverPacks,
    ToggleSettingsAdvanced,
    BrowseIso,
    OpenUpdate,
    SaveLog,
    /// Follow through on a device/update offer: clear its filter if it carries
    /// an action, dismiss the notice, and switch straight to the related tab.
    AcceptToast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoticePhase {
    /// No unfolded pill on screen (a dismissed toast may still be fading out).
    Idle,
    /// Pill unfolded at header-right with entrance animation and countdown.
    Unfolded,
    /// Pill flying from header-right into its target Tab button in the rail.
    Folding,
    /// Pill has landed; the sidebar Tab row / badge dot carries the offer.
    Docked,
}

pub struct PanDaPeApp {
    pub session: Session,
    pub secure_boot: pandape_maker_core::signature::SecureBootState,
    pub settings_advanced_open: bool,
    pub settings_search: std::cell::RefCell<String>,
    pub efi_draft: std::cell::RefCell<String>,
    pub efi_draft_dirty: std::cell::Cell<bool>,
    pub custom_view: CustomView,
    pub history: Vec<Section>,

    rx: mpsc::Receiver<Core>,
    tx: mpsc::Sender<Core>,

    chrome_tries: u32,
    pending_minimize: bool,
    pending_close: bool,

    system_dark: bool,
    last_theme_poll: Instant,
    last_tick: Instant,
    last_frame: Instant,

    rail_w: Ease,
    page_fade: Ease,
    page_key: (Section, CustomView),
    /// `--demo-running[=usb|custom]` preview: cycles progress locally without running a job.
    demo_running: Option<JobKind>,
    demo_clock: f32,

    dialog_t: Ease,
    dialog_open_seen: bool,
    last_dialog: Option<Dialog>,

    notice_copy: Option<Toast>,
    notice_phase: NoticePhase,
    /// 0..1 unfold/fade progress driven by a critically damped spring.
    notice_arrive: Spring,
    /// 0..1 flight progress toward the target Tab button (1 = landed).
    notice_fold: Spring,
    notice_deadline: Option<Instant>,
    /// 0 = components at rest, 1 = yielded out of the island's way.
    island_yield: Spring,
    last_win_w: std::cell::Cell<f32>,
    scroll_reset: std::cell::Cell<bool>,
    /// Last laid-out rail row rectangles in window DIP, measured from layout.
    device_tab_rect: std::cell::Cell<Option<(f32, f32, f32, f32)>>,
    usb_tab_rect: std::cell::Cell<Option<(f32, f32, f32, f32)>>,
    about_tab_rect: std::cell::Cell<Option<(f32, f32, f32, f32)>>,

    last_theme: Option<Theme>,
}

/// Horizontal clearance around the island when testing component overlap.
pub const ISLAND_CLEAR_X: f32 = 8.0;
/// Vertical clearance above/below the island when testing component overlap.
pub const ISLAND_CLEAR_Y: f32 = 4.0;
/// Left header chrome reserve (Back 32 + gaps + icon tile 40 + title ~46 + air)
/// so a yielding search box never covers the page title or icon.
pub const HEADER_TITLE_RESERVE: f32 = 148.0;
/// Spring natural frequency (rad/s) for yielding and returning: ~0.4 s settle.
const ISLAND_YIELD_OMEGA: f32 = 20.0;

/// Island pill rectangle in window DIP coordinates: `(left, top, right, bottom)`.
/// Placed on the right of the page header band (below the title bar, never inside
/// the window title bar next to Minimize/Close), with its right edge aligned to
/// the card inner right margin line — the same right-hand slot line used by
/// trailing row controls such as 「显示所有设备」.
pub fn island_rect(win_w: f32, rail_w: f32) -> (f32, f32, f32, f32) {
    let pill_h = pmotion::pill_body_height();
    let content_left = kit::PAD_OUTER_X + rail_w + kit::GAP_RAIL_CONTENT;
    let right = (win_w - kit::PAD_OUTER_X - kit::SCROLLBAR_SLOT - kit::CARD_PX)
        .max(content_left + metrics::ISLAND_WIDTH);
    let left = (right - metrics::ISLAND_WIDTH).max(content_left);
    let top = metrics::TITLEBAR_HEIGHT
        + kit::PAGE_TOP_PAD
        + (kit::PAGE_HEADER_H - pill_h) * 0.5;
    (left, top, left + metrics::ISLAND_WIDTH, top + pill_h)
}

/// Influence zone in which a component counts as affected by the island.
pub fn island_influence_rect(win_w: f32, rail_w: f32) -> (f32, f32, f32, f32) {
    let (l, t, r, b) = island_rect(win_w, rail_w);
    (
        (l - ISLAND_CLEAR_X).max(0.0),
        (t - ISLAND_CLEAR_Y).max(0.0),
        r + ISLAND_CLEAR_X,
        b + ISLAND_CLEAR_Y,
    )
}

/// Pure search-box placement `(dx, dy, width)` in window coordinates:
/// at rest it sits at `content_right - box_w` (its original spot); while it
/// overlaps `zone` it glides into the horizontal centre of the free gap between
/// the page title (`HEADER_TITLE_RESERVE`) and the island, narrowing slightly if
/// an expanded sidebar leaves that gap narrower than the resting box.
pub fn search_box_placement_geom(
    progress: f32,
    box_w: f32,
    box_h: f32,
    content_left: f32,
    content_right: f32,
    zone: (f32, f32, f32, f32),
) -> (f32, f32, f32) {
    let rest_y = metrics::TITLEBAR_HEIGHT
        + kit::PAGE_TOP_PAD
        + (kit::PAGE_HEADER_H - box_h) * 0.5;
    let rest_x = content_right - box_w;
    let rest = (rest_x, rest_y, content_right, rest_y + box_h);
    if !rects_overlap(rest, zone) {
        return (0.0, 0.0, box_w);
    }
    let t = progress.clamp(0.0, 1.0);
    let free_l = content_left + HEADER_TITLE_RESERVE;
    let free_r = zone.0 - 8.0;
    let avail_w = (free_r - free_l).max(80.0);
    let target_w = box_w.min(avail_w);
    let target_x = free_l + (free_r - free_l - target_w) * 0.5;
    let cur_w = box_w + (target_w - box_w) * t;
    let (avoid_dx, dy) = yield_offset(t, rest, (target_x, rest_y), zone);
    // The title column is `w_fill`, so a row child of width `cur_w` lays out at
    // `content_right - cur_w` before its offset is applied.
    let layout_dx = avoid_dx + (cur_w - box_w);
    (layout_dx, dy, cur_w)
}

pub fn rects_overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 < b.2 && a.2 > b.0 && a.1 < b.3 && a.3 > b.1
}

/// Pure avoidance rule: offset a component from `rest` toward `target_pos`
/// scaled by `progress` (0..=1) only when `rest` overlaps `zone`.
pub fn yield_offset(
    progress: f32,
    rest: (f32, f32, f32, f32),
    target_pos: (f32, f32),
    zone: (f32, f32, f32, f32),
) -> (f32, f32) {
    if rects_overlap(rest, zone) {
        let t = progress.clamp(0.0, 1.0);
        ((target_pos.0 - rest.0) * t, (target_pos.1 - rest.1) * t)
    } else {
        (0.0, 0.0)
    }
}

pub fn run() -> Result<(), String> {
    let mut app = PanDaPeApp::new();
    let brand_bitmap = icons::brand_bitmap();
    let light = Skin::new(ThemeMode::Light, app.session.prefs.hue, app.session.prefs.corner_scale)
        .cpui_theme(true);
    let dark = Skin::new(ThemeMode::Dark, app.session.prefs.hue, app.session.prefs.corner_scale)
        .cpui_theme(true);

    let (width, height) = match chrome::work_area() {
        Some((aw, ah)) => (
            chrome::fit_to(metrics::WINDOW_W, metrics::WINDOW_MIN_W, aw),
            chrome::fit_to(metrics::WINDOW_H, metrics::WINDOW_MIN_H, ah),
        ),
        None => (metrics::WINDOW_W, metrics::WINDOW_H),
    };
    // Start with the rail width already at its preference rather than sliding
    // in from a default width on first launch.
    app.rail_w.snap(if app.session.prefs.sidebar_folded {
        metrics::SIDEBAR_FOLDED
    } else {
        metrics::SIDEBAR_WIDTH
    });

    let options = Options::new(brand::PRODUCT_NAME)
        .size(width, height)
        // Fixed-size window: manual edge resizing is disabled, matching the
        // disabled maximise button and the removed windowWidth/windowHeight keys.
        .resizable(false)
        .centered()
        .decorations(false)
        // Layered per-pixel alpha presentation: skips CPUI's keep_sizing_frame
        // subclass (whose WS_THICKFRAME draws a full Aero glass frame on Win7)
        // and paints no DWM non-client border on any system. The root stack
        // paints an opaque background over every pixel; edge resizing is
        // handled by CPUI from inside the window edges.
        .transparent(true)
        .icon(brand_bitmap)
        .fonts(Skin::font_set())
        .themes(light, dark)
        .appearance(Appearance::Light);

    cpui::run(options, app).map_err(|e| e.to_string())
}

impl PanDaPeApp {
    pub fn new() -> Self {
        let mut session = Session::new();
        // Optional preview flag: `--demo-toast=device|ventoy|maker|general` raises
        // a sample island notice right away so its entrance, docking/exit motion
        // and Tab landing can be checked without plugging in a drive or update.
        for arg in std::env::args() {
            let Some(value) = arg.strip_prefix("--demo-toast=") else { continue };
            let (kind, text, action) = match value {
                "device" => (
                    ToastKind::Device,
                    "移动硬盘「SanDisk Ultra SSD 512G」被过滤隐藏".to_string(),
                    Some(pandape_maker_core::session::ToastAction::ShowAllDevices),
                ),
                "ventoy" => (ToastKind::Ventoy, "Ventoy 组件有新版本".to_string(), None),
                "maker" => (ToastKind::Maker, "PanDa PE Maker 有新版本".to_string(), None),
                _ => (ToastKind::General, "日志已导出".to_string(), None),
            };
            session.raise(kind, text, false, action);
        }
        let secure_boot = pandape_maker_core::signature::secure_boot_state();
        // Temporary debug entry: `PanDaPE-Maker.exe --custom-preview` opens the
        // custom-UI pages directly and suppresses aria2c kernel downloads so the
        // layout can be reviewed before aria2c / download lists are dropped in.
        let custom_preview = std::env::args().any(|arg| arg == "--custom-preview");
        let explicit_view = std::env::args().find_map(|arg| {
            let v = arg.strip_prefix("--custom-view=")?;
            match v {
                "home" => Some(CustomView::Home),
                "appearance" => Some(CustomView::Appearance),
                "registry" => Some(CustomView::Registry),
                "drivers" => Some(CustomView::Drivers),
                _ => None,
            }
        });
        let initial_custom = explicit_view.unwrap_or(if custom_preview {
            CustomView::Home
        } else {
            CustomView::Closed
        });
        if initial_custom != CustomView::Closed {
            session.section = Section::Custom;
        }

        // Preview flag: `--demo-running` / `--demo-running=usb` previews the U 盘
        // making progress screen, `--demo-running=custom` previews the kernel-pack
        // progress screen. Cycles locally on the UI thread; never touches a disk.
        let demo_job = std::env::args().find_map(|arg| match arg.as_str() {
            "--demo-running" | "--demo-running=usb" => Some(JobKind::Create),
            "--demo-running=custom" => Some(JobKind::Customize),
            _ => None,
        });
        if let Some(job) = demo_job {
            session.section = if job == JobKind::Customize { Section::Custom } else { Section::Usb };
            let params = if job == JobKind::Customize {
                vec![
                    ("底本".to_string(), "内置原版 boot.wim".to_string()),
                    ("输出".to_string(), session.custom.clean_output_name()),
                ]
            } else {
                vec![
                    ("目标设备".to_string(), "金士顿 DTX (E:)".to_string()),
                    ("制作模式".to_string(), "双分区".to_string()),
                    ("文件系统".to_string(), "FAT32".to_string()),
                    ("U 盘卷标".to_string(), "PanDaPE".to_string()),
                ]
            };
            session.screen = pandape_maker_core::session::Screen::Running(pandape_maker_core::session::Running {
                job,
                percent: 0.12,
                remaining: "正在准备…".to_string(),
                params,
            });
        }
        let system_dark = os::system_prefers_dark();
        let (tx, rx) = mpsc::channel();
        let initial_w = if session.prefs.sidebar_folded {
            metrics::SIDEBAR_FOLDED
        } else {
            metrics::SIDEBAR_WIDTH
        };
        let section = session.section;
        let efi_initial = session.prefs.efi_size_mib.to_string();
        Self {
            session,
            secure_boot,
            settings_advanced_open: false,
            settings_search: std::cell::RefCell::new(String::new()),
            efi_draft: std::cell::RefCell::new(efi_initial),
            efi_draft_dirty: std::cell::Cell::new(false),
            custom_view: initial_custom,
            history: Vec::new(),
            rx,
            tx,
            chrome_tries: 0,
            pending_minimize: false,
            pending_close: false,
            system_dark,
            last_theme_poll: Instant::now(),
            last_tick: Instant::now(),
            last_frame: Instant::now(),
            rail_w: Ease::new(initial_w, EASE_TAU, 0.4),
            page_fade: Ease::fade(),
            page_key: (section, initial_custom),
            demo_running: demo_job,
            demo_clock: 0.0,
            dialog_t: Ease::new(0.0, EASE_TAU, 0.004),
            dialog_open_seen: false,
            last_dialog: None,
            notice_copy: None,
            notice_phase: NoticePhase::Idle,
            notice_arrive: Spring::new(0.0, 20.0, 0.003),
            notice_fold: Spring::new(0.0, 13.0, 0.003),
            notice_deadline: None,
            island_yield: Spring::new(0.0, ISLAND_YIELD_OMEGA, 0.003),
            last_win_w: std::cell::Cell::new(metrics::WINDOW_W),
            scroll_reset: std::cell::Cell::new(false),
            device_tab_rect: std::cell::Cell::new(None),
            usb_tab_rect: std::cell::Cell::new(None),
            about_tab_rect: std::cell::Cell::new(None),
            last_theme: None,
        }
    }

    /// Content column horizontal span `(left, right)` in window DIP coordinates.
    pub fn content_bounds_x(&self) -> (f32, f32) {
        let win_w = self.last_win_w.get();
        let rail_w = self.rail_w.current.clamp(metrics::SIDEBAR_FOLDED, metrics::SIDEBAR_WIDTH);
        let left = kit::PAD_OUTER_X + rail_w + kit::GAP_RAIL_CONTENT;
        (left, win_w - kit::PAD_OUTER_X)
    }

    /// Search box header placement `(dx, dy, width)` for `views::settings_header`.
    pub fn search_box_placement(&self, box_w: f32, box_h: f32) -> (f32, f32, f32) {
        let (content_left, content_right) = self.content_bounds_x();
        let win_w = self.last_win_w.get();
        let rail_w = self.rail_w.current.clamp(metrics::SIDEBAR_FOLDED, metrics::SIDEBAR_WIDTH);
        search_box_placement_geom(
            self.island_yield.current,
            box_w,
            box_h,
            content_left,
            content_right,
            island_influence_rect(win_w, rail_w),
        )
    }

    /// Window-DIP rectangle `(left, top, right, bottom)` of the sidebar Tab button
    /// a docking toast flies into and lands on. `None` when the kind has no
    /// related Tab button (General -> exit animation only) or the rail row is
    /// not currently laid out (e.g. running screen hides the rail).
    fn dock_target_rect(&self, kind: ToastKind) -> Option<(f32, f32, f32, f32)> {
        let (l, t, r, b) = match kind {
            ToastKind::Device => self.device_tab_rect.get()?,
            ToastKind::Ventoy => self.usb_tab_rect.get()?,
            ToastKind::Maker => self.about_tab_rect.get()?,
            ToastKind::General => return None,
        };
        if r - l >= 24.0 && b - t >= 24.0 {
            Some((l, t, r, b))
        } else {
            None
        }
    }

    fn clear_tab_rects(&self) {
        self.device_tab_rect.set(None);
        self.usb_tab_rect.set(None);
        self.about_tab_rect.set(None);
    }

    pub fn skin(&self) -> Skin {
        let mode = self.session.prefs.theme.resolve(self.system_dark);
        Skin::new(mode, self.session.prefs.hue, self.session.prefs.corner_scale)
    }

    fn remember(&mut self, to: Section) {
        let from = self.session.section;
        if from == to {
            return;
        }
        if let Some(position) = self.history.iter().position(|page| *page == to) {
            self.history.truncate(position);
        }
        self.history.push(from);
        if self.history.len() > 16 {
            self.history.remove(0);
        }
    }

    fn dispatch_core(&mut self, msg: Core, waker: &Waker) {
        let is_progress = matches!(msg, Core::Progress { .. } | Core::DriverBackupProgress { .. });
        let effects = self.session.update(msg);
        if !is_progress {
            self.session.builtin_kernel_present = paths::boot_wim().is_file();
            if self.session.section == Section::Custom && self.custom_view == CustomView::Closed {
                self.custom_view = CustomView::Home;
            } else if self.session.section != Section::Custom && self.custom_view != CustomView::Closed {
                self.custom_view = CustomView::Closed;
            }
        }
        self.apply_effects(effects, waker);
    }

    fn apply_effects(&mut self, effects: Vec<pandape_maker_core::session::Effect>, waker: &Waker) {
        use pandape_maker_core::session::Effect;
        for effect in effects {
            match effect {
                Effect::Run(kind) => self.spawn_job(kind, waker.clone()),
                Effect::Simulate(mode) => self.simulate(mode),
                Effect::Reveal(path) => {
                    if !process::reveal(&path) {
                        self.toast("无法打开该位置", true);
                    }
                }
                Effect::OpenUrl(url) => {
                    let _ = os::open_url(url);
                }
                Effect::Copy(contents) => {
                    let copied = os::set_clipboard(&contents);
                    self.toast(
                        if copied { "错误码已复制到剪贴板" } else { "复制失败，请手动选择后复制" },
                        !copied,
                    );
                }
                Effect::SavePreferences => {
                    let _ = self.session.store.save_preferences(&self.session.prefs);
                }
                Effect::SaveState => {
                    let _ = self.session.store.save_state(&self.session.state);
                }
                Effect::Rescan => self.session.rescan(),
                Effect::QuerySignature => {
                    let tx = self.tx.clone();
                    let waker = waker.clone();
                    thread::spawn(move || {
                        let report = pandape_maker_core::signature::run();
                        if tx.send(Core::SignatureReported(Box::new(report))).is_ok() {
                            waker.wake();
                        }
                    });
                }
                Effect::LoadHostDrivers { include_system } => {
                    let tx = self.tx.clone();
                    let waker = waker.clone();
                    thread::spawn(move || {
                        let result = pandape_maker_core::driver_backup::list_system_drivers(include_system);
                        if tx.send(Core::HostDriversLoaded(result)).is_ok() {
                            waker.wake();
                        }
                    });
                }
                Effect::ExportHostDrivers { class_names, include_system, dest_dir } => {
                    let tx = self.tx.clone();
                    let waker = waker.clone();
                    thread::spawn(move || {
                        let tx_p = tx.clone();
                        let waker_p = waker.clone();
                        let mut report = move |p: pandape_maker_core::job::Progress| {
                            let _ = tx_p.send(Core::DriverBackupProgress { percent: p.percent, remaining: p.caption });
                            waker_p.wake();
                        };
                        let result = pandape_maker_core::driver_backup::export_to_7z(
                            &class_names,
                            include_system,
                            &dest_dir,
                            &mut report,
                        );
                        if tx.send(Core::DriverBackupDone(result)).is_ok() {
                            waker.wake();
                        }
                    });
                }
                Effect::Taskbar(state) => notice::set_progress(state),
                Effect::Notify(notice) => notice::notify(&notice),
                Effect::Minimize => self.pending_minimize = true,
                Effect::Close => self.pending_close = true,
            }
        }
    }

    fn simulate(&mut self, mode: qemu::BootMode) {
        let Some(device) = self.session.selected_device() else {
            self.toast("请先选择一个 U 盘", true);
            return;
        };
        let request = qemu::SimulationRequest::new(device.physical_disk, mode);
        match qemu::command(&request, &paths::qemu_executable()) {
            Ok(spec) => {
                let outcome = process::spawn_detached(&spec);
                if !outcome.started {
                    self.toast("无法启动模拟器", true);
                }
            }
            Err(problem) => {
                let failure = problem.failure();
                self.toast(format!("{}（{}）", failure.def.title, failure.code()), true);
            }
        }
    }

    fn toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.session.raise(ToastKind::General, text, is_error, None);
    }

    fn spawn_job(&self, kind: JobKind, waker: Waker) {
        let preferences = self.session.prefs.clone();
        let state = self.session.state.clone();
        let device = self.session.selected_device().cloned();
        let custom = self.session.custom.clone();
        let tx = self.tx.clone();

        enum Work {
            Job(job::Request),
            Custom(Box<custom::Write>, Box<Custom>),
            Fetch(String, std::path::PathBuf),
        }

        thread::spawn(move || {
            let send = |msg: Core| {
                if tx.send(msg).is_ok() {
                    waker.wake();
                }
            };
            let inputs = Inputs {
                preferences: &preferences,
                state: &state,
                device: device.as_ref(),
            };

            let work = if kind == JobKind::FetchKernel {
                match kernel::blocker() {
                    Some(failure) => {
                        send(Core::Failed { code: failure.code(), win32: failure.context.win32 });
                        return;
                    }
                    None => Work::Fetch(kernel::source().unwrap_or_default(), kernel::target()),
                }
            } else if kind == JobKind::Customize {
                let name = custom.clean_output_name();
                let write = custom::Write::bundled(&name);
                match custom::blocker(&write, &custom) {
                    Some(failure) => {
                        send(Core::Failed { code: failure.code(), win32: failure.context.win32 });
                        return;
                    }
                    None => Work::Custom(Box::new(write), Box::new(custom)),
                }
            } else {
                match job::build(kind, &inputs) {
                    Ok(request) => Work::Job(request),
                    Err(failure) => {
                        send(Core::Failed { code: failure.code(), win32: failure.context.win32 });
                        return;
                    }
                }
            };

            enum Done {
                Plain,
                CustomKernel(String),
            }

            let outcome: Result<Done, pandape_maker_core::error::Failure> = {
                let mut report = |progress: job::Progress| {
                    send(Core::Progress { percent: progress.percent, remaining: progress.caption });
                };
                match &work {
                    Work::Job(request) => job::execute(request, &mut report).map(|_| Done::Plain),
                    Work::Custom(write, custom) => custom::write(write, custom, &mut report).map(|path| {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| custom.clean_output_name());
                        Done::CustomKernel(name)
                    }),
                    Work::Fetch(url, target) => kernel::fetch(url, target, &mut report).map(|_| Done::Plain),
                }
            };

            match outcome {
                Ok(Done::Plain) => send(Core::Succeeded),
                Ok(Done::CustomKernel(name)) => send(Core::CustomSaved(name)),
                Err(failure) => send(Core::Failed { code: failure.code(), win32: failure.context.win32 }),
            }
        });
    }

    fn handle_action(&mut self, action: Action, waker: &Waker) {
        match action {
            Action::Core(msg) => self.dispatch_core(msg, waker),
            Action::Navigate(to) => {
                self.remember(to);
                self.custom_view = if to == Section::Custom { CustomView::Home } else { CustomView::Closed };
                if to == Section::Custom {
                    self.dispatch_core(Core::RefreshCustomFiles, waker);
                }
                self.dispatch_core(Core::Navigate(to), waker);
            }
            Action::Back => match self.custom_view {
                CustomView::Closed => {
                    let to = self.history.pop().unwrap_or(Section::Home);
                    self.dispatch_core(Core::Navigate(to), waker);
                }
                CustomView::Home => {
                    let to = self.history.pop().unwrap_or(Section::Home);
                    self.custom_view = if to == Section::Custom { CustomView::Home } else { CustomView::Closed };
                    self.dispatch_core(Core::Navigate(to), waker);
                }
                _ => self.custom_view = CustomView::Home,
            },
            Action::CustomView(view) => {
                self.custom_view = view;
                if view != CustomView::Closed {
                    self.dispatch_core(Core::RefreshCustomFiles, waker);
                    if self.session.section != Section::Custom {
                        self.remember(Section::Custom);
                        self.custom_view = view;
                        self.dispatch_core(Core::Navigate(Section::Custom), waker);
                        self.custom_view = view;
                    }
                }
            }
            Action::SaveCustomKernel => {
                let name = self.session.custom.clean_output_name();
                self.session.custom.output_name = name.clone();
                let write = custom::Write::bundled(&name);
                if let Some(failure) = custom::blocker(&write, &self.session.custom) {
                    let detail = failure
                        .context
                        .detail
                        .clone()
                        .unwrap_or_else(|| failure.def.title.to_string());
                    self.toast(detail, true);
                    return;
                }
                let _ = self.session.custom.save(self.session.store.directory());
                self.dispatch_core(Core::Customize, waker);
            }
            Action::RevealPath(path) => {
                if path.is_dir() {
                    if !process::reveal(&path) {
                        self.toast("无法打开该位置", true);
                    }
                } else if let Some(parent) = path.parent() {
                    if !process::reveal(parent) {
                        self.toast("无法打开该位置", true);
                    }
                }
            }
            Action::AddDriverPacks => {
                let picked = native_dialog::open_driver_packs("添加驱动包到内置目录");
                if !picked.is_empty() {
                    let dest = self.session.store.directory().join("drivers").join("builtin");
                    match pandape_maker_core::driver_backup::copy_driver_sources(&picked, &dest) {
                        Ok(n) if n > 0 => {
                            self.session.refresh_custom_snapshot();
                            self.toast(format!("已添加 {n} 个驱动包到内置目录"), false);
                        }
                        Ok(_) => self.toast("请选择 .7z/.zip/.cab/.rar 压缩包或含 INF 的驱动文件夹", true),
                        Err(err) => self.toast(format!("添加驱动失败：{err}"), true),
                    }
                }
            }
            Action::ToggleSettingsAdvanced => {
                self.settings_advanced_open = !self.settings_advanced_open;
            }
            Action::BrowseIso => {
                let suggested = self.session.prefs.iso_output.clone();
                if let Some(path) = native_dialog::save_file("选择输出位置", "ISO 映像", "*.iso", &suggested) {
                    let value = path.to_string_lossy().into_owned();
                    if !value.trim().is_empty() {
                        self.dispatch_core(Core::SetIsoOutput(value), waker);
                    }
                }
            }
            Action::OpenUpdate => {
                let effects = self.session.open_update();
                self.apply_effects(effects, waker);
            }
            Action::AcceptToast => {
                self.dispatch_core(Core::AcceptToast, waker);
            }
            Action::SaveLog => {
                let dir = self.session.store.log_dir();
                let name = format!("PanDaPE_日志_{}.zip", os::timestamp_compact());
                let suggested = dir.join(&name).to_string_lossy().into_owned();
                if let Some(path) = native_dialog::save_file("保存日志", "日志压缩包", "*.zip", &suggested) {
                    match archive::export_log_to(
                        &self.session.store,
                        &self.session.prefs,
                        &self.session.state,
                        &path,
                    ) {
                        Ok(saved) => {
                            let target_dir = saved
                                .parent()
                                .map(|p| p.to_path_buf())
                                .unwrap_or_else(|| dir.clone());
                            self.session.last_saved_log_dir = Some(target_dir);
                            let file_name = saved
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or(name);
                            self.session.raise(
                                ToastKind::General,
                                format!("日志已保存：{file_name}"),
                                false,
                                Some(ToastAction::RevealSavedLogDir),
                            );
                        }
                        Err(error) => self.toast(format!("保存日志失败：{error}"), true),
                    }
                }
            }
        }
    }

    fn step_clocks(&mut self, now: Instant, dt: f32, waker: &Waker) {
        let messages: Vec<Core> = self.rx.try_iter().collect();
        for msg in messages {
            self.dispatch_core(msg, waker);
        }

        if let Some(job) = self.demo_running {
            if let pandape_maker_core::session::Screen::Running(r) = &mut self.session.screen {
                self.demo_clock += dt;
                let cycle = (self.demo_clock % 16.0) as f32 / 16.0;
                let stages = if job == JobKind::Customize {
                    ["解包原版内核到临时目录", "挂载并导入离线注册表", "写入组件与内置驱动", "压缩离线注册表", "封装新内核镜像"]
                } else {
                    ["正在分区并格式化磁盘", "正在写入 EFI 证书与引导", "正在拷贝 PE 内核文件", "正在配置 BCD 启动项", "正在校验写入结果"]
                };
                r.percent = 0.02 + 0.96 * cycle;
                let idx = ((cycle * 5.0).floor() as usize).min(stages.len() - 1);
                r.remaining = format!("{}…", stages[idx]);
            } else {
                self.demo_running = None;
            }
        }

        if now.duration_since(self.last_tick) >= Duration::from_secs(1) {
            self.last_tick = now;
            // 驱动页：自动加载本机驱动列表（首次）并自动识别目录里新放入/删掉的驱动包。
            let need_list = self.custom_view == CustomView::Drivers
                && !self.session.host_drivers_loading
                && !self.session.driver_backup_running
                && self.session.host_drivers.is_empty()
                && self.session.host_drivers_error.is_none();
            if need_list {
                self.dispatch_core(Core::LoadHostDrivers, waker);
            }
            let dirs_dirty = self.custom_view == CustomView::Drivers
                && !self.session.driver_backup_running
                && self.session.custom_driver_dirs_dirty();
            if dirs_dirty {
                self.dispatch_core(Core::RefreshCustomFiles, waker);
            }
            let waiting = self
                .session
                .dialog
                .as_ref()
                .is_some_and(|d| matches!(d, Dialog::Confirm(c) if c.is_waiting()));
            if waiting {
                self.dispatch_core(Core::CountdownTick, waker);
            }
        }

        if now.duration_since(self.last_theme_poll) >= Duration::from_secs(2) {
            self.last_theme_poll = now;
            self.system_dark = os::system_prefers_dark();
            if chrome::device_change_seen() {
                self.dispatch_core(Core::RefreshDevices, waker);
            }
        }

        // Animations are always on (the switch was removed; motion is default).
        let target_w = if self.session.prefs.sidebar_folded {
            metrics::SIDEBAR_FOLDED
        } else {
            metrics::SIDEBAR_WIDTH
        };
        self.rail_w.set_target(target_w);
        self.rail_w.step(dt);

        // Page fade on navigation / custom view change.
        let key = (self.session.section, self.custom_view);
        if key != self.page_key {
            self.page_key = key;
            self.page_fade.snap(0.2);
            self.page_fade.set_target(1.0);
            self.scroll_reset.set(true);
        } else {
            self.page_fade.set_target(1.0);
            self.page_fade.step(dt);
        }

        // Dialog scrim fade.
        if self.session.dialog.is_some() {
            self.last_dialog = self.session.dialog.clone();
            self.dialog_t.set_target(1.0);
            if !self.dialog_open_seen {
                self.dialog_open_seen = true;
                self.dialog_t.snap(0.0);
            }
            self.dialog_t.step(dt);
        } else {
            self.dialog_open_seen = false;
            self.dialog_t.set_target(0.0);
            self.dialog_t.step(dt);
            if !self.dialog_t.running() && self.dialog_t.current <= 0.01 {
                self.last_dialog = None;
            }
        }

        self.step_notice(now, dt);
    }

    fn step_notice(&mut self, now: Instant, dt: f32) {
        // 灵动通知常驻显示，不设总开关；细分类目在 session.raise 处过滤。
        let wanted = self.session.toast.clone();

        let same = match (&wanted, &self.notice_copy) {
            (Some(a), Some(b)) => {
                a.text == b.text
                    && a.is_error == b.is_error
                    && a.kind == b.kind
                    && a.action == b.action
            }
            _ => false,
        };

        let restarting = self.notice_phase == NoticePhase::Idle && self.notice_arrive.target == 0.0;
        if let Some(toast) = &wanted {
            if !same || restarting {
                self.notice_copy = Some(toast.clone());
                self.notice_phase = NoticePhase::Unfolded;
                self.notice_fold.snap(0.0);
                self.notice_arrive.snap(0.0);
                self.notice_arrive.set_target(1.0);
                self.notice_deadline = self
                    .session
                    .prefs
                    .notice_timeout
                    .seconds()
                    .map(|s| now + Duration::from_secs_f32(s));
            }
        } else if self.notice_phase != NoticePhase::Idle {
            // Dismissed, answered or navigated away: stop flight and exit cleanly.
            self.notice_phase = NoticePhase::Idle;
            self.notice_deadline = None;
            self.notice_fold.set_target(0.0);
            self.notice_arrive.set_target(0.0);
        }

        if self.notice_phase == NoticePhase::Unfolded {
            if self.session.dialog.is_some() {
                // Pause the auto-fold countdown while a modal dialog is open so
                // the notification never expires unseen behind a dialog.
                if let Some(deadline) = self.notice_deadline.as_mut() {
                    *deadline += Duration::from_secs_f32(dt);
                }
            } else if let Some(deadline) = self.notice_deadline {
                if now >= deadline {
                    self.notice_deadline = None;
                    let kind = self
                        .notice_copy
                        .as_ref()
                        .map(|t| t.kind)
                        .unwrap_or(ToastKind::General);
                    if kind.docks() && self.dock_target_rect(kind).is_some() {
                        self.notice_phase = NoticePhase::Folding;
                        self.notice_fold.set_target(1.0);
                    } else {
                        // No related Tab button (or rail hidden): exit animation only.
                        let _ = self.session.update(Core::DismissToast);
                        self.notice_phase = NoticePhase::Idle;
                        self.notice_fold.set_target(0.0);
                        self.notice_arrive.set_target(0.0);
                    }
                }
            }
        }

        if self.notice_phase == NoticePhase::Folding {
            let target_ok = self
                .notice_copy
                .as_ref()
                .is_some_and(|t| self.dock_target_rect(t.kind).is_some());
            if !target_ok {
                self.notice_phase = NoticePhase::Idle;
                self.notice_fold.set_target(0.0);
                self.notice_arrive.set_target(0.0);
            }
        }

        // Yield while unfolded (and during the first part of the flight so the
        // returning search box never crosses the departing island); then return.
        let yielding = self.notice_phase == NoticePhase::Unfolded
            || (self.notice_phase == NoticePhase::Folding && self.notice_fold.current < 0.35);
        self.island_yield.set_target(if yielding { 1.0 } else { 0.0 });
        self.island_yield.step(dt);

        self.notice_arrive.step(dt);
        self.notice_fold.step(dt);

        // Flight complete: the persistent Tab row / badge dot in the rail now
        // carries the offer; the floating pill is retired without a pop.
        // `notice_copy` is kept so `same` stays true while `session.toast` is
        // still active — clearing it here would look like a brand-new toast on
        // the very next frame and re-open the pill in an endless loop.
        if self.notice_phase == NoticePhase::Folding
            && !self.notice_fold.running()
            && self.notice_fold.current >= 0.995
        {
            self.notice_fold.snap(1.0);
            self.notice_phase = NoticePhase::Docked;
            self.notice_arrive.snap(0.0);
        }

        if self.notice_phase == NoticePhase::Idle
            && self.notice_arrive.current <= 0.01
            && !self.notice_arrive.running()
        {
            self.notice_copy = None;
        }
    }

    fn title_bar(&self, ui: &mut Ui<'_>, out: &mut Vec<Action>, skin: Skin) {
        ui.row()
            .w_fill()
            .h(metrics::TITLEBAR_HEIGHT)
            .pl(20)
            .pr(8)
            .items_center()
            .gap(10)
            .children(|ui| {
                if kit::icon_button(ui, Glyph::Sidebar, 32.0, 19.0, skin.t60(), skin) {
                    out.push(Action::Core(Core::ToggleSidebarFold));
                }

                ui.row()
                    .w_fill()
                    .h(metrics::TITLEBAR_HEIGHT)
                    .items_center()
                    .gap(10)
                    .drag_window()
                    .children(|ui| {
                        ui.container(
                            Style::row()
                                .size(metrics::LOGO_TILE, metrics::LOGO_TILE)
                                .items_center()
                                .justify_center()
                                .bg(skin.primary())
                                .rounded(skin.radius(8.0)),
                        )
                        .children(|ui| {
                            kit::two_tone_icon(ui, Glyph::Panda, metrics::LOGO_GLYPH, skin.on_primary(), skin.primary());
                        });
                        ui.text(brand::PRODUCT_NAME).text_size(15).text_color(skin.t90());
                    });

                if kit::chrome_button(ui, Glyph::Minimize, false, skin) {
                    out.push(Action::Core(Core::Minimize));
                }
                if kit::chrome_button(ui, Glyph::Close, true, skin) {
                    out.push(Action::Core(Core::Close));
                }
            });
    }
}

impl App for PanDaPeApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        kit::set_animations_enabled(true);
        if self.chrome_tries < 60 {
            self.chrome_tries += 1;
            let applied = chrome::adopt();
            if applied.window_found && applied.maximise_disabled {
                self.chrome_tries = 60;
            }
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.05);
        self.last_frame = now;

        let waker = ui.waker();
        self.step_clocks(now, dt, &waker);

        let skin = self.skin();
        let theme = skin.cpui_theme(true);
        if self.last_theme.as_ref() != Some(&theme) {
            ui.set_theme(theme);
            self.last_theme = Some(theme);
        }

        let has_modal = self.session.dialog.is_some();
        let mut out: Vec<Action> = Vec::new();
        let app_view: &PanDaPeApp = self;

        ui.stack().w_fill().h_fill().bg(skin.page()).children(|ui| {
            let win_w = ui.available_width();
            app_view.last_win_w.set(win_w);
            // Base window layout.
            ui.container(Style::column().w_fill().h_fill().bg(skin.page())).children(|ui| {
                app_view.title_bar(ui, &mut out, skin);

                let busy = app_view.session.screen != pandape_maker_core::session::Screen::Idle;
                ui.container(
                    Style::row()
                        .w_fill()
                        .h_fill()
                        .px(kit::PAD_OUTER_X)
                        .pt(kit::PAGE_TOP_PAD)
                        .pb(metrics::BODY_PADDING)
                        .gap(kit::GAP_RAIL_CONTENT)
                        .items_stretch(),
                )
                .children(|ui| {
                    if !busy {
                        rail_view(ui, app_view, skin, &mut out);
                    } else {
                        app_view.clear_tab_rects();
                    }

                    ui.container(Style::column().w_fill().h_fill().gap(kit::GAP_SECTION)).children(|ui| {
                        match &app_view.session.screen {
                            pandape_maker_core::session::Screen::Idle => {
                                views::page_header(ui, app_view, skin, &mut out);
                                let page_fade = app_view.page_fade.current.clamp(0.0, 1.0);
                                let reset_scroll = self.scroll_reset.replace(false);
                                let (_, scroll_resp) = ui.scroll()
                                    .w_fill()
                                    .h_fill()
                                    .opacity(page_fade)
                                    .children_with_response(|ui| {
                                        ui.column()
                                            .w_fill()
                                            .gap(kit::GAP_SECTION)
                                            .pr(kit::SCROLLBAR_SLOT)
                                            .pb(4)
                                            .offset(0.0, (1.0 - page_fade) * 6.0)
                                            .children(|ui| {
                                                if app_view.custom_view != CustomView::Closed {
                                                    views::custom_body(ui, app_view, skin, &mut out);
                                                } else {
                                                    views::section_body(ui, app_view, skin, &mut out);
                                                }
                                            });
                                    });
                                if reset_scroll {
                                    ui.set_scroll_offset(&scroll_resp, 0.0);
                                }
                                if views::has_footer(app_view) {
                                    views::footer_bar(ui, app_view, skin, &mut out);
                                }
                            }
                            pandape_maker_core::session::Screen::Running(r) => {
                                views::running(ui, r, skin, &mut out)
                            }
                            pandape_maker_core::session::Screen::Done(d) => {
                                views::done(ui, d, skin, &mut out)
                            }
                            pandape_maker_core::session::Screen::Failed(b) => {
                                views::failed(ui, b, skin, &mut out)
                            }
                        }
                    });
                });
            });

            // Custom modal dialog overlay (scrim + centered 520px card).
            draw_dialog_overlay(ui, app_view, skin, &mut out);

            // Island notice is drawn LAST so it floats above every layer in the
            // window, including the modal scrim: an open dialog must never dim
            // the notice or swallow clicks on its action / close buttons.
            draw_island_pill(ui, app_view, skin, &mut out, win_w);
        });

        if has_modal && ui.take_key(Key::Escape) {
            out.push(Action::Core(Core::DismissDialog));
        }

        let had_actions = !out.is_empty();
        for action in out {
            self.handle_action(action, &waker);
        }

        // Window minimize/close must run in this same frame — App::update does
        // not run on ordinary button clicks in CPUI's runner, so routing window
        // buttons through AppControl left them ignored until an external wake.
        if self.pending_minimize {
            self.pending_minimize = false;
            ui.minimize_window();
        }
        if self.pending_close {
            self.pending_close = false;
            ui.close_window();
        }

        let animating = self.rail_w.running()
            || self.page_fade.running()
            || self.dialog_t.running()
            || self.notice_fold.running()
            || self.notice_arrive.running()
            || self.island_yield.running();
        if animating || had_actions {
            // Continuous vsync-driven frames; never rely on a single WM_APP
            // timer wake to animate or refresh after a click.
            ui.request_repaint();
        }
        ui.request_repaint_after(Duration::from_millis(if animating || had_actions { 32 } else { 150 }));
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        let waker = app.waker();
        let messages: Vec<Core> = self.rx.try_iter().collect();
        for msg in messages {
            self.dispatch_core(msg, &waker);
        }
        if app.windows().is_empty() {
            app.quit();
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        let _ = window;
        true
    }
}

// ---------------------------------------------------------------------------
// Rail (two cards + optional head notice box)
// ---------------------------------------------------------------------------

fn section_glyph_for(section: Section) -> Glyph {
    views::section_glyph(section)
}

fn notice_glyph(kind: ToastKind) -> Glyph {
    match kind {
        ToastKind::Device => Glyph::UsbDown,
        ToastKind::Ventoy => Glyph::Disc,
        ToastKind::Maker => Glyph::Install,
        ToastKind::General => Glyph::Bell,
    }
}

fn rail_view(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;
    let folded = prefs.sidebar_folded;
    let rail_w = app.rail_w.current.clamp(metrics::SIDEBAR_FOLDED, metrics::SIDEBAR_WIDTH);
    let show_label = rail_w > 135.0;
    let card_bg = skin.card();
    let card_px = if folded { 10.0 } else { 12.0 };

    app.device_tab_rect.set(None);

    ui.container(Style::column().w(rail_w).h_fill()).children(|ui| {
        // Making card.
        ui.container(
            Style::column()
                .w_fill()
                .py(12)
                .px(card_px)
                .gap(4)
                .bg(card_bg)
                .rounded(skin.card_radius()),
        )
        .children(|ui| {
            if show_label {
                ui.container(Style::column().w_fill().pt(4).pb(6).pl(10).pr(2)).children(|ui| {
                    ui.text(Section::PRODUCTION_LABEL).text_size(12).text_color(skin.t40());
                });
            }
            // Pinned 「接入设备」 Tab button: sits at the head of the Tab list
            // (directly above 主页, styled identically to the other Tab rows)
            // whenever a device offer is active, and is where the device pill
            // flies to and lands on its countdown end.
            if app.session.toast.as_ref().is_some_and(|t| t.kind == ToastKind::Device) {
                let rect = offer_row(ui, folded, skin, out);
                app.device_tab_rect.set(Some(rect));
            }
            for section in Section::PRODUCTION {
                let rect = nav_item(ui, section, app, folded, skin, out);
                if section == Section::Usb {
                    app.usb_tab_rect.set(Some(rect));
                }
            }
        });

        ui.spacer();

        // Pinned card (updates + Settings / About).
        ui.container(
            Style::column()
                .w_fill()
                .py(12)
                .px(card_px)
                .gap(4)
                .bg(card_bg)
                .rounded(skin.card_radius()),
        )
        .children(|ui| {
            let tip = app.session.update_tip();
            if tip.is_visible() && app.custom_view == CustomView::Closed {
                let headline = tip.headline().to_string();
                let detail = tip.detail(&app.session.state);
                let (_, resp) = ui
                    .container(
                        Style::row()
                            .w_fill()
                            .items_center()
                            .justify_center()
                            .gap(9)
                            .px(9)
                            .py(8)
                            .bg(skin.on_card(0.12))
                            .rounded(skin.radius(12.0)),
                    )
                    .hover(|s| s.bg(skin.on_card(0.18)))
                    .children_with_response(|ui| {
                        kit::icon(ui, Glyph::Update, metrics::UPDATE_GLYPH, skin.primary());
                        if !folded {
                            ui.container(Style::column().w_fill().gap(2)).children(|ui| {
                                ui.text(headline).text_size(13).text_color(skin.primary()).w_fill().truncate();
                                ui.text(detail).text_size(11).text_color(skin.primary_alpha(0.72)).w_fill().truncate();
                            });
                        }
                    });
                if resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if resp.clicked() {
                    out.push(Action::OpenUpdate);
                }
            }
            for section in Section::PINNED {
                let rect = nav_item(ui, section, app, folded, skin, out);
                if section == Section::About {
                    app.about_tab_rect.set(Some(rect));
                }
            }
        });
    });
}

fn nav_row_style(folded: bool, skin: Skin, chosen: bool) -> Style {
    let s = if folded {
        Style::column()
            .w_fill()
            .h(metrics::nav_row_folded())
            .px(4)
            .py(metrics::NAV_ROW_PAD_FOLDED)
            .items_center()
            .justify_center()
            .gap(metrics::NAV_LABEL_GAP_FOLDED)
            .rounded(skin.radius(12.0))
    } else {
        Style::row()
            .w_fill()
            .h(metrics::NAV_ROW_HEIGHT)
            .px(8)
            .items_center()
            .gap(10)
            .rounded(skin.radius(12.0))
    };
    if chosen {
        s.bg(skin.on_card(0.10))
    } else {
        s
    }
}

#[allow(clippy::too_many_arguments)]
fn nav_row_contents(
    ui: &mut Ui<'_>,
    glyph: Glyph,
    label: &str,
    tile_bg: Color,
    tile_ink: Color,
    label_colour: Color,
    folded: bool,
    skin: Skin,
    badge: bool,
) {
    let tile = if folded {
        metrics::NAV_ICON_TILE_FOLDED
    } else {
        metrics::NAV_ICON_TILE
    };
    let glyph_size = if folded {
        metrics::NAV_GLYPH_FOLDED
    } else {
        metrics::NAV_GLYPH
    };
    ui.container(
        Style::row()
            .size(tile, tile)
            .items_center()
            .justify_center()
            .bg(tile_bg)
            .rounded(skin.radius(10.0)),
    )
    .children(|ui| {
        kit::icon(ui, glyph, glyph_size, tile_ink);
        if badge {
            ui.container(
                Style::row()
                    .size(8.0, 8.0)
                    .rounded(4.0)
                    .bg(skin.primary())
                    .border(1.5, skin.card())
                    .absolute()
                    .right(-2.0)
                    .top(-2.0),
            )
            .children(|_| {});
        }
    });
    if folded {
        ui.text(label)
            .text_size(metrics::NAV_LABEL_FOLDED)
            .text_color(label_colour)
            .w_fill()
            .text_align(Align::Center)
            .line_clamp(1);
    } else {
        ui.text(label).text_size(14).text_color(label_colour);
    }
}

/// Pinned 「接入设备」 Tab row: exact nav-row geometry, native icon tile with a
/// primary accent and badge dot, label in the standard unselected Tab ink.
/// Clicking accepts the offer (shows all drives if needed) and opens U 盘制作.
fn offer_row(ui: &mut Ui<'_>, folded: bool, skin: Skin, out: &mut Vec<Action>) -> (f32, f32, f32, f32) {
    let style = nav_row_style(folded, skin, false);
    let c = ui.container(style).hover(|s| s.bg(skin.plain_hover()));
    let (_, resp) = c.children_with_response(|ui| {
        nav_row_contents(
            ui,
            Glyph::Usb,
            ToastKind::Device.folded_label(),
            skin.primary_alpha(0.14),
            skin.primary(),
            skin.t75(),
            folded,
            skin,
            true,
        );
    });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if resp.clicked() {
        out.push(Action::AcceptToast);
    }
    let r = resp.rect();
    (r.x, r.y, r.x + r.w, r.y + r.h)
}

fn nav_item(ui: &mut Ui<'_>, section: Section, app: &PanDaPeApp, folded: bool, skin: Skin, out: &mut Vec<Action>) -> (f32, f32, f32, f32) {
    let chosen = app.session.section == section;
    let glyph = section_glyph_for(section);
    let label = section.label();
    let label_colour = if chosen { skin.primary() } else { skin.t75() };
    let tile_ink = if chosen { skin.on_primary() } else { skin.content() };
    let tile_bg = if chosen { skin.primary() } else { skin.regular() };
    // Ventoy offer docks onto U 盘制作; Maker offer docks onto 关于. Device has
    // its own pinned 接入设备 row so it does not also dot U 盘制作.
    let badge = matches!(
        (section, app.session.toast.as_ref().map(|t| t.kind)),
        (Section::Usb, Some(ToastKind::Ventoy)) | (Section::About, Some(ToastKind::Maker))
    );

    let c = ui.container(nav_row_style(folded, skin, chosen));
    let c = if !chosen { c.hover(|s| s.bg(skin.plain_hover())) } else { c };
    let (_, resp) = c.children_with_response(|ui| {
        nav_row_contents(ui, glyph, label, tile_bg, tile_ink, label_colour, folded, skin, badge);
    });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if resp.clicked() {
        out.push(Action::Navigate(section));
    }
    let r = resp.rect();
    (r.x, r.y, r.x + r.w, r.y + r.h)
}

// ---------------------------------------------------------------------------
// Island notice pill and custom modal overlay
// ---------------------------------------------------------------------------

/// Interpolates two `(left, top, right, bottom)` rectangles.
pub fn lerp_rect(
    a: (f32, f32, f32, f32),
    b: (f32, f32, f32, f32),
    t: f32,
) -> (f32, f32, f32, f32) {
    let t = t.clamp(0.0, 1.0);
    (
        pmotion::lerp(a.0, b.0, t),
        pmotion::lerp(a.1, b.1, t),
        pmotion::lerp(a.2, b.2, t),
        pmotion::lerp(a.3, b.3, t),
    )
}

/// `(left, top, right, bottom)` and surface opacity for a non-flying pill.
/// `arrive` = 1 is the exact resting rectangle; `arrive` = 0 is 12% narrower,
/// 6% shorter and 14 DIP higher, so entrance unfolds downward while exit
/// floats upward and fades — never a bare opacity pop.
pub fn resting_pill_rect(
    rest: (f32, f32, f32, f32),
    arrive: f32,
) -> ((f32, f32, f32, f32), f32) {
    let a = arrive.clamp(0.0, 1.0);
    let w = (rest.2 - rest.0) * (0.88 + 0.12 * a);
    let h = (rest.3 - rest.1) * (0.94 + 0.06 * a);
    let cx = (rest.0 + rest.2) * 0.5;
    let cy = (rest.1 + rest.3) * 0.5 - (1.0 - a) * 14.0;
    ((cx - w * 0.5, cy - h * 0.5, cx + w * 0.5, cy + h * 0.5), a)
}

fn draw_island_pill(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, out: &mut Vec<Action>, win_w: f32) {
    if app.notice_phase == NoticePhase::Docked {
        return;
    }
    let Some(toast) = &app.notice_copy else { return };

    let rail_w = app.rail_w.current.clamp(metrics::SIDEBAR_FOLDED, metrics::SIDEBAR_WIDTH);
    let rest = island_rect(win_w, rail_w);

    let flying = app.notice_phase == NoticePhase::Folding;
    let target = app.dock_target_rect(toast.kind);
    if flying && target.is_none() {
        return;
    }

    let ((left, top, right, bottom), surface_op) = if flying {
        let f = app.notice_fold.current.clamp(0.0, 1.0);
        let r = lerp_rect(rest, target.unwrap(), f);
        // Crossfade onto the real Tab row over the last 20% of the flight so
        // there is no brightness jump at hand-over.
        let op = if f <= 0.8 { 1.0 } else { (1.0 - f) / 0.2 };
        (r, op.clamp(0.0, 1.0))
    } else {
        resting_pill_rect(rest, app.notice_arrive.current)
    };

    if surface_op <= 0.005 {
        return;
    }

    // `island_rect` / `lerp_rect` / `resting_pill_rect` all return LTRB; width
    // is always right - left, never the third tuple field alone.
    let width = (right - left).max(1.0);
    let height = (bottom - top).max(1.0);
    let f = if flying { app.notice_fold.current.clamp(0.0, 1.0) } else { 0.0 };
    let side = pmotion::lerp(pmotion::PILL_SIDE_UNFOLDED, 8.0, f);
    let contents_op = if flying {
        (app.notice_arrive.current.clamp(0.0, 1.0)) * pmotion::contents_fade(f)
    } else {
        // Text only appears once width is nearly settled so re-wrapping never shows.
        ((app.notice_arrive.current - 0.35) / 0.65).clamp(0.0, 1.0)
    };
    let chip_op = if flying { ((f - 0.45) / 0.4).clamp(0.0, 1.0) } else { 0.0 };
    let interactive = !flying && app.notice_phase == NoticePhase::Unfolded && contents_op > 0.5;

    let kind = toast.kind;
    let label = kind.folded_label();
    let glyph = notice_glyph(kind);
    let text = toast.text.clone();
    let is_error = toast.is_error;
    let action = toast.action;
    let dot_color = if is_error { skin.caution() } else { skin.success() };
    let text_color = if is_error { skin.caution() } else { skin.title() };
    let shadow_alpha = (if skin.is_dark() { 0.28 } else { 0.10 }) * (1.0 - f);
    let shadow_color = Color::hex(0x000000).alpha(shadow_alpha);
    let radius = skin.radius(pmotion::lerp(14.0, 12.0, f));

    // Never put `overflow_hidden()` on the pill itself: CPUI then clips its drop
    // shadow to its own square border box, leaving grey square patches in the
    // four rounded corners. Clipping lives on the inner content wrapper below.
    let pill_style = Style::column()
        .w(width)
        .h(height)
        .px(side)
        .justify_center()
        .absolute()
        .left(left)
        .top(top)
        .bg(skin.card())
        .rounded(radius)
        .border(1, skin.primary_alpha(0.12 * (1.0 - f)))
        .shadow(20, 6, shadow_color)
        .opacity(surface_op);

    let (_, resp) = ui.container(pill_style).children_with_response(|ui| {
        ui.container(Style::column().w_fill().h_fill().justify_center().overflow_hidden())
            .children(|ui| {
        if chip_op <= 0.0 {
            ui.container(
                Style::row()
                    .w_fill()
                    .h(metrics::ISLAND_BODY)
                    .items_center()
                    .gap(10)
                    .opacity(contents_op),
            )
            .children(|ui| {
                ui.container(Style::row().size(7, 7).rounded(3.5).bg(dot_color))
                    .children(|_| {});
                ui.text(text).text_size(13).text_color(text_color).w_fill().line_clamp(2);
                if interactive {
                    if let Some(a) = action {
                        if kit::action_inline(ui, a.label(), None, kit::BtnKind::Primary, true, skin) {
                            out.push(Action::AcceptToast);
                        }
                    }
                    let (_, close_resp) = ui
                        .container(Style::row().size(22, 22).items_center().justify_center().rounded(11))
                        .hover(|s| s.bg(skin.plain_hover()))
                        .children_with_response(|ui| {
                            kit::icon(ui, Glyph::Close, 11.0, skin.t50());
                        });
                    if close_resp.clicked() {
                        out.push(Action::Core(Core::DismissToast));
                    }
                }
            });
        } else {
            // Crossfade chip matching the target Tab row's icon + label.
            ui.container(
                Style::row()
                    .w_fill()
                    .h_fill()
                    .items_center()
                    .justify_center()
                    .gap(8)
                    .opacity(chip_op),
            )
            .children(|ui| {
                ui.container(
                    Style::row()
                        .size(28.0, 28.0)
                        .items_center()
                        .justify_center()
                        .bg(skin.regular())
                        .rounded(skin.radius(8.0)),
                )
                .children(|ui| {
                    kit::icon(ui, glyph, 15.0, skin.primary());
                });
                if width > 120.0 {
                    ui.text(label).text_size(13).text_color(skin.t75()).line_clamp(1);
                }
            });
        }
            });
    });

    if resp.hovered() && !flying {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if resp.clicked() && !flying && app.notice_phase == NoticePhase::Unfolded {
        if action.is_some() || kind == ToastKind::Device {
            out.push(Action::AcceptToast);
        } else {
            out.push(Action::Core(Core::DismissToast));
        }
    }
}

#[cfg(test)]
mod island_geometry_tests {
    use super::*;

    #[test]
    fn island_sits_in_header_right_below_titlebar_on_card_inner_margin() {
        for (win_w, rail_w) in [(1020.0, 190.0), (1020.0, 84.0), (880.0, 190.0)] {
            let (l, t, r, b) = island_rect(win_w, rail_w);
            assert!((r - l - metrics::ISLAND_WIDTH).abs() < 1e-4, "pill width stays 360 DIP");
            assert!((b - t - pmotion::pill_body_height()).abs() < 1e-4);
            let content_left = kit::PAD_OUTER_X + rail_w + kit::GAP_RAIL_CONTENT;
            assert!(l >= content_left - 1e-4, "never overlaps the rail Tab cards");
            // Below title bar + page top pad, inside the header band.
            assert!(t >= metrics::TITLEBAR_HEIGHT + kit::PAGE_TOP_PAD - 1e-4);
            assert!(b <= metrics::TITLEBAR_HEIGHT + kit::PAGE_TOP_PAD + kit::PAGE_HEADER_H + 1e-4);
            if l > content_left + 0.01 {
                // Right edge aligns with the card inner right margin line.
                let expected_r = win_w - kit::PAD_OUTER_X - kit::SCROLLBAR_SLOT - kit::CARD_PX;
                assert!((r - expected_r).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn search_box_yields_into_free_gap_and_returns_cleanly() {
        for (win_w, rail_w) in [(1020.0, 84.0), (1020.0, 190.0)] {
            let content_left = kit::PAD_OUTER_X + rail_w + kit::GAP_RAIL_CONTENT;
            let content_right = win_w - kit::PAD_OUTER_X;
            let zone = island_influence_rect(win_w, rail_w);
            let (l, t, r, _) = island_rect(win_w, rail_w);

            // Rest: offset zero and resting width unchanged.
            assert_eq!(
                search_box_placement_geom(0.0, 320.0, 36.0, content_left, content_right, zone),
                (0.0, 0.0, 320.0)
            );
            // Full yield: box fits between title reserve and island, centred in that gap.
            let (dx, dy, w) = search_box_placement_geom(1.0, 320.0, 36.0, content_left, content_right, zone);
            assert_eq!(dy, 0.0, "stays vertically centred in the header row");
            let box_left = (content_right - w) + dx;
            let box_right = box_left + w;
            let title_right = content_left + HEADER_TITLE_RESERVE;
            assert!(box_left >= title_right - 0.01, "never covers title text");
            assert!(box_right <= l - 8.0, "clear gap left of the island (left={l}, right={r}, t={t})");
            let free_mid = (title_right + (zone.0 - 8.0)) * 0.5;
            assert!(((box_left + box_right) * 0.5 - free_mid).abs() < 0.05, "centred in free gap");

            // Halfway position is exact midpoint interpolation for clean return.
            let (dx_m, _, wm) = search_box_placement_geom(0.5, 320.0, 36.0, content_left, content_right, zone);
            let (dx_f, _, wf) = search_box_placement_geom(1.0, 320.0, 36.0, content_left, content_right, zone);
            assert!((dx_m - dx_f * 0.5).abs() < 1e-3);
            assert!((wm - (320.0 + wf) * 0.5).abs() < 1e-3);
        }
    }

    #[test]
    fn unaffected_components_never_move() {
        let zone = island_influence_rect(1020.0, 190.0);
        let content_left = kit::PAD_OUTER_X + metrics::SIDEBAR_WIDTH + kit::GAP_RAIL_CONTENT;
        let content_right = 1020.0 - kit::PAD_OUTER_X;
        // Title block on the left ends before the island zone.
        let title_block = (content_left, 64.0, content_left + 180.0, 120.0);
        assert_eq!(yield_offset(1.0, title_block, (content_left + 60.0, 64.0), zone), (0.0, 0.0));
        // First-row cards / segmented controls below the header (y >= 132) unaffected.
        let first_card_tabs = (content_right - 360.0, 136.0, content_right, 172.0);
        assert_eq!(yield_offset(1.0, first_card_tabs, (content_left, 136.0), zone), (0.0, 0.0));
    }

    #[test]
    fn flight_lands_exactly_on_target_tab_row_rect() {
        let rest = island_rect(1020.0, 84.0);
        // Folded rail row and expanded rail row examples in window DIP.
        for target in [(26.0, 88.0, 90.0, 166.6), (28.0, 88.0, 190.0, 132.0)] {
            assert_eq!(lerp_rect(rest, target, 0.0), rest);
            let end = lerp_rect(rest, target, 1.0);
            assert_eq!(end, target, "pill rectangle ends pixel-identical to the Tab row");
            for k in 0..=100 {
                let (l, t, r, b) = lerp_rect(rest, target, k as f32 / 100.0);
                assert!(r > l && b > t, "rect never inverts during flight");
                let expected_w = (rest.2 - rest.0)
                    + ((target.2 - target.0) - (rest.2 - rest.0)) * (k as f32 / 100.0);
                assert!(((r - l) - expected_w).abs() < 1e-3, "width is right - left at every t");
            }
        }
    }

    #[test]
    fn entrance_and_exit_have_real_motion_and_settle_to_rest() {
        let rest = island_rect(1020.0, 84.0);
        let (at_rest, op_full) = resting_pill_rect(rest, 1.0);
        assert_eq!(at_rest, rest, "arrive=1 is exact resting position");
        assert!((op_full - 1.0).abs() < 1e-6);
        let ((l0, t0, r0, _), op0) = resting_pill_rect(rest, 0.0);
        assert_eq!(op0, 0.0);
        assert!(t0 < rest.1 - 8.0, "starts above resting spot and drops down");
        assert!((r0 - l0) < (rest.2 - rest.0), "starts slightly narrower and unfolds wider");
    }
}

fn draw_dialog_overlay(ui: &mut Ui<'_>, app: &PanDaPeApp, skin: Skin, mut out: &mut Vec<Action>) {
    let Some(dialog) = app.last_dialog.clone() else { return };
    if app.session.dialog.is_none() && app.dialog_t.current <= 0.005 {
        return;
    }
    let t = app.dialog_t.current.clamp(0.0, 1.0);
    let scrim_alpha = (if skin.is_dark() { 0.45 } else { 0.18 }) * t;
    let shadow_color = Color::hex(0x000000).alpha(if skin.is_dark() { 0.28 } else { 0.10 });

    let scrim_style = Style::row()
        .absolute()
        .inset(0)
        .items_center()
        .justify_center()
        .bg(Color::hex(0x000000).alpha(scrim_alpha));

    let panel_style = Style::column()
        .w(metrics::DIALOG_WIDTH)
        .px(24)
        .py(26)
        .bg(skin.card())
        .border(1, skin.primary_alpha(0.12))
        .rounded(skin.radius(18.0))
        .shadow(16, 6, shadow_color)
        .offset(0.0, (1.0 - t) * 10.0);

    // Scrim swallows every click outside the dialog's buttons; only inner
    // widget clicks (later in the hit order) win hit-testing.
    let _ = ui.container(scrim_style).children_with_response(|ui| {
        ui.container(panel_style).children(|ui| {
            views::dialog_panel(ui, &dialog, skin, &mut out);
        });
    });
}
