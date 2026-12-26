//! Shared building blocks reproducing the finalized Iced components in CPUI.
//!
//! Spacing discipline (`ui-spacing-check`):
//! * Page outer horizontal padding and rail-to-content horizontal gap share the
//!   previous baseline `16` (`PAD_OUTER_X = 16`, `GAP_RAIL_CONTENT = 16`), so the
//!   left outer gutter equals the gutter on the right of the nav Tab rail.
//! * `SCROLLBAR_SLOT = 8` is an explicit right-hand lane for the scrollbar so it
//!   never crowds or overlaps card right edges.
//! * Card inner padding is symmetric left/right (`CARD_PX = 24`) and top/bottom
//!   (`CARD_PY = 16`); `GAP_SECTION = 12` separates sections and in-card rows.
//! * Every fixed-height row sets `items_center()` explicitly; long paths and
//!   names sit on `w_fill()` columns with `.truncate()` so trailing controls
//!   stay inside the card's right padding.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;

use cpui::{Color, Container, Style, Ui};
use pandape_maker_core::tokens::{RADIUS_LARGE, metrics};

use crate::icons::{self, Glyph};
use crate::motion::{EASE_TAU, Ease};
use crate::theme::{Skin, deepen, mix_color};

thread_local! {
    static ANIM_ENABLED: Cell<bool> = const { Cell::new(true) };
    static CONTROL_ANIMS: RefCell<HashMap<String, (Ease, Instant)>> = RefCell::new(HashMap::new());
}

/// Set once per `App::ui` from preferences so every kit control knows whether
/// to animate or snap.
pub fn set_animations_enabled(on: bool) {
    ANIM_ENABLED.with(|cell| cell.set(on));
}

/// Eased 0..=1 progress toward `on` for a switch / segmented item / tab.
/// Requests continuous vsync frames (`ui.request_repaint`) while moving.
fn control_progress(ui: &mut Ui<'_>, key: &str, on: bool) -> f32 {
    let enabled = ANIM_ENABLED.with(|c| c.get());
    CONTROL_ANIMS.with(|m| {
        let mut map = m.borrow_mut();
        let now = Instant::now();
        let initial = if on { 1.0 } else { 0.0 };
        let (ease, last) = map
            .entry(key.to_string())
            .or_insert((Ease::new(initial, EASE_TAU, 0.004), now));
        let dt = now.duration_since(*last).as_secs_f32().min(0.05);
        *last = now;
        if !enabled {
            ease.snap(initial);
            return ease.current;
        }
        ease.set_target(initial);
        if ease.step(dt) {
            ui.request_repaint();
        }
        ease.current.clamp(0.0, 1.0)
    })
}

pub const PAD_OUTER_X: f32 = 16.0;
pub const GAP_RAIL_CONTENT: f32 = 16.0;
pub const SCROLLBAR_SLOT: f32 = 8.0;
pub const CARD_PX: f32 = 24.0;
pub const CARD_PY: f32 = 16.0;
pub const GAP_SECTION: f32 = 12.0;
/// Page content top inset below the window title bar (applies to rail and header alike).
pub const PAGE_TOP_PAD: f32 = 12.0;
/// Uniform page-header band height on every page, so the island pill and title line up.
pub const PAGE_HEADER_H: f32 = 56.0;
pub const HEADER_ICON_TILE: f32 = 40.0;
pub const HEADER_TITLE_SIZE: f32 = 22.0;
pub const HEADER_TITLE_LH: f32 = 28.0;
pub const HEADER_SUB_SIZE: f32 = 12.0;
pub const HEADER_SUB_LH: f32 = 18.0;
/// Shared fixed width of every pinned bottom-bar button across pages.
pub const BAR_BUTTON_W: f32 = 150.0;
pub const GAP_CARD_H: f32 = 16.0;
pub const GAP_ROW: f32 = 12.0;
pub const GAP_INLINE: f32 = 8.0;
pub const FIELD_LABEL_W: f32 = 110.0;
pub const FIELD_LABEL_GAP: f32 = 16.0;

pub fn icon(ui: &mut Ui<'_>, glyph: Glyph, size: f32, color: Color) {
    icons::icon(ui, glyph, size, color);
}

pub fn two_tone_icon(ui: &mut Ui<'_>, glyph: Glyph, size: f32, fg: Color, hole: Color) {
    icons::icon_two_tone(ui, glyph, size, fg, hole);
}

pub fn card_radius(skin: Skin) -> f32 {
    skin.radius(RADIUS_LARGE)
}

pub fn card<'u, 'a>(ui: &'u mut Ui<'a>, skin: Skin) -> Container<'u, 'a> {
    ui.container(
        Style::column()
            .w_fill()
            .px(CARD_PX)
            .py(CARD_PY)
            .gap(GAP_SECTION)
            .bg(skin.card())
            .rounded(card_radius(skin)),
    )
}

pub fn divider(ui: &mut Ui<'_>, skin: Skin) {
    ui.container(Style::row().w_fill().h(1).bg(skin.divider()))
        .children(|_| {});
}

pub fn section(ui: &mut Ui<'_>, title: &str, skin: Skin) {
    ui.container(Style::row().w_fill().h(24).items_center().gap(10))
        .children(|ui| {
            ui.container(Style::row().size(4, 16).rounded(2).bg(skin.primary()))
                .children(|_| {});
            ui.text(title).text_size(18).text_color(skin.title());
        });
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Regular,
    Plain,
    Danger,
    DangerSoft,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BtnWidth {
    Shrink,
    Fill,
    Fixed(f32),
}

fn button_colors(kind: BtnKind, enabled: bool, skin: Skin) -> (Color, Color, Color) {
    let clear = Color::hex(0x000000).alpha(0.0);
    if !enabled {
        return match kind {
            BtnKind::Primary | BtnKind::Danger => {
                let base = if kind == BtnKind::Primary { skin.primary() } else { skin.caution() };
                (mix_color(base, skin.card(), 0.5), skin.on_primary(), mix_color(base, skin.card(), 0.5))
            }
            BtnKind::Regular => (skin.regular(), skin.t40(), skin.regular()),
            BtnKind::Plain | BtnKind::DangerSoft => (clear, skin.t40(), clear),
        };
    }
    match kind {
        BtnKind::Primary => (skin.primary(), skin.on_primary(), deepen(skin.primary(), 0.07)),
        BtnKind::Regular => (skin.regular(), skin.content(), skin.regular_hover()),
        BtnKind::Plain => (clear, skin.content(), skin.plain_hover()),
        BtnKind::Danger => (skin.caution(), Color::hex(0xFFFFFF), deepen(skin.caution(), 0.07)),
        BtnKind::DangerSoft => {
            let bg = mix_color(skin.caution(), skin.card(), 0.88);
            let hover = mix_color(skin.caution(), skin.card(), 0.82);
            (bg, skin.caution(), hover)
        }
    }
}

fn action_inner(
    ui: &mut Ui<'_>,
    label: &str,
    glyph: Option<Glyph>,
    kind: BtnKind,
    width: BtnWidth,
    enabled: bool,
    inline: bool,
    skin: Skin,
) -> bool {
    let (h, padx, font, radius) = if inline {
        (32.0, 14.0, 13.0, 8.0)
    } else {
        (40.0, 20.0, 14.0, 12.0)
    };
    let (bg, fg, hover_bg) = button_colors(kind, enabled, skin);
    let mut style = Style::row()
        .h(h)
        .px(padx)
        .items_center()
        .justify_center()
        .gap(6)
        .rounded(skin.radius(radius))
        .bg(bg);
    match width {
        BtnWidth::Shrink => {}
        BtnWidth::Fill => style = style.w_fill(),
        BtnWidth::Fixed(w) => style = style.w(w),
    }

    let container = ui
        .container(style)
        .disabled(!enabled)
        .hover(move |s| if enabled { s.bg(hover_bg) } else { s })
        .active(move |s| if enabled { s.bg(hover_bg) } else { s });
    let (_, resp) = container.children_with_response(|ui| {
        if let Some(g) = glyph {
            icons::icon(ui, g, 15.0, fg);
        }
        ui.text(label).text_size(font).text_color(fg);
    });

    if enabled && resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    enabled && resp.clicked()
}

pub fn action(
    ui: &mut Ui<'_>,
    label: &str,
    glyph: Option<Glyph>,
    kind: BtnKind,
    width: BtnWidth,
    enabled: bool,
    skin: Skin,
) -> bool {
    action_inner(ui, label, glyph, kind, width, enabled, false, skin)
}

pub fn action_inline(
    ui: &mut Ui<'_>,
    label: &str,
    glyph: Option<Glyph>,
    kind: BtnKind,
    enabled: bool,
    skin: Skin,
) -> bool {
    action_inner(ui, label, glyph, kind, BtnWidth::Shrink, enabled, true, skin)
}

pub fn icon_button(
    ui: &mut Ui<'_>,
    glyph: Glyph,
    size: f32,
    glyph_size: f32,
    color: Color,
    skin: Skin,
) -> bool {
    icon_button_style(ui, glyph, size, size, glyph_size, color, skin, skin.plain_hover())
}

pub fn icon_button_style(
    ui: &mut Ui<'_>,
    glyph: Glyph,
    w: f32,
    h: f32,
    glyph_size: f32,
    color: Color,
    skin: Skin,
    hover_bg: Color,
) -> bool {
    let (_, resp) = ui
        .container(
            Style::row()
                .size(w, h)
                .items_center()
                .justify_center()
                .rounded(skin.radius(8.0)),
        )
        .hover(move |s| s.bg(hover_bg))
        .children_with_response(|ui| {
            icons::icon(ui, glyph, glyph_size, color);
        });
    if resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    resp.clicked()
}

pub fn chrome_button(ui: &mut Ui<'_>, glyph: Glyph, close: bool, skin: Skin) -> bool {
    let hover = if close { skin.caution_tint(0.14) } else { skin.regular_hover() };
    icon_button_style(
        ui,
        glyph,
        metrics::WINDOW_BUTTON_W,
        metrics::WINDOW_BUTTON_H,
        14.0,
        skin.t60(),
        skin,
        hover,
    )
}

// ---------------------------------------------------------------------------
// Tiles, chips, switches, rows
// ---------------------------------------------------------------------------

pub fn icon_tile(ui: &mut Ui<'_>, glyph: Glyph, tile: f32, glyph_size: f32, skin: Skin) {
    ui.container(
        Style::row()
            .size(tile, tile)
            .items_center()
            .justify_center()
            .bg(skin.regular())
            .rounded(skin.radius(10.0)),
    )
    .children(|ui| {
        icons::icon(ui, glyph, glyph_size, skin.content());
    });
}

pub fn row_tile(ui: &mut Ui<'_>, glyph: Glyph, skin: Skin) {
    icon_tile(ui, glyph, 40.0, 20.0, skin);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipTone {
    Accent,
    Ready,
    Caution,
    Plain,
}

pub fn chip(ui: &mut Ui<'_>, text: &str, tone: ChipTone, skin: Skin) {
    let (bg, fg) = match tone {
        ChipTone::Accent => (skin.regular(), skin.primary()),
        ChipTone::Ready => (skin.success_tint(0.14), skin.success()),
        ChipTone::Caution => (skin.caution_tint(0.12), skin.caution()),
        ChipTone::Plain => (skin.on_page(0.06), skin.t75()),
    };
    ui.container(
        Style::row()
            .h(26)
            .px(10)
            .items_center()
            .justify_center()
            .rounded(13)
            .bg(bg),
    )
    .children(|ui| {
        ui.text(text).text_size(12).text_color(fg);
    });
}

pub fn pill(ui: &mut Ui<'_>, text: &str, accent: bool, skin: Skin) {
    chip(ui, text, if accent { ChipTone::Accent } else { ChipTone::Plain }, skin);
}

pub fn switch(ui: &mut Ui<'_>, on: bool, skin: Skin, key: &str) -> bool {
    let t = control_progress(ui, &format!("sw:{key}"), on);
    let track_bg = mix_color(skin.regular_active(), skin.primary(), t);
    let knob_bg = if skin.is_dark() {
        Color::hex(0xdcdce6)
    } else {
        Color::hex(0xffffff)
    };
    let style = Style::row()
        .size(46, 26)
        .p(3)
        .items_center()
        .justify_start()
        .rounded(13)
        .bg(track_bg);
    let (_, resp) = ui.container(style).children_with_response(|ui| {
        // Travel = 46 - 2*3 padding - 20 knob = 20 DIP from left to right.
        ui.container(Style::row().size(20, 20).rounded(10).bg(knob_bg).offset(20.0 * t, 0.0))
            .children(|_| {});
    });
    if resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    resp.clicked()
}

pub fn list_row<'a>(
    ui: &mut Ui<'a>,
    glyph: Glyph,
    title: impl Into<String>,
    detail: impl Into<String>,
    clickable: bool,
    skin: Skin,
    trailing: impl FnOnce(&mut Ui<'a>),
) -> bool {
    let title = title.into();
    let detail = detail.into();
    let style = Style::row()
        .w_fill()
        .px(16)
        .py(14)
        .items_center()
        .gap(14)
        .bg(skin.card())
        .border(1, skin.primary_alpha(0.15))
        .rounded(card_radius(skin));
    let mut c = ui.container(style);
    if clickable {
        c = c.hover(|s| s.bg(skin.card_hover()));
    }
    let (_, resp) = c.children_with_response(|ui| {
        row_tile(ui, glyph, skin);
        ui.column().w_fill().gap(2).children(|ui| {
            ui.text(&title).text_size(14).text_color(skin.t90()).w_fill().truncate();
            ui.text(&detail).text_size(12).text_color(skin.t50()).w_fill();
        });
        trailing(ui);
    });
    if clickable && resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    clickable && resp.clicked()
}

pub fn quick_card(ui: &mut Ui<'_>, glyph: Glyph, title: &str, detail: &str, skin: Skin) -> bool {
    let (_, resp) = ui
        .container(
            Style::column()
                .w_fill()
                .px(22)
                .py(18)
                .gap(8)
                .items_start()
                .bg(skin.card())
                .border(1, skin.primary_alpha(0.15))
                .rounded(card_radius(skin)),
        )
        .hover(|s| s.bg(skin.card_hover()))
        .active(|s| s.bg(skin.card_active()))
        .children_with_response(|ui| {
            row_tile(ui, glyph, skin);
            ui.text(title).text_size(15).text_color(skin.t90()).w_fill();
            ui.text(detail).text_size(12).text_color(skin.t50()).w_fill();
        });
    if resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    resp.clicked()
}

// ---------------------------------------------------------------------------
// Forms and setting rows
// ---------------------------------------------------------------------------

/// Old `widgets::field`: 110px label on the left, control + optional hint on
/// the right, vertically centred as one row with 16px between them.
pub fn field<'a>(
    ui: &mut Ui<'a>,
    label: &str,
    hint: Option<&str>,
    skin: Skin,
    control: impl FnOnce(&mut Ui<'a>),
) {
    ui.container(Style::row().w_fill().items_center().gap(FIELD_LABEL_GAP))
        .children(|ui| {
            ui.text(label).text_size(14).text_color(skin.t90()).w(FIELD_LABEL_W);
            ui.container(Style::column().w_fill().gap(GAP_INLINE)).children(|ui| {
                control(ui);
                if let Some(text) = hint {
                    if !text.is_empty() {
                        ui.text(text).text_size(12).text_color(skin.t60()).w_fill();
                    }
                }
            });
        });
}

pub fn setting_row<'a>(
    ui: &mut Ui<'a>,
    glyph: Option<Glyph>,
    title: &str,
    desc: &str,
    skin: Skin,
    trailing: impl FnOnce(&mut Ui<'a>),
) {
    ui.container(Style::row().w_fill().items_center().gap(16)).children(|ui| {
        if let Some(glyph) = glyph {
            icon_tile(ui, glyph, 30.0, 17.0, skin);
        }
        ui.column().w_fill().gap(3).children(|ui| {
            ui.text(title).text_size(14).text_color(skin.t90()).w_fill().truncate();
            if !desc.is_empty() {
                ui.text(desc).text_size(12).text_color(skin.t50()).w_fill();
            }
        });
        ui.container(Style::row().items_center().gap(GAP_INLINE)).children(trailing);
    });
}

pub fn toggle_row(
    ui: &mut Ui<'_>,
    glyph: Option<Glyph>,
    title: &str,
    desc: &str,
    value: bool,
    skin: Skin,
    out: &mut Vec<crate::app::Action>,
    make: impl Fn(bool) -> crate::app::Action,
) {
    setting_row(ui, glyph, title, desc, skin, |ui| {
        if switch(ui, value, skin, title) {
            out.push(make(!value));
        }
    });
}

pub fn code_pill(ui: &mut Ui<'_>, text: &str, accent: bool, skin: Skin) {
    ui.container(
        Style::row()
            .px(10)
            .py(6)
            .rounded(skin.radius(8.0))
            .bg(skin.regular()),
    )
    .children(|ui| {
        ui.text(text).text_size(12).text_color(if accent { skin.primary() } else { skin.text() });
    });
}

pub fn notice_strip(ui: &mut Ui<'_>, text: &str, skin: Skin) {
    ui.container(
        Style::row()
            .w_fill()
            .px(12)
            .py(10)
            .items_center()
            .gap(10)
            .bg(skin.caution_tint(0.10))
            .rounded(skin.radius(12.0)),
    )
    .children(|ui| {
        icons::icon(ui, Glyph::Warn, 15.0, skin.caution());
        ui.text(text).text_size(12).text_color(skin.caution()).w_fill();
    });
}

pub fn progress(ui: &mut Ui<'_>, fraction: f32, skin: Skin) {
    let track_w = ui.available_width();
    let frac = fraction.clamp(0.0, 1.0);
    ui.container(Style::row().w_fill().h(12).rounded(6).bg(skin.on_page(0.08)))
        .children(|ui| {
            if frac > 0.0 {
                ui.container(
                    Style::row()
                        .w((track_w * frac).max(8.0))
                        .h_fill()
                        .rounded(6)
                        .bg(skin.primary()),
                )
                .children(|_| {});
            }
        });
}

/// Soft-tinted segmented strip (old `widgets::segmented`). Returns the newly
/// clicked value when selection changed.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui<'_>,
    options: &[(T, &str)],
    selected: T,
    fill: bool,
    skin: Skin,
) -> Option<T> {
    let mut track = Style::row()
        .p(3)
        .gap(4)
        .items_center()
        .bg(skin.regular())
        .rounded(skin.radius(10.0));
    if fill {
        track = track.w_fill();
    }
    let mut chosen_new: Option<T> = None;
    // Unique key per option-set: `line!()` alone is this function's own line and
    // made every segmented control on the same page share animation state.
    let group_key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (_, label) in options {
            label.hash(&mut h);
        }
        h.finish()
    };
    ui.container(track).children(|ui| {
        for (idx, (value, label)) in options.iter().enumerate() {
            let on = *value == selected;
            let t = control_progress(ui, &format!("seg:{group_key}:{idx}"), on);
            let mut item = Style::row()
                .h(32)
                .px(16)
                .items_center()
                .justify_center()
                .rounded(skin.radius(8.0))
                .bg(mix_color(skin.regular(), skin.card(), t));
            if fill {
                item = item.w_fill();
            }
            let mut c = ui.container(item);
            if !on {
                c = c.hover(|s| s.bg(skin.plain_hover()));
            }
            let fg = mix_color(skin.t60(), skin.title(), t);
            let (_, resp) = c.children_with_response(|ui| {
                ui.text(*label).text_size(14).text_color(fg);
            });
            if resp.hovered() {
                ui.set_cursor(cpui::CursorIcon::Pointer);
            }
            if resp.clicked() && !on {
                chosen_new = Some(*value);
            }
        }
    });
    chosen_new
}

/// Underline tab strip (old `widgets::tabs`) over a full-width hairline.
pub fn tabs<T: Copy + PartialEq>(
    ui: &mut Ui<'_>,
    options: &[(&'static str, T)],
    selected: T,
    skin: Skin,
) -> Option<T> {
    let mut picked: Option<T> = None;
    ui.container(Style::column().w_fill().gap(0)).children(|ui| {
        ui.container(Style::row().w_fill().h(42).px(4).gap(4).items_end())
            .children(|ui| {
                for (idx, (label, value)) in options.iter().enumerate() {
                    let on = *value == selected;
                    let t = control_progress(ui, &format!("tab:{}:{}", line!(), idx), on);
                    let tab_style = Style::column()
                        .w(96)
                        .h(42)
                        .items_center()
                        .pt(10)
                        .gap(9);
                    let fg = mix_color(skin.t60(), skin.title(), t);
                    let bar_w = 64.0 * t;
                    let (_, resp) = ui.container(tab_style).children_with_response(|ui| {
                        ui.text(*label).text_size(14).text_color(fg);
                        ui.container(Style::row().w(bar_w).h(3).rounded(2).bg(skin.primary()))
                            .children(|_| {});
                    });
                    if resp.hovered() {
                        ui.set_cursor(cpui::CursorIcon::Pointer);
                    }
                    if resp.clicked() && !on {
                        picked = Some(*value);
                    }
                }
            });
    });
    picked
}
