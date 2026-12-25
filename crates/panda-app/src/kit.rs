//! Shared spacing constants and small building blocks for the CPUI interface.
//!
//! Spacing discipline (checked on every UI change per `ui-spacing-check`):
//!
//! * `PAD_OUTER` is both the page margin and the card's four-sided inner padding
//!   — left equals right, top equals bottom, with no trailing half-gap below the
//!   last child (flex `gap` only separates children).
//! * `GAP_SECTION` separates cards and major blocks; `GAP_ROW` separates setting
//!   rows inside a card; `GAP_INLINE` separates items on one line.
//! * Fixed-height rows explicitly set `.items_center()`. Setting rows use a
//!   fixed `HEAD_H` title row and put the trailing control in an equally tall
//!   `.self_start()` row, so a two-line description never drags the icon or the
//!   switch off the first title line's baseline.

use cpui::{Color, Container, Ui};
use panda_core::tokens::RADIUS_LARGE;

use crate::app::Action;
use crate::icons::Glyph;
use crate::theme::Skin;

pub const PAD_OUTER: f32 = 20.0;
pub const GAP_SECTION: f32 = 16.0;
pub const GAP_ROW: f32 = 12.0;
pub const GAP_INLINE: f32 = 8.0;
pub const HEAD_H: f32 = 32.0;

pub fn icon(ui: &mut Ui<'_>, glyph: Glyph, size: f32, color: Color) {
    ui.icon(glyph.icon()).size(size).text_color(color);
}

pub fn dot(ui: &mut Ui<'_>, color: Color, diameter: f32) {
    ui.container(cpui::Style::row().size(diameter, diameter).rounded(diameter / 2.0).bg(color))
        .children(|_| {});
}

/// Card surface: pure card background, rounded, no border, no heavy shadow.
pub fn card<'u, 'a>(ui: &'u mut Ui<'a>, skin: Skin) -> Container<'u, 'a> {
    ui.column()
        .w_fill()
        .p(PAD_OUTER)
        .gap(GAP_SECTION)
        .bg(skin.card())
        .rounded(skin.card_radius())
}

/// Card intended for a stack of setting rows (`GAP_ROW` between rows).
pub fn rows_card<'u, 'a>(ui: &'u mut Ui<'a>, skin: Skin) -> Container<'u, 'a> {
    ui.column()
        .w_fill()
        .p(PAD_OUTER)
        .gap(GAP_ROW)
        .bg(skin.card())
        .rounded(skin.card_radius())
}

pub fn section_title(ui: &mut Ui<'_>, title: &str, skin: Skin) {
    ui.row()
        .w_fill()
        .h(24)
        .items_center()
        .gap(GAP_INLINE)
        .children(|ui| {
            ui.container(cpui::Style::row().size(4, 16).rounded(2).bg(skin.primary()))
                .children(|_| {});
            ui.text(title).text_size(15).font_semibold().text_color(skin.title());
        });
}

/// Label on top, control underneath, optional 12px hint below that.
pub fn field<'a>(
    ui: &mut Ui<'a>,
    label: &str,
    hint: Option<&str>,
    skin: Skin,
    control: impl FnOnce(&mut Ui<'a>),
) {
    ui.column().w_fill().gap(GAP_INLINE).children(|ui| {
        ui.text(label).text_size(13).text_color(skin.t75());
        control(ui);
        if let Some(text) = hint {
            if !text.is_empty() {
                ui.text(text).text_size(12).text_color(skin.t60()).w_fill();
            }
        }
    });
}

/// Setting row with optional leading glyph, title + wrapping description, and
/// right-aligned trailing controls. Left and right share the `HEAD_H` line.
pub fn setting_row<'a>(
    ui: &mut Ui<'a>,
    glyph: Option<Glyph>,
    title: &str,
    desc: &str,
    skin: Skin,
    trailing: impl FnOnce(&mut Ui<'a>),
) {
    ui.row()
        .w_fill()
        .items_start()
        .gap(GAP_SECTION)
        .children(|ui| {
            ui.column().w_fill().gap(4).children(|ui| {
                ui.row().h(HEAD_H).items_center().gap(GAP_INLINE).children(|ui| {
                    if let Some(glyph) = glyph {
                        icon(ui, glyph, 17.0, skin.primary());
                    }
                    ui.text(title).text_size(14).text_color(skin.text());
                });
                if !desc.is_empty() {
                    ui.text(desc).text_size(12).text_color(skin.t60()).w_fill();
                }
            });
            ui.row()
                .h(HEAD_H)
                .self_start()
                .items_center()
                .gap(GAP_INLINE)
                .children(trailing);
        });
}

pub fn toggle_row(
    ui: &mut Ui<'_>,
    glyph: Option<Glyph>,
    title: &str,
    desc: &str,
    value: bool,
    skin: Skin,
    out: &mut Vec<Action>,
    make: impl Fn(bool) -> Action + 'static,
) {
    setting_row(ui, glyph, title, desc, skin, |ui| {
        let mut local = value;
        let changed = ui.switch(&mut local, "").min_w(48).aria_label(title).changed();
        if changed {
            out.push(make(local));
        }
    });
}

pub fn chip(ui: &mut Ui<'_>, text: &str, bg: Color, fg: Color) {
    ui.row()
        .h(22)
        .px(8)
        .items_center()
        .justify_center()
        .bg(bg)
        .rounded(11)
        .children(|ui| {
            ui.text(text).text_size(11).text_color(fg);
        });
}

pub fn ready_chip(ui: &mut Ui<'_>, text: &str, skin: Skin) {
    chip(ui, text, skin.on_card(0.12), skin.primary());
}

/// Selectable tile with an icon above its label (quick start cards, custom PE
/// entries). Returns true when clicked.
pub fn tile<'a>(
    ui: &mut Ui<'a>,
    glyph: Glyph,
    title: &str,
    desc: &str,
    skin: Skin,
    body: impl FnOnce(&mut Ui<'a>),
) -> bool {
    let (_, resp) = ui
        .column()
        .w_fill()
        .p(GAP_ROW)
        .gap(GAP_INLINE)
        .rounded(skin.radius(RADIUS_LARGE - 4.0))
        .bg(skin.regular())
        .hover(|s| s.bg(skin.regular_hover()))
        .children_with_response(|ui| {
            ui.row().w_fill().h(28).items_center().gap(GAP_INLINE).children(|ui| {
                icon(ui, glyph, 20.0, skin.primary());
                ui.text(title).text_size(14).text_color(skin.text());
            });
            if !desc.is_empty() {
                ui.text(desc).text_size(12).text_color(skin.t60()).w_fill();
            }
            body(ui);
        });
    if resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    resp.clicked()
}

/// Clickable navigation row inside the sidebar.
pub fn nav_row<'a>(
    ui: &mut Ui<'a>,
    glyph: Glyph,
    label: &str,
    selected: bool,
    folded: bool,
    skin: Skin,
) -> bool {
    let bg = if selected { skin.regular() } else { skin.card() };
    let fg = if selected { skin.primary() } else { skin.t75() };

    let (_, resp) = if folded {
        ui.column()
            .w_fill()
            .h(54)
            .items_center()
            .justify_center()
            .gap(4)
            .rounded(skin.radius(10.0))
            .bg(bg)
            .hover(|s| s.bg(if selected { skin.regular_hover() } else { skin.plain_hover() }))
            .children_with_response(|ui| {
                icon(ui, glyph, 20.0, fg);
                ui.text(label).text_size(11).text_color(fg).line_clamp(1);
            })
    } else {
        ui.row()
            .w_fill()
            .h(44)
            .px(12)
            .items_center()
            .gap(10)
            .rounded(skin.radius(10.0))
            .bg(bg)
            .hover(|s| s.bg(if selected { skin.regular_hover() } else { skin.plain_hover() }))
            .children_with_response(|ui| {
                icon(ui, glyph, 18.0, fg);
                ui.text(label).text_size(13).text_color(fg);
            })
    };

    if resp.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    resp.clicked()
}
