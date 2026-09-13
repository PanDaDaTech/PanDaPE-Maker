//! The iced program: state, messages, and the bridge to the core session.
//!
//! All product logic lives in `panda-core`. This file only does the three
//! things a front end must do — translate core messages into core effects,
//! execute the effects that are not state changes, and paint the result.

use std::path::PathBuf;

use iced::widget::{button, container, mouse_area, row, text, Column, Space, Stack};
use iced::window;
use iced::{Alignment, Element, Font, Length, Padding, Size, Task, Theme};

use panda_core::brand;
use panda_core::model::{FoldText, Section};
use panda_core::os;
use panda_core::paths;
use panda_core::process;
use panda_core::qemu;
use panda_core::session::{
    Effect, Message as Core, Session, Toast, UpdateTip,
};
use panda_core::tokens::metrics;

use crate::dialog;
use crate::icons::{self, Glyph};
use crate::pages;
use crate::runner;
use crate::style::{self, Kind};
use crate::theme::Skin;

/// Everything the window can be told.
#[derive(Debug, Clone)]
pub enum App {
    /// The window handle, so chrome actions have something to act on.
    Window(Option<window::Id>),
    /// Start dragging the window from the title bar.
    Drag,
    /// A message for the shared state machine.
    Session(Core),
    /// The update tab was clicked. It bypasses `Message` because deciding what
    /// to offer needs to read the current state, not just react to a click.
    OpenUpdate,
    /// The ISO page asked for the native save dialog. The result comes back as
    /// `IsoOutput`, because a picker is the one interaction that produces a
    /// value rather than an effect.
    BrowseIso,
    /// The destination picker came back.
    IsoOutput(Option<PathBuf>),
}

pub struct Boot {
    session: Session,
    id: Option<window::Id>,
}

pub fn run() -> iced::Result {
    iced::application(brand::PRODUCT_NAME, Boot::update, Boot::view)
        .theme(Boot::theme)
        .settings(iced::Settings {
            default_font: Font::with_name(crate::theme::UI_FONT),
            default_text_size: 15.0.into(),
            ..iced::Settings::default()
        })
        .window(window::Settings {
            size: Size::new(metrics::WINDOW_W, metrics::WINDOW_H),
            min_size: Some(Size::new(metrics::WINDOW_MIN_W, metrics::WINDOW_MIN_H)),
            position: window::Position::Centered,
            ..window::Settings::default()
        })
        .run_with(Boot::start)
}

impl Boot {
    /// Builds the initial state and asks for the window handle. Named `start`
    /// rather than `new` because it also returns the first task to run, and
    /// `new` returning a tuple reads like a mistake.
    fn start() -> (Self, Task<App>) {
        (
            Boot {
                session: Session::new(),
                id: None,
            },
            window::get_oldest().map(App::Window),
        )
    }

    pub fn skin(&self) -> Skin {
        Skin::new(
            self.session.prefs.theme,
            self.session.prefs.hue,
            self.session.prefs.corner_scale,
        )
    }

    fn theme(&self) -> Theme {
        self.skin().iced_theme()
    }

    pub fn update(&mut self, message: App) -> Task<App> {
        match message {
            App::Window(id) => {
                self.id = id;
                Task::none()
            }

            App::Drag => match self.id {
                Some(id) => {
                    let task: Task<App> = window::drag(id);
                    task
                }
                None => Task::none(),
            },

            App::OpenUpdate => {
                let effects = self.session.open_update();
                self.apply(effects)
            }

            App::BrowseIso => {
                // The save dialog is modal and runs on this thread. Nothing else
                // can be drawn while it is up, so there is nothing to overlap
                // with and no reason to move it off the update path.
                let suggested = self.session.prefs.iso_output.clone();
                let picked =
                    dialog::save_file("选择输出位置", "ISO 映像", "*.iso", &suggested);
                self.update(App::IsoOutput(picked))
            }

            App::IsoOutput(path) => match path {
                Some(path) => {
                    let effects = self
                        .session
                        .update(Core::SetIsoOutput(path.to_string_lossy().into_owned()));
                    self.apply(effects)
                }
                // Cancelling must not clear a path the user typed by hand.
                None => Task::none(),
            },

            App::Session(message) => {
                let effects = self.session.update(message);
                self.apply(effects)
            }
        }
    }

    /// Carries out everything the session asked for that is not a state change.
    fn apply(&mut self, effects: Vec<Effect>) -> Task<App> {
        let mut tasks: Vec<Task<App>> = Vec::new();

        for effect in effects {
            match effect {
                Effect::Run(job) => {
                    // The engine works from a snapshot: the worker thread must
                    // not read state the interface is still mutating.
                    let preferences = self.session.prefs.clone();
                    let state = self.session.state.clone();
                    let device = self.session.selected_device().cloned();
                    tasks.push(runner::run(job, preferences, state, device).map(App::Session));
                }

                Effect::Simulate(mode) => {
                    self.simulate(mode);
                }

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
                    match panda_core::archive::export_log(
                        &self.session.store,
                        &self.session.prefs,
                        &self.session.state,
                    ) {
                        Ok(path) => {
                            let name = path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| path.display().to_string());
                            self.toast(format!("日志已导出：{name}"), false);
                        }
                        Err(error) => {
                            self.toast(format!("导出日志失败：{error}"), true);
                        }
                    }
                }

                Effect::SavePreferences => {
                    let _ = self
                        .session
                        .store
                        .save_preferences(&self.session.prefs);
                }

                Effect::SaveState => {
                    let _ = self.session.store.save_state(&self.session.state);
                }

                Effect::Rescan => {
                    self.session.rescan();
                }

                Effect::Minimize => {
                    if let Some(id) = self.id {
                        let task: Task<App> = window::minimize(id, true);
                        tasks.push(task);
                    }
                }

                Effect::Close => {
                    if let Some(id) = self.id {
                        let task: Task<App> = window::close(id);
                        tasks.push(task);
                    } else {
                        tasks.push(iced::exit());
                    }
                }
            }
        }

        Task::batch(tasks)
    }

    fn simulate(&mut self, mode: panda_core::qemu::BootMode) {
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
                // Core already knows what this failure means and what the user
                // should do about it, so the toast quotes that rather than the
                // variant name.
                let failure = problem.failure();
                self.toast(
                    format!("{}（{}）", failure.def.title, failure.code()),
                    true,
                );
            }
        }
    }

    fn toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.session.toast = Some(Toast {
            text: text.into(),
            is_error,
        });
    }

    // --- painting -----------------------------------------------------------

    pub fn view(&self) -> Element<'_, App> {
        let skin = self.skin();

        let base: Element<'_, App> = container(
            Column::with_children(vec![self.title_bar(skin), self.workspace(skin)])
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(style::page(skin))
        .into();

        let mut stack = Stack::new().push(base);

        if self.session.dialog.is_some() {
            stack = stack.push(self.overlay(skin));
        }

        if let Some(toast) = &self.session.toast {
            stack = stack.push(toast_bar(toast, skin));
        }

        stack.into()
    }

    /// The 52px title bar. Only minimise and close: the window is decorative
    /// elsewhere, and a maximise button on a fixed-size layout invites trouble.
    fn title_bar(&self, skin: Skin) -> Element<'_, App> {
        let mark = container(icons::brand(
            metrics::LOGO_GLYPH,
            skin.primary(),
            skin.card(),
        ))
        .width(Length::Fixed(metrics::LOGO_TILE))
        .height(Length::Fixed(metrics::LOGO_TILE))
        .center_x(Length::Fixed(metrics::LOGO_TILE))
        .center_y(Length::Fixed(metrics::LOGO_TILE))
        .style(style::icon_tile(true, skin));

        let drag = mouse_area(
            row![
                mark,
                text(brand::PRODUCT_NAME)
                    .size(14)
                    .font(skin.ui_font())
                    .color(skin.title())
            ]
            .spacing(10.0)
            .align_y(Alignment::Center)
            .padding(Padding::from([0.0, 16.0]))
            .width(Length::Fill),
        )
        .on_press(App::Drag);

        row![
            drag,
            chrome_button(Glyph::Minimize, App::Session(Core::Minimize), skin),
            chrome_button(Glyph::Close, App::Session(Core::Close), skin),
        ]
        .width(Length::Fill)
        .height(Length::Fixed(metrics::TITLEBAR_HEIGHT))
        .align_y(Alignment::Center)
        .into()
    }

    fn workspace(&self, skin: Skin) -> Element<'_, App> {
        row![
            self.rail(skin),
            pages::workspace(&self.session, skin)
        ]
        .spacing(metrics::BODY_GAP)
        .padding(Padding {
            top: 0.0,
            right: metrics::BODY_PADDING,
            bottom: metrics::BODY_PADDING,
            left: metrics::BODY_PADDING,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    // --- sidebar ------------------------------------------------------------

    fn rail(&self, skin: Skin) -> Element<'_, App> {
        let folded = self.session.prefs.sidebar_folded;
        let icon_only = folded && self.session.prefs.fold_text == FoldText::Hide;

        let width = if !folded {
            metrics::SIDEBAR_WIDTH
        } else if icon_only {
            metrics::SIDEBAR_FOLDED_ICON_ONLY
        } else {
            metrics::SIDEBAR_FOLDED
        };

        let mut items: Vec<Element<'_, App>> = vec![self.fold_toggle(skin, folded, icon_only)];

        for section in Section::PRODUCTION {
            items.push(self.nav_item(section, skin, folded, icon_only));
        }

        items.push(Space::new(Length::Fill, Length::Fill).into());

        let tip = self.session.update_tip();
        if tip.is_visible() {
            items.push(self.update_tab(tip, skin, folded, icon_only));
        }

        if icon_only {
            items.push(
                container(
                    text(self.session.section.label())
                        .size(12)
                        .font(skin.ui_font())
                        .color(skin.primary()),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .padding(Padding::from([6.0, 0.0]))
                .into(),
            );
        }

        for section in Section::PINNED {
            items.push(self.nav_item(section, skin, folded, icon_only));
        }

        container(Column::with_children(items).spacing(4.0))
            .width(Length::Fixed(width))
            .height(Length::Fill)
            .padding(Padding::from([10.0, 8.0]))
            .style(style::rail(skin))
            .into()
    }

    /// The fold switch at the top of the rail. It always shows where the rail
    /// is going, not where it is.
    fn fold_toggle(&self, skin: Skin, folded: bool, icon_only: bool) -> Element<'_, App> {
        let glyph = if folded { Glyph::Forward } else { Glyph::Back };

        if icon_only {
            return button(icons::icon(glyph, 15.0, skin.t60()))
                .width(Length::Fill)
                .height(Length::Fixed(30.0))
                .padding(Padding::from([0.0, 0.0]))
                .style(style::button(Kind::Plain, skin.radius(8.0), skin))
                .on_press(App::Session(Core::ToggleSidebarFold))
                .into();
        }

        let label = if folded { "展开侧栏" } else { "收起侧栏" };

        // The two branches build different widget trees, so the binding has to
        // name the erased type the button actually takes.
        let content: Element<'_, App> = if folded {
            Column::with_children(vec![
                icons::icon(glyph, 15.0, skin.t60()),
                text(label)
                    .size(11)
                    .font(skin.ui_font())
                    .color(skin.t60())
                    .into(),
            ])
            .spacing(3.0)
            .align_x(Alignment::Center)
            .into()
        } else {
            row![
                icons::icon(glyph, 15.0, skin.t60()),
                text(label).size(12).font(skin.ui_font()).color(skin.t60())
            ]
            .spacing(8.0)
            .align_y(Alignment::Center)
            .into()
        };

        button(content)
            .width(Length::Fill)
            .padding(Padding::from([6.0, 8.0]))
            .style(style::button(Kind::Plain, skin.radius(8.0), skin))
            .on_press(App::Session(Core::ToggleSidebarFold))
            .into()
    }

    fn nav_item(
        &self,
        section: Section,
        skin: Skin,
        folded: bool,
        icon_only: bool,
    ) -> Element<'_, App> {
        let chosen = self.session.section == section;
        let glyph = glyph_for(section);
        let colour = if chosen { skin.primary() } else { skin.t75() };

        if icon_only {
            let tile = icon_tile(
                glyph,
                metrics::NAV_ICON_TILE_FOLDED,
                metrics::NAV_GLYPH_FOLDED,
                colour,
                chosen,
                skin,
            );

            return button(tile)
                .width(Length::Fill)
                .padding(Padding::from([8.0, 4.0]))
                .style(style::nav(chosen, skin))
                .on_press(App::Session(Core::Navigate(section)))
                .into();
        }

        if folded {
            // Icon on top, name underneath, the pair centred — the rail reads as
            // a column of labelled tiles rather than a strip of anonymous ones.
            let tile = icon_tile(
                glyph,
                metrics::NAV_ICON_TILE_FOLDED,
                metrics::NAV_GLYPH_FOLDED,
                colour,
                chosen,
                skin,
            );

            let content: Element<'_, App> = Column::with_children(vec![
                tile,
                text(section.label())
                    .size(12)
                    .font(skin.ui_font())
                    .color(colour)
                    .into(),
            ])
            .spacing(5.0)
            .align_x(Alignment::Center)
            .into();

            return button(content)
                .width(Length::Fill)
                .padding(Padding::from([9.0, 4.0]))
                .style(style::nav(chosen, skin))
                .on_press(App::Session(Core::Navigate(section)))
                .into();
        }

        let tile = icon_tile(
            glyph,
            metrics::NAV_ICON_TILE,
            18.0,
            colour,
            chosen,
            skin,
        );

        let content = row![
            tile,
            text(section.label())
                .size(14)
                .font(skin.ui_font())
                .color(colour)
        ]
        .spacing(10.0)
        .align_y(Alignment::Center);

        button(content)
            .width(Length::Fill)
            .height(Length::Fixed(metrics::NAV_ROW_HEIGHT))
            .padding(Padding::from([0.0, 10.0]))
            .style(style::nav(chosen, skin))
            .on_press(App::Session(Core::Navigate(section)))
            .into()
    }

    /// The small tab above the pinned group.
    fn update_tab(
        &self,
        tip: UpdateTip,
        skin: Skin,
        folded: bool,
        icon_only: bool,
    ) -> Element<'_, App> {
        let headline = tip.headline();
        let detail = tip.detail(&self.session.state);

        let badge = container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fixed(7.0))
            .height(Length::Fixed(7.0))
            .style(style::section_bar(skin));

        let body: Element<'_, App> = if icon_only || folded {
            Column::with_children(vec![
                icons::icon(Glyph::ArrowUp, 18.0, skin.primary()),
                text(headline)
                    .size(11)
                    .font(skin.ui_font())
                    .color(skin.primary())
                    .into(),
            ])
            .spacing(4.0)
            .align_x(Alignment::Center)
            .into()
        } else {
            row![
                icons::icon(Glyph::ArrowUp, 18.0, skin.primary()),
                Column::with_children(vec![
                    text(headline)
                        .size(13)
                        .font(skin.ui_font())
                        .color(skin.primary())
                        .into(),
                    text(detail)
                        .size(11)
                        .font(skin.ui_font())
                        .color(skin.t60())
                        .into(),
                ])
                .spacing(1.0)
                .width(Length::Fill),
                badge
            ]
            .spacing(8.0)
            .align_y(Alignment::Center)
            .into()
        };

        // A button rather than a plain container: the tab is the only way into
        // the upgrade offer, so it has to be pressable.
        button(body)
            .width(Length::Fill)
            .padding(Padding::from([8.0, 10.0]))
            .style(style::tinted(skin))
            .on_press(App::OpenUpdate)
            .into()
    }

    // --- the dialog layer ---------------------------------------------------

    fn overlay(&self, skin: Skin) -> Element<'_, App> {
        let panel = pages::dialog(self.session.dialog.as_ref(), skin);

        let shell = container(panel)
            .width(Length::Fixed(metrics::DIALOG_WIDTH))
            .style(style::dialog(skin));

        container(shell)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(style::scrim(skin))
            .into()
    }
}

/// The icon tile used by navigation rows and page headers.
fn icon_tile<'a>(
    glyph: Glyph,
    size: f32,
    glyph_size: f32,
    colour: iced::Color,
    filled: bool,
    skin: Skin,
) -> Element<'a, App> {
    container(icons::icon(glyph, glyph_size, colour))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(style::icon_tile(filled, skin))
        .into()
}

fn chrome_button<'a>(glyph: Glyph, message: App, skin: Skin) -> Element<'a, App> {
    button(icons::icon(glyph, 13.0, skin.t60()))
        .width(Length::Fixed(metrics::WINDOW_BUTTON_W))
        .height(Length::Fixed(metrics::WINDOW_BUTTON_H))
        .padding(Padding::from([0.0, 0.0]))
        .style(style::button(Kind::Plain, skin.radius(8.0), skin))
        .on_press(message)
        .into()
}

/// The toast, pinned to the bottom centre of the window.
fn toast_bar<'a>(toast: &'a Toast, skin: Skin) -> Element<'a, App> {
    let text_colour = if toast.is_error {
        skin.caution()
    } else {
        skin.title()
    };

    let badge = container(Space::new(Length::Fill, Length::Fill))
        .width(Length::Fixed(7.0))
        .height(Length::Fixed(7.0))
        .style(style::dot(if toast.is_error {
            skin.caution()
        } else {
            skin.success()
        }));

    let bar = container(
        row![
            badge,
            text(toast.text.clone())
                .size(13)
                .font(skin.ui_font())
                .color(text_colour)
        ]
        .spacing(9.0)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([10.0, 18.0]))
    .style(style::dialog(skin));

    container(mouse_area(bar).on_press(App::Session(Core::DismissToast)))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::End)
        .center_x(Length::Fill)
        // Lifted off the bottom edge so the bar reads as a floating chip rather
        // than a status strip welded to the window.
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 24.0,
            left: 0.0,
        })
        .into()
}

/// The navigation glyph for a section.
pub fn glyph_for(section: Section) -> Glyph {
    match section {
        Section::Home => Glyph::Home,
        Section::Usb => Glyph::Usb,
        Section::Iso => Glyph::Disc,
        Section::Local => Glyph::Drive,
        Section::Settings => Glyph::Gear,
        Section::About => Glyph::Info,
    }
}
