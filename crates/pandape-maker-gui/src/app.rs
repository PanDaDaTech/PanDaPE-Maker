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
use pandape_maker_core::custom::{self, Custom, Hive, Scheme};
use pandape_maker_core::job::{self, Inputs};
use pandape_maker_core::kernel;
use pandape_maker_core::model::{JobKind, Section, SettingsGroup, ThemeMode, ToastKind};
use pandape_maker_core::motion as pmotion;
use pandape_maker_core::process;
use pandape_maker_core::session::{Dialog, Message as Core, Session, Toast};
use pandape_maker_core::tokens::metrics;
use pandape_maker_core::{os, paths, qemu};

use crate::dialog as native_dialog;
use crate::icons::{self, Glyph};
use crate::kit;
use crate::motion::{EASE_TAU, Ease};
use crate::notice;
use crate::theme::Skin;
use crate::views;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomView {
    Closed,
    Home,
    Menu,
    Taskbar,
    Explorer,
    Tools,
    Boot,
    Registry,
    Drivers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AboutTab {
    About,
    Sponsor,
}

#[derive(Debug, Clone)]
pub enum CustomEdit {
    Ps,
    Recycle,
    Hardware,
    Keyboard,
    MenuNetwork,
    MenuMapDrive,
    MenuFolder,
    MenuBadge,
    Scheme(Scheme),
    Shade(custom::Shade),
    Hue(f32),
    Explorer(custom::ExplorerStyle),
    TaskbarCentered,
    TaskbarTray,
    TaskbarLocked,
    Tool(usize),
    Hive(usize, Hive),
    Driver(usize),
    BootFixLetters,
    BootHotkey,
    BootPin,
    BootTasks,
    BootText,
    Reset,
    Save,
}

#[derive(Debug)]
pub enum Action {
    Core(Core),
    Navigate(Section),
    Back,
    CustomView(CustomView),
    Custom(CustomEdit),
    SettingsGroup(SettingsGroup),
    ToggleSettingsAdvanced,
    AboutTab(AboutTab),
    BrowseIso,
    OpenUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoticePhase {
    Idle,
    Unfolded,
    Folded,
}

pub struct PandaApp {
    pub session: Session,
    pub secure_boot: pandape_maker_core::signature::SecureBootState,
    pub settings_group: SettingsGroup,
    pub custom_preview: bool,
    pub settings_advanced_open: bool,
    pub efi_draft: std::cell::RefCell<String>,
    pub efi_draft_dirty: std::cell::Cell<bool>,
    pub about_tab: AboutTab,
    pub custom_view: CustomView,
    pub history: Vec<Section>,

    rx: mpsc::Receiver<Core>,
    tx: mpsc::Sender<Core>,

    chrome_tries: u32,
    pending_minimize: bool,
    pending_close: bool,
    kernel_asked: bool,

    system_dark: bool,
    last_theme_poll: Instant,
    last_tick: Instant,
    last_frame: Instant,

    rail_w: Ease,
    page_fade: Ease,
    page_key: (Section, CustomView, SettingsGroup, AboutTab),

    dialog_t: Ease,
    dialog_open_seen: bool,
    last_dialog: Option<Dialog>,

    notice_copy: Option<Toast>,
    notice_phase: NoticePhase,
    notice_arrive: Ease,
    notice_fold: Ease,
    notice_deadline: Option<Instant>,

    last_theme: Option<Theme>,
}

pub fn run() -> Result<(), String> {
    let mut app = PandaApp::new();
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

impl PandaApp {
    pub fn new() -> Self {
        let session = Session::new();
        let secure_boot = pandape_maker_core::signature::secure_boot_state();
        // Temporary debug entry: `PanDaPE-Maker.exe --custom-preview` opens the
        // custom-UI pages directly and suppresses aria2c kernel downloads so the
        // layout can be reviewed before aria2c / download lists are dropped in.
        let custom_preview = std::env::args().any(|arg| arg == "--custom-preview");
        let initial_custom = if custom_preview { CustomView::Home } else { CustomView::Closed };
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
            settings_group: SettingsGroup::Appearance,
            custom_preview,
            settings_advanced_open: false,
            efi_draft: std::cell::RefCell::new(efi_initial),
            efi_draft_dirty: std::cell::Cell::new(false),
            about_tab: AboutTab::About,
            custom_view: initial_custom,
            history: Vec::new(),
            rx,
            tx,
            chrome_tries: 0,
            pending_minimize: false,
            pending_close: false,
            kernel_asked: false,
            system_dark,
            last_theme_poll: Instant::now(),
            last_tick: Instant::now(),
            last_frame: Instant::now(),
            rail_w: Ease::new(initial_w, EASE_TAU, 0.4),
            page_fade: Ease::fade(),
            page_key: (section, initial_custom, SettingsGroup::Appearance, AboutTab::About),
            dialog_t: Ease::new(0.0, EASE_TAU, 0.004),
            dialog_open_seen: false,
            last_dialog: None,
            notice_copy: None,
            notice_phase: NoticePhase::Idle,
            notice_arrive: Ease::new(0.0, EASE_TAU, 0.004),
            notice_fold: Ease::new(0.0, EASE_TAU, 0.004),
            notice_deadline: None,
            last_theme: None,
        }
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
        if self.custom_preview && matches!(msg, Core::Begin(JobKind::FetchKernel)) {
            self.toast("调试预览模式：已拦截内核下载（不调用 aria2c）", false);
            return;
        }
        let effects = self.session.update(msg);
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
                Effect::ExportLog => {
                    match archive::export_log(
                        &self.session.store,
                        &self.session.prefs,
                        &self.session.state,
                    ) {
                        Ok(path) => {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| path.display().to_string());
                            self.toast(format!("日志已导出：{name}"), false);
                        }
                        Err(error) => self.toast(format!("导出日志失败：{error}"), true),
                    }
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
                let write = custom::Write::bundled(kernel::write_path());
                match custom::blocker(&write) {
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

            let outcome = {
                let mut report = |progress: job::Progress| {
                    send(Core::Progress { percent: progress.percent, remaining: progress.caption });
                };
                match &work {
                    Work::Job(request) => job::execute(request, &mut report),
                    Work::Custom(write, custom) => custom::write(write, custom, &mut report),
                    Work::Fetch(url, target) => kernel::fetch(url, target, &mut report),
                }
            };

            match outcome {
                Ok(()) => send(Core::Succeeded),
                Err(failure) => send(Core::Failed { code: failure.code(), win32: failure.context.win32 }),
            }
        });
    }

    fn handle_action(&mut self, action: Action, waker: &Waker) {
        match action {
            Action::Core(msg) => self.dispatch_core(msg, waker),
            Action::Navigate(to) => {
                self.remember(to);
                self.custom_view = CustomView::Closed;
                self.dispatch_core(Core::Navigate(to), waker);
            }
            Action::Back => match self.custom_view {
                CustomView::Closed => {
                    let to = self.history.pop().unwrap_or(Section::Home);
                    self.dispatch_core(Core::Navigate(to), waker);
                }
                CustomView::Home => self.custom_view = CustomView::Closed,
                _ => self.custom_view = CustomView::Home,
            },
            Action::CustomView(view) => {
                self.custom_view = view;
                if !self.custom_preview
                    && view != CustomView::Closed
                    && kernel::probe().is_none()
                    && !self.kernel_asked
                {
                    self.kernel_asked = true;
                    self.dispatch_core(Core::Begin(JobKind::FetchKernel), waker);
                }
            }
            Action::Custom(edit) => self.apply_custom(edit, waker),
            Action::SettingsGroup(group) => self.settings_group = group,
            Action::ToggleSettingsAdvanced => {
                self.settings_advanced_open = !self.settings_advanced_open;
            }
            Action::AboutTab(tab) => self.about_tab = tab,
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
        }
    }

    fn apply_custom(&mut self, edit: CustomEdit, waker: &Waker) {
        let c = &mut self.session.custom;
        match edit {
            CustomEdit::Ps => c.ps = !c.ps,
            CustomEdit::Recycle => c.recycle = !c.recycle,
            CustomEdit::Hardware => c.hardware = !c.hardware,
            CustomEdit::Keyboard => c.keyboard = !c.keyboard,
            CustomEdit::MenuNetwork => c.menu.network = !c.menu.network,
            CustomEdit::MenuMapDrive => c.menu.map_drive = !c.menu.map_drive,
            CustomEdit::MenuFolder => c.menu.custom_folder = !c.menu.custom_folder,
            CustomEdit::MenuBadge => c.menu.badge = !c.menu.badge,
            CustomEdit::Scheme(s) => c.scheme = s,
            CustomEdit::Shade(s) => c.shade = s,
            CustomEdit::Hue(h) => c.hue = h,
            CustomEdit::Explorer(s) => c.explorer = s,
            CustomEdit::TaskbarCentered => c.taskbar.centered = !c.taskbar.centered,
            CustomEdit::TaskbarTray => c.taskbar.tray = !c.taskbar.tray,
            CustomEdit::TaskbarLocked => c.taskbar.locked = !c.taskbar.locked,
            CustomEdit::Tool(i) => {
                if let Some(slot) = c.tools.get_mut(i) {
                    *slot = !*slot;
                }
            }
            CustomEdit::Hive(i, hive) => {
                if let Some(slot) = c.registry.get_mut(i) {
                    slot.hive = hive;
                }
            }
            CustomEdit::Driver(i) => {
                if let Some(slot) = c.drivers.get_mut(i) {
                    *slot = !*slot;
                }
            }
            CustomEdit::BootFixLetters => c.boot.fix_letters = !c.boot.fix_letters,
            CustomEdit::BootHotkey => c.boot.hotkey_hardware = !c.boot.hotkey_hardware,
            CustomEdit::BootPin => c.boot.pin_tools = !c.boot.pin_tools,
            CustomEdit::BootTasks => c.boot.tasks = !c.boot.tasks,
            CustomEdit::BootText => c.boot.boot_text = !c.boot.boot_text,
            CustomEdit::Reset => {
                self.session.custom = Custom::default();
                self.toast("已还原成出厂设置", false);
                return;
            }
            CustomEdit::Save => {
                let write = custom::Write::bundled(kernel::write_path());
                if let Some(failure) = custom::blocker(&write) {
                    let title = failure.def.title;
                    self.toast(title, true);
                    return;
                }
                self.dispatch_core(Core::Customize, waker);
                return;
            }
        }
    }

    fn step_clocks(&mut self, now: Instant, dt: f32, waker: &Waker) {
        let messages: Vec<Core> = self.rx.try_iter().collect();
        for msg in messages {
            self.dispatch_core(msg, waker);
        }

        if now.duration_since(self.last_tick) >= Duration::from_secs(1) {
            self.last_tick = now;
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
        let key = (self.session.section, self.custom_view, self.settings_group, self.about_tab);
        if key != self.page_key {
            self.page_key = key;
            self.page_fade.snap(0.2);
            self.page_fade.set_target(1.0);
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
            (Some(a), Some(b)) => a.text == b.text && a.is_error == b.is_error && a.kind == b.kind && a.action == b.action,
            (None, None) => true,
            _ => false,
        };

        if !(same && self.notice_phase != NoticePhase::Idle) {
            match wanted {
                Some(toast) => {
                    self.notice_copy = Some(toast);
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
                None => {
                    self.notice_phase = NoticePhase::Idle;
                    self.notice_deadline = None;
                    self.notice_fold.set_target(0.0);
                    self.notice_arrive.set_target(0.0);
                }
            }
        }

        if self.notice_phase == NoticePhase::Unfolded {
            if let Some(deadline) = self.notice_deadline {
                if now >= deadline {
                    self.notice_deadline = None;
                    let docks = self.notice_copy.as_ref().is_some_and(|t| t.kind.docks());
                    if docks {
                        self.notice_phase = NoticePhase::Folded;
                        self.notice_fold.set_target(1.0);
                    } else {
                        let _ = self.session.update(Core::DismissToast);
                        self.notice_phase = NoticePhase::Idle;
                        self.notice_fold.set_target(0.0);
                        self.notice_arrive.set_target(0.0);
                    }
                }
            }
        }

        self.notice_arrive.step(dt);
        self.notice_fold.step(dt);

        if self.notice_phase == NoticePhase::Idle
            && self.notice_fold.current <= 0.001
            && !self.notice_fold.running()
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
                let folded = self.session.prefs.sidebar_folded;
                let fold_glyph = if folded { Glyph::FoldForward } else { Glyph::FoldBack };
                if kit::icon_button(ui, fold_glyph, 32.0, 18.0, skin.t60(), skin) {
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

impl App for PandaApp {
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
        let app_view: &PandaApp = self;

        ui.stack().w_fill().h_fill().bg(skin.page()).children(|ui| {
            let win_w = ui.available_width();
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
                    }

                    ui.container(Style::column().w_fill().h_fill().gap(kit::GAP_SECTION)).children(|ui| {
                        match &app_view.session.screen {
                            pandape_maker_core::session::Screen::Idle => {
                                views::page_header(ui, app_view, skin, &mut out);
                                let page_fade = app_view.page_fade.current.clamp(0.0, 1.0);
                                ui.scroll()
                                    .w_fill()
                                    .h_fill()
                                    .opacity(page_fade)
                                    .children(|ui| {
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

            // Non-modal island notice pill (declared after base so it floats above).
            draw_island_pill(ui, app_view, skin, &mut out, win_w);

            // Custom modal dialog overlay (scrim + centered 520px card).
            draw_dialog_overlay(ui, app_view, skin, &mut out);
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
            || self.notice_arrive.running();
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

fn rail_view(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    let prefs = &app.session.prefs;
    let folded = prefs.sidebar_folded;
    let rail_w = app.rail_w.current.clamp(metrics::SIDEBAR_FOLDED, metrics::SIDEBAR_WIDTH);
    let fold = app.notice_fold.current.clamp(0.0, 1.0);
    let show_label = rail_w > 135.0;
    // Fixed rounded-card rail (侧栏样式 switch removed).
    let card_bg = skin.card();
    let card_px = if folded { 10.0 } else { 12.0 };

    ui.container(Style::column().w(rail_w).h_fill()).children(|ui| {
        // Making card.
        ui.container(
            Style::column()
                .w_fill()
                .py(12)
                .px(card_px)
                .gap(2)
                .bg(card_bg)
                .rounded(skin.card_radius()),
        )
        .children(|ui| {
            if show_label {
                ui.container(Style::column().w_fill().pt(4).pb(6).pl(10).pr(2)).children(|ui| {
                    ui.text(Section::PRODUCTION_LABEL).text_size(12).text_color(skin.t40());
                });
            }
            for section in Section::PRODUCTION {
                nav_item(ui, section, app, folded, skin, out);
            }
        });

        ui.spacer();

        // Docked notice box: in default (unfolded) mode it lives at the BOTTOM
        // of the rail above Settings/About, using the exact same outer card
        // rectangle and nav-item inner geometry as the cards beside it.
        if fold > 0.002 {
            if let Some(toast) = &app.notice_copy {
                draw_docked_notice(ui, toast, fold, folded, card_bg, skin, out);
                ui.container(Style::row().w_fill().h(kit::GAP_SECTION)).children(|_| {});
            }
        }

        // Pinned card (updates + Settings / About).
        ui.container(
            Style::column()
                .w_fill()
                .py(12)
                .px(if folded { 10.0 } else { 12.0 })
                .gap(2)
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
                nav_item(ui, section, app, folded, skin, out);
            }
        });
    });
}


/// Draws the docked notice box with card geometry identical to `making` and
/// `pinned`, and row geometry identical to `nav_item` so icon tiles and labels
/// line up on the same vertical lines as the navigation rows.
fn draw_docked_notice(
    ui: &mut Ui<'_>,
    toast: &Toast,
    fold: f32,
    folded: bool,
    card_bg: Color,
    skin: Skin,
    out: &mut Vec<Action>,
) {
    let contents_op = ((fold - 0.35) / 0.65).clamp(0.0, 1.0);
    let glyph = notice_glyph(toast.kind);
    let label = toast.kind.folded_label();
    let action_msg = toast.action.map(|a| a.message());
    let docks_to = toast.kind.docks_to();

    let row_style = if folded {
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

    let (_, resp) = ui
        .container(
            Style::column()
                .w_fill()
                .py(12)
                .px(if folded { 10.0 } else { 12.0 })
                .bg(card_bg)
                .rounded(skin.card_radius()),
        )
        .children_with_response(|ui| {
            ui.container(row_style)
                .hover(|s| s.bg(skin.plain_hover()))
                .children(|ui| {
                    ui.container(
                        Style::row()
                            .size(tile, tile)
                            .items_center()
                            .justify_center()
                            .bg(skin.regular())
                            .rounded(skin.radius(10.0))
                            .opacity(contents_op),
                    )
                    .children(|ui| {
                        kit::icon(ui, glyph, glyph_size, skin.content());
                    });
                    if folded {
                        ui.text(label)
                            .text_size(metrics::NAV_LABEL_FOLDED)
                            .text_color(skin.primary())
                            .w_fill()
                            .text_align(Align::Center)
                            .line_clamp(1);
                    } else {
                        ui.text(label).text_size(14).text_color(skin.primary());
                    }
                });
        });

    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if resp.clicked() {
        if let Some(msg) = action_msg {
            out.push(Action::Core(msg));
        } else if let Some(sec) = docks_to {
            out.push(Action::Navigate(sec));
        } else {
            out.push(Action::Core(Core::DismissToast));
        }
    }
}

fn nav_item(ui: &mut Ui<'_>, section: Section, app: &PandaApp, folded: bool, skin: Skin, out: &mut Vec<Action>) {
    let chosen = app.custom_view == CustomView::Closed && app.session.section == section;
    let glyph = section_glyph_for(section);
    let label = section.label();
    let label_colour = if chosen { skin.primary() } else { skin.t75() };
    let tile_ink = if chosen { skin.on_primary() } else { skin.content() };
    let tile_bg = if chosen { skin.primary() } else { skin.regular() };

    let style = if folded {
        let s = Style::column()
            .w_fill()
            .h(metrics::nav_row_folded())
            .px(4)
            .py(metrics::NAV_ROW_PAD_FOLDED)
            .items_center()
            .justify_center()
            .gap(metrics::NAV_LABEL_GAP_FOLDED)
            .rounded(skin.radius(12.0));
        if chosen { s.bg(skin.on_card(0.10)) } else { s }
    } else {
        let s = Style::row()
            .w_fill()
            .h(metrics::NAV_ROW_HEIGHT)
            .px(8)
            .items_center()
            .gap(10)
            .rounded(skin.radius(12.0));
        if chosen { s.bg(skin.on_card(0.10)) } else { s }
    };

    let c = ui.container(style);
    let c = if !chosen { c.hover(|s| s.bg(skin.plain_hover())) } else { c };
    let (_, resp) = c.children_with_response(|ui| {
        if folded {
            ui.container(
                Style::row()
                    .size(metrics::NAV_ICON_TILE_FOLDED, metrics::NAV_ICON_TILE_FOLDED)
                    .items_center()
                    .justify_center()
                    .bg(tile_bg)
                    .rounded(skin.radius(10.0)),
            )
            .children(|ui| kit::icon(ui, glyph, metrics::NAV_GLYPH_FOLDED, tile_ink));
            ui.text(label)
                .text_size(metrics::NAV_LABEL_FOLDED)
                .text_color(label_colour)
                .w_fill()
                .text_align(Align::Center)
                .line_clamp(1);
        } else {
            ui.container(
                Style::row()
                    .size(metrics::NAV_ICON_TILE, metrics::NAV_ICON_TILE)
                    .items_center()
                    .justify_center()
                    .bg(tile_bg)
                    .rounded(skin.radius(10.0)),
            )
            .children(|ui| kit::icon(ui, glyph, metrics::NAV_GLYPH, tile_ink));
            ui.text(label).text_size(14).text_color(label_colour);
        }
    });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if resp.clicked() {
        out.push(Action::Navigate(section));
    }
}

// ---------------------------------------------------------------------------
// Island notice pill and custom modal overlay
// ---------------------------------------------------------------------------

fn draw_island_pill(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>, win_w: f32) {
    let Some(toast) = &app.notice_copy else { return };
    let fold = app.notice_fold.current.clamp(0.0, 1.0);
    let arrive = app.notice_arrive.current.clamp(0.0, 1.0);
    let surface_op = (arrive * pmotion::surface_fade(fold)).clamp(0.0, 1.0);
    if fold >= 0.999 || surface_op <= 0.005 {
        return;
    }

    let rail_w = app.rail_w.current.clamp(metrics::SIDEBAR_FOLDED, metrics::SIDEBAR_WIDTH);
    let content_left = kit::PAD_OUTER_X + rail_w + kit::GAP_RAIL_CONTENT;

    // Unified placement on EVERY page: the empty right band of the title bar,
    // just left of the Minimize button. The pill spans y = 5..59 (title bar 52 +
    // top margin 12 = 64), so it never overlaps page titles, the Settings /
    // About tab strips below the header, or any content card on any page.
    const TITLEBAR_PILL_RIGHT_RESERVE: f32 = 96.0; // 2x40 window buttons + 8 right pad + 8 gap
    let pill_h = pmotion::pill_body_height();
    let u_left = (win_w - TITLEBAR_PILL_RIGHT_RESERVE - metrics::ISLAND_WIDTH).max(content_left);
    let u_top = ((metrics::TITLEBAR_HEIGHT + kit::PAGE_TOP_PAD - pill_h) * 0.5).max(0.0);

    // The docked notice now lives at the bottom of the rail, so the pill
    // cross-dissolves into that slot rather than flying across to the old
    // top-left head box rectangle.
    let left = u_left;
    let top = u_top;
    let width = metrics::ISLAND_WIDTH;
    let side = pmotion::PILL_SIDE_UNFOLDED;
    let contents_op = (arrive * pmotion::contents_fade(fold)).clamp(0.0, 1.0);

    let text = toast.text.clone();
    let is_error = toast.is_error;
    let action = toast.action;
    let dot_color = if is_error { skin.caution() } else { skin.success() };
    let text_color = if is_error { skin.caution() } else { skin.title() };
    let shadow_color = Color::hex(0x000000).alpha(if skin.is_dark() { 0.28 } else { 0.10 });

    let pill_style = Style::column()
        .w(width)
        .h(pmotion::pill_body_height())
        .px(side)
        .py(metrics::ISLAND_BOX_INSET)
        .justify_center()
        .absolute()
        .left(left)
        .top(top)
        .bg(skin.card())
        .rounded(skin.radius(14.0))
        .border(1, skin.primary_alpha(0.12))
        .shadow(20, 6, shadow_color)
        .opacity(surface_op);

    let (_, resp) = ui.container(pill_style).children_with_response(|ui| {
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
            if let Some(a) = action {
                if kit::action_inline(ui, a.label(), None, kit::BtnKind::Primary, true, skin) {
                    out.push(Action::Core(a.message()));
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
        });
    });

    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if resp.clicked() {
        if let Some(a) = action {
            out.push(Action::Core(a.message()));
        } else {
            out.push(Action::Core(Core::DismissToast));
        }
    }
}

fn draw_dialog_overlay(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, mut out: &mut Vec<Action>) {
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
