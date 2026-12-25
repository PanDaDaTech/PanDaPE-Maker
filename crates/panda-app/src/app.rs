//! The CPUI application: state, background work, and the bridge to `Session`.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use cpui::{
    App, AppControl, Appearance, Bitmap, CursorIcon, IconName, Options, Theme, Ui, Waker, Window,
};

use panda_core::archive;
use panda_core::brand;
use panda_core::chrome;
use panda_core::custom::{self, Custom, Hive, Scheme};
use panda_core::job::{self, Inputs};
use panda_core::kernel;
use panda_core::model::{
    JobKind, Section, SettingsGroup, ThemeMode, ToastKind,
};
use panda_core::process;
use panda_core::session::{Dialog, Message as Core, Session, ToastAction};
use panda_core::{os, paths, qemu};

use crate::dialog as native_dialog;
use crate::icons::{self, Glyph};
use crate::kit;
use crate::notice;
use crate::theme::Skin;
use crate::views;

/// Custom PE editor's internal page stack (`Closed` = normal window pages).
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
    Hrime,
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

/// Something a view asks the app shell to do after the frame is drawn.
#[derive(Debug)]
pub enum Action {
    Core(Core),
    Navigate(Section),
    Back,
    CustomView(CustomView),
    Custom(CustomEdit),
    SettingsGroup(SettingsGroup),
    AboutTab(AboutTab),
    BrowseIso,
    FoldedNotice,
    OpenUpdate,
    ToastAction(ToastAction),
}

const DIALOG_KEY: &str = "panda-session-dialog";
const TOAST_KEY: &str = "panda-notice";

pub struct PandaApp {
    pub session: Session,
    pub brand: Bitmap,
    pub settings_group: SettingsGroup,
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

    toasted_sig: Option<(String, bool, ToastKind)>,
    toast_since: Instant,
    folded_notice: Option<(ToastKind, String, String)>,

    last_theme: Option<Theme>,
    last_dialog: Option<Dialog>,
    last_dialog_title: String,
}

pub fn run() -> Result<(), String> {
    let app = PandaApp::new();
    let light = Skin::new(ThemeMode::Light, app.session.prefs.hue, app.session.prefs.corner_scale)
        .cpui_theme(app.session.prefs.animate);
    let dark = Skin::new(ThemeMode::Dark, app.session.prefs.hue, app.session.prefs.corner_scale)
        .cpui_theme(app.session.prefs.animate);

    let (width, height) = match chrome::work_area() {
        Some((aw, ah)) => (
            chrome::fit_to(
                panda_core::tokens::metrics::WINDOW_W,
                panda_core::tokens::metrics::WINDOW_MIN_W,
                aw,
            ),
            chrome::fit_to(
                panda_core::tokens::metrics::WINDOW_H,
                panda_core::tokens::metrics::WINDOW_MIN_H,
                ah,
            ),
        ),
        None => (
            panda_core::tokens::metrics::WINDOW_W,
            panda_core::tokens::metrics::WINDOW_H,
        ),
    };

    let options = Options::new(brand::PRODUCT_NAME)
        .size(width, height)
        .min_size(
            panda_core::tokens::metrics::WINDOW_MIN_W,
            panda_core::tokens::metrics::WINDOW_MIN_H,
        )
        .centered()
        .decorations(false)
        .icon(app.brand.clone())
        .fonts(Skin::font_set())
        .themes(light, dark)
        .appearance(Appearance::Light);

    cpui::run(options, app).map_err(|e| e.to_string())
}

impl PandaApp {
    pub fn new() -> Self {
        let session = Session::new();
        let system_dark = os::system_prefers_dark();
        let (tx, rx) = mpsc::channel();
        Self {
            session,
            brand: icons::brand_bitmap(),
            settings_group: SettingsGroup::General,
            about_tab: AboutTab::About,
            custom_view: CustomView::Closed,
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
            toasted_sig: None,
            toast_since: Instant::now(),
            folded_notice: None,
            last_theme: None,
            last_dialog: None,
            last_dialog_title: String::new(),
        }
    }

    pub fn skin(&self) -> Skin {
        let mode = self.session.prefs.theme.resolve(self.system_dark);
        Skin::new(mode, self.session.prefs.hue, self.session.prefs.corner_scale)
    }

    pub fn can_go_back(&self) -> bool {
        self.custom_view != CustomView::Closed
            || (self.session.section != Section::Home && !self.history.is_empty())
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
        let effects = self.session.update(msg);
        self.apply_effects(effects, waker);
    }

    fn apply_effects(&mut self, effects: Vec<panda_core::session::Effect>, waker: &Waker) {
        use panda_core::session::Effect;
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
                        if copied {
                            "错误码已复制到剪贴板"
                        } else {
                            "复制失败，请手动选择后复制"
                        },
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
                        Err(error) => {
                            self.toast(format!("导出日志失败：{error}"), true);
                        }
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
                        let report = panda_core::signature::run();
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
        self.session
            .raise(ToastKind::General, text, is_error, None);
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
                        send(Core::Failed {
                            code: failure.code(),
                            win32: failure.context.win32,
                        });
                        return;
                    }
                    None => Work::Fetch(
                        kernel::source().unwrap_or_default(),
                        kernel::target(),
                    ),
                }
            } else if kind == JobKind::Customize {
                let write = custom::Write::bundled(kernel::write_path());
                match custom::blocker(&write) {
                    Some(failure) => {
                        send(Core::Failed {
                            code: failure.code(),
                            win32: failure.context.win32,
                        });
                        return;
                    }
                    None => Work::Custom(Box::new(write), Box::new(custom)),
                }
            } else {
                match job::build(kind, &inputs) {
                    Ok(request) => Work::Job(request),
                    Err(failure) => {
                        send(Core::Failed {
                            code: failure.code(),
                            win32: failure.context.win32,
                        });
                        return;
                    }
                }
            };

            let outcome = {
                let mut report = |progress: job::Progress| {
                    send(Core::Progress {
                        percent: progress.percent,
                        remaining: progress.caption,
                    });
                };
                match &work {
                    Work::Job(request) => job::execute(request, &mut report),
                    Work::Custom(write, custom) => custom::write(write, custom, &mut report),
                    Work::Fetch(url, target) => kernel::fetch(url, target, &mut report),
                }
            };

            match outcome {
                Ok(()) => send(Core::Succeeded),
                Err(failure) => send(Core::Failed {
                    code: failure.code(),
                    win32: failure.context.win32,
                }),
            }
        });
    }

    fn handle_action(&mut self, action: Action, waker: &Waker) {
        match action {
            Action::Core(msg) => self.dispatch_core(msg, waker),
            Action::Navigate(to) => {
                self.remember(to);
                self.custom_view = CustomView::Closed;
                self.folded_notice = None;
                self.dispatch_core(Core::Navigate(to), waker);
            }
            Action::Back => {
                match self.custom_view {
                    CustomView::Closed => {
                        let to = self
                            .history
                            .pop()
                            .unwrap_or(Section::Home);
                        self.dispatch_core(Core::Navigate(to), waker);
                    }
                    CustomView::Home => self.custom_view = CustomView::Closed,
                    _ => self.custom_view = CustomView::Home,
                }
            }
            Action::CustomView(view) => {
                self.custom_view = view;
                if view != CustomView::Closed
                    && kernel::probe().is_none()
                    && !self.kernel_asked
                {
                    self.kernel_asked = true;
                    self.dispatch_core(Core::Begin(JobKind::FetchKernel), waker);
                }
            }
            Action::Custom(edit) => self.apply_custom(edit, waker),
            Action::SettingsGroup(group) => self.settings_group = group,
            Action::AboutTab(tab) => self.about_tab = tab,
            Action::BrowseIso => {
                let suggested = self.session.prefs.iso_output.clone();
                if let Some(path) = native_dialog::save_file(
                    "选择输出位置",
                    "ISO 映像",
                    "*.iso",
                    &suggested,
                ) {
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
            Action::FoldedNotice => {
                if let Some((kind, _, _)) = self.folded_notice.take() {
                    if let Some(section) = kind.docks_to() {
                        self.navigate_without_fold(section, waker);
                    }
                }
            }
            Action::ToastAction(toast_action) => {
                self.dispatch_core(toast_action.message(), waker);
            }
        }
    }

    fn navigate_without_fold(&mut self, section: Section, waker: &Waker) {
        self.remember(section);
        self.custom_view = CustomView::Closed;
        self.dispatch_core(Core::Navigate(section), waker);
    }

    fn apply_custom(&mut self, edit: CustomEdit, waker: &Waker) {
        let c = &mut self.session.custom;
        match edit {
            CustomEdit::Ps => c.ps = !c.ps,
            CustomEdit::Hrime => {
                c.scheme = if c.scheme == Scheme::Off {
                    Scheme::Mixed
                } else {
                    Scheme::Off
                };
            }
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

    fn tick_timers(&mut self, waker: &Waker) {
        let now = Instant::now();

        // Confirmation countdown: one tick per second while waiting.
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

        // System light/dark polling for 跟随系统.
        if now.duration_since(self.last_theme_poll) >= Duration::from_secs(2) {
            self.last_theme_poll = now;
            self.system_dark = os::system_prefers_dark();
            if chrome::device_change_seen() {
                self.dispatch_core(Core::RefreshDevices, waker);
            }
        }

        // Toast lifecycle: a timed expiry clears Session::toast (the `ui` step
        // then closes CPUI's toast), so the next identical notice is fresh.
        if let Some(toast) = &self.session.toast {
            let sig = (toast.text.clone(), toast.is_error, toast.kind);
            if self.toasted_sig.as_ref().map(|s| s != &sig).unwrap_or(true) {
                self.toast_since = now;
            } else if let Some(secs) = self.session.prefs.notice_timeout.seconds() {
                if now.duration_since(self.toast_since).as_secs_f32() >= secs {
                    let kind = toast.kind;
                    let label = kind.folded_label().to_string();
                    let text = toast.text.clone();
                    if kind.docks() {
                        self.folded_notice = Some((kind, label, text));
                    }
                    let _ = self.session.update(Core::DismissToast);
                }
            }
        }
    }

    fn title_bar(&self, ui: &mut Ui<'_>, out: &mut Vec<Action>, skin: Skin) {
        ui.row()
            .w_fill()
            .h(48)
            .pl(16)
            .pr(8)
            .items_center()
            .gap(8)
            .children(|ui| {
                let folded = self.session.prefs.sidebar_folded;
                let fold_glyph = if folded {
                    Glyph::FoldForward
                } else {
                    Glyph::FoldBack
                };
                let btn = ui
                    .button("")
                    .icon(fold_glyph.icon())
                    .ghost()
                    .icon_only()
                    .tooltip(if folded { "展开侧栏" } else { "折叠侧栏" });
                if btn.clicked() {
                    out.push(Action::Core(Core::ToggleSidebarFold));
                }

                // Drag area for moving the frameless window: brand icon + name.
                ui.row()
                    .w_fill()
                    .h(48)
                    .items_center()
                    .gap(10)
                    .drag_window()
                    .children(|ui| {
                        ui.image(&self.brand).size(26, 26);
                        ui.text(brand::PRODUCT_NAME).text_size(14).text_color(skin.t90());
                        ui.text(brand::PRODUCT_TAGLINE)
                            .text_size(12)
                            .text_color(skin.t40());
                    });

                let min = ui.button("").icon(IconName::Minus).ghost().icon_only().tooltip("最小化");
                if min.clicked() {
                    out.push(Action::Core(Core::Minimize));
                }
                let close = ui.button("").icon(IconName::Close).ghost().icon_only().tooltip("关闭");
                if close.clicked() {
                    out.push(Action::Core(Core::Close));
                }
            });
    }

}

impl App for PandaApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        // Adopt the native HWND (no maximize box, WM_DEVICECHANGE subclass).
        if self.chrome_tries < 60 {
            self.chrome_tries += 1;
            let applied = chrome::adopt();
            if applied.window_found && applied.maximise_disabled {
                self.chrome_tries = 60;
            }
        }

        let waker = ui.waker();
        self.tick_timers(&waker);

        // Drain background worker messages that arrived before this frame.
        let pending: Vec<Core> = self.rx.try_iter().collect();
        for msg in pending {
            self.dispatch_core(msg, &waker);
        }

        let skin = self.skin();
        let theme = skin.cpui_theme(self.session.prefs.animate);
        if self.last_theme.as_ref() != Some(&theme) {
            ui.set_theme(theme);
            self.last_theme = Some(theme);
        }

        // Sync dialog open state with core.
        let has_dialog = self.session.dialog.is_some();
        if let Some(dialog) = &self.session.dialog {
            self.last_dialog = Some(dialog.clone());
            self.last_dialog_title = dialog_title(dialog);
        }
        let is_open = ui.is_dialog_open(DIALOG_KEY);
        if has_dialog && !is_open {
            ui.open_dialog(DIALOG_KEY);
        } else if !has_dialog && is_open {
            ui.close_dialog(DIALOG_KEY);
        }

        // Sync toast state with CPUI toasts.
        if let Some(toast) = &self.session.toast {
            let sig = (toast.text.clone(), toast.is_error, toast.kind);
            if self.session.prefs.island_notices && self.toasted_sig.as_ref() != Some(&sig) {
                let text = toast.text.clone();
                let error = toast.is_error;
                let secs = self.session.prefs.notice_timeout.seconds();
                let item = ui
                    .toast(text)
                    .key(TOAST_KEY)
                    .tone(if error { cpui::Tone::Danger } else { cpui::Tone::Accent })
                    .icon(if error { IconName::Warning } else { IconName::Bell });
                match secs {
                    Some(secs) => {
                        item.duration(Duration::from_secs_f32(secs));
                    }
                    None => {
                        item.persistent();
                    }
                }
                self.toasted_sig = Some(sig);
            }
        } else if self.toasted_sig.is_some() {
            ui.close_toast(TOAST_KEY);
            self.toasted_sig = None;
        }

        let mut out: Vec<Action> = Vec::new();
        let app_view: &PandaApp = self;

        ui.column()
            .w_fill()
            .h_fill()
            .bg(skin.page())
            .children(|ui| {
                app_view.title_bar(ui, &mut out, skin);

                let busy = app_view.session.screen != panda_core::session::Screen::Idle;
                ui.row()
                    .w_fill()
                    .h_fill()
                    .px(16)
                    .pb(16)
                    .gap(16)
                    .children(|ui| {
                        if !busy {
                            // Reborrow immutably for rail drawing via a helper below.
                            rail_view(ui, app_view, skin, &mut out);
                        }

                        ui.column().w_fill().h_fill().gap(kit::GAP_SECTION).children(|ui| {
                            views::page_header(ui, app_view, skin, &mut out);

                            ui.scroll().w_fill().h_fill().children(|ui| {
                                ui.column()
                                    .w_fill()
                                    .gap(kit::GAP_SECTION)
                                    .pr(4)
                                    .pb(4)
                                    .children(|ui| match &app_view.session.screen {
                                        panda_core::session::Screen::Idle => {
                                            if app_view.custom_view != CustomView::Closed {
                                                views::custom_body(ui, app_view, skin, &mut out);
                                            } else {
                                                views::section_body(ui, app_view, skin, &mut out);
                                            }
                                        }
                                        panda_core::session::Screen::Running(r) => {
                                            views::running(ui, r, skin, &mut out)
                                        }
                                        panda_core::session::Screen::Done(d) => {
                                            views::done(ui, d, skin, &mut out)
                                        }
                                        panda_core::session::Screen::Failed(b) => {
                                            views::failed(ui, b, skin, &mut out)
                                        }
                                    });
                            });

                            views::footer_bar(ui, app_view, skin, &mut out);
                        });
                    });
            });

        // Modal dialog (CPUI draws its own scrim + fade/offset animation, with
        // constant shadow parameters — no per-frame child recolouring).
        if let Some(dialog) = self.last_dialog.clone() {
            let title = self.last_dialog_title.clone();
            ui.dialog(DIALOG_KEY)
                .title(title)
                .children(|ui| {
                    views::dialog_body(ui, &dialog, app_view, skin, &mut out);
                });
        }
        if ui.dialog_dismissed(DIALOG_KEY) && self.session.dialog.is_some() {
            out.push(Action::Core(Core::DismissDialog));
        }

        ui.request_repaint_after(Duration::from_millis(200));

        for action in out {
            self.handle_action(action, &waker);
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        let waker = app.waker();
        let messages: Vec<Core> = self.rx.try_iter().collect();
        for msg in messages {
            self.dispatch_core(msg, &waker);
        }

        if self.pending_minimize {
            self.pending_minimize = false;
            app.minimize_window(Window::MAIN);
        }
        if self.pending_close {
            self.pending_close = false;
            app.close_window(Window::MAIN);
        }
        if !app.windows().contains(&Window::MAIN) {
            app.quit();
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        let _ = window;
        true
    }
}

/// Rail drawing with an immutable view of the app state (avoids borrow conflicts
/// with `out` collection).
fn rail_view(ui: &mut Ui<'_>, app: &PandaApp, skin: Skin, out: &mut Vec<Action>) {
    use panda_core::model::SidebarStyle;
    use panda_core::tokens::metrics;

    let folded = app.session.prefs.sidebar_folded;
    let target_w = if folded {
        metrics::SIDEBAR_FOLDED
    } else {
        metrics::SIDEBAR_WIDTH
    };
    let width = ui.animate("rail-width", target_w);

    let mut style = cpui::Style::column()
        .w(width)
        .h_fill()
        .p(8)
        .gap(6)
        .bg(skin.card());
    if app.session.prefs.sidebar == SidebarStyle::Card {
        style = style.rounded(skin.card_radius());
    }

    ui.container(style).children(|ui| {
        if let Some((_kind, label, _tip)) = &app.folded_notice {
            let (_, resp) = ui
                .row()
                .w_fill()
                .h(34)
                .px(8)
                .items_center()
                .gap(8)
                .rounded(skin.radius(8.0))
                .bg(skin.on_card(0.12))
                .children_with_response(|ui| {
                    kit::icon(ui, Glyph::Bell, 15.0, skin.primary());
                    if !folded {
                        ui.text(label).text_size(12).text_color(skin.primary()).truncate();
                    }
                });
            if resp.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            if resp.clicked() {
                out.push(Action::FoldedNotice);
            }
        }

        let nav = |ui: &mut Ui<'_>, section: Section, out: &mut Vec<Action>| {
            let glyph = match section {
                Section::Home => Glyph::Home,
                Section::Usb => Glyph::Usb,
                Section::Iso => Glyph::Disc,
                Section::Local => Glyph::Drive,
                Section::Settings => Glyph::Gear,
                Section::About => Glyph::Info,
            };
            let selected =
                app.custom_view == CustomView::Closed && app.session.section == section;
            if kit::nav_row(ui, glyph, section.label(), selected, folded, skin) {
                out.push(Action::Navigate(section));
            }
        };

        if !folded {
            ui.text("制作").text_size(11).text_color(skin.t40()).ml(12);
        }

        for section in Section::PRODUCTION {
            nav(ui, section, out);
        }

        ui.spacer();

        let tip = app.session.update_tip();
        if tip.is_visible() && app.custom_view == CustomView::Closed {
            let label = if folded {
                "更新".to_string()
            } else {
                tip.headline().to_string()
            };
            let (_, resp) = ui
                .row()
                .w_fill()
                .h(36)
                .px(8)
                .items_center()
                .justify_center()
                .gap(6)
                .rounded(skin.radius(8.0))
                .bg(skin.on_card(0.12))
                .children_with_response(|ui| {
                    kit::icon(ui, Glyph::Update, 15.0, skin.primary());
                    if !folded {
                        ui.text(label).text_size(12).text_color(skin.primary());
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
            nav(ui, section, out);
        }
    });
}

fn dialog_title(dialog: &Dialog) -> String {
    match dialog {
        Dialog::Confirm(c) => c.title.clone(),
        Dialog::Notice(n) => n.title.clone(),
        Dialog::Options(o) => o.title.clone(),
    }
}
