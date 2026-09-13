//! Every widget style in the interface, in one place.
//!
//! Styles are produced as closures over a [`Skin`], which is what lets a
//! running window repaint itself when the accent hue changes: the closure is
//! rebuilt from the new token table on the next frame, so no style is cached
//! against a stale palette.

use iced::widget::{button, container, text_input};
use iced::{Background, Border, Color, Shadow, Theme};

use crate::theme::Skin;

/// What a button is for. The three families of the design, plus the two
/// danger variants the failure and uninstall flows need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Filled with the accent colour. Exactly one per screen.
    Primary,
    /// The tinted neutral: everything secondary.
    Regular,
    /// No background until hovered: window chrome and inline links.
    Plain,
    /// Filled warning red: a destructive confirmation.
    Danger,
    /// A tinted warning surface for the destructive action that is *not*
    /// the default.
    DangerSoft,
}

/// Blends towards black, for the pressed and hovered states of a filled button.
fn deep(color: Color, amount: f32) -> Color {
    Color {
        r: color.r * (1.0 - amount),
        g: color.g * (1.0 - amount),
        b: color.b * (1.0 - amount),
        a: color.a,
    }
}

/// Blends towards white, for the hovered state of a light surface.
fn light(color: Color, amount: f32) -> Color {
    Color {
        r: color.r + (1.0 - color.r) * amount,
        g: color.g + (1.0 - color.g) * amount,
        b: color.b + (1.0 - color.b) * amount,
        a: color.a,
    }
}

fn blend(from: Color, to: Color, amount: f32) -> Color {
    Color {
        r: from.r + (to.r - from.r) * amount,
        g: from.g + (to.g - from.g) * amount,
        b: from.b + (to.b - from.b) * amount,
        a: from.a + (to.a - from.a) * amount,
    }
}

fn border(radius: f32) -> Border {
    Border {
        radius: radius.into(),
        ..Border::default()
    }
}

// --- buttons ----------------------------------------------------------------

pub fn button(kind: Kind, radius: f32, skin: Skin) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (background, text_color) = match kind {
            Kind::Primary => (
                match status {
                    button::Status::Active => skin.primary(),
                    button::Status::Hovered => deep(skin.primary(), 0.07),
                    button::Status::Pressed => deep(skin.primary(), 0.15),
                    button::Status::Disabled => blend(
                        skin.primary(),
                        skin.card(),
                        0.5,
                    ),
                },
                skin.on_primary(),
            ),

            Kind::Regular => (
                match status {
                    button::Status::Active => skin.regular(),
                    button::Status::Hovered => skin.regular_hover(),
                    button::Status::Pressed => skin.regular_active(),
                    button::Status::Disabled => skin.regular(),
                },
                skin.content(),
            ),

            Kind::Plain => match status {
                button::Status::Active => (Color::TRANSPARENT, skin.content()),
                button::Status::Hovered => (skin.plain_hover(), skin.primary()),
                button::Status::Pressed => (skin.plain_active(), skin.primary()),
                button::Status::Disabled => (Color::TRANSPARENT, skin.t40()),
            },

            Kind::Danger => (
                match status {
                    button::Status::Active => skin.caution(),
                    button::Status::Hovered => deep(skin.caution(), 0.07),
                    button::Status::Pressed => deep(skin.caution(), 0.15),
                    button::Status::Disabled => blend(skin.caution(), skin.card(), 0.5),
                },
                Color::WHITE,
            ),

            Kind::DangerSoft => match status {
                button::Status::Hovered => (
                    blend(skin.caution(), skin.card(), 0.82),
                    deep(skin.caution(), 0.1),
                ),
                button::Status::Pressed => (
                    blend(skin.caution(), skin.card(), 0.74),
                    deep(skin.caution(), 0.18),
                ),
                _ => (blend(skin.caution(), skin.card(), 0.88), skin.caution()),
            },
        };

        button::Style {
            background: Some(Background::Color(background)),
            text_color,
            border: border(radius),
            shadow: Shadow::default(),
        }
    }
}

// --- containers -------------------------------------------------------------

/// The page background.
pub fn page(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.page())),
        ..container::Style::default()
    }
}

/// A card: a rounded surface with no border and no shadow, exactly like the web
/// theme — the depth comes from the lighter page behind it.
pub fn card(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.card())),
        border: border(skin.radius(16.0)),
        ..container::Style::default()
    }
}

/// A card that reacts to the pointer, for rows that are clickable.
pub fn card_button(active: bool, skin: Skin) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = match (active, status) {
            (_, button::Status::Pressed) => skin.card_active(),
            (_, button::Status::Hovered) => skin.card_hover(),
            (true, _) => skin.card(),
            (false, _) => skin.card(),
        };

        button::Style {
            background: Some(Background::Color(background)),
            text_color: skin.text(),
            border: border(skin.radius(16.0)),
            shadow: Shadow::default(),
        }
    }
}

/// The sidebar rail, one step lighter than the cards so the boundary between
/// navigation and content is visible.
pub fn rail(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.card())),
        border: border(skin.radius(16.0)),
        ..container::Style::default()
    }
}

/// The selected navigation row: an accent wash, no outline.
pub fn selected(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.on_card(0.10))),
        border: border(skin.radius(12.0)),
        ..container::Style::default()
    }
}

/// A navigation row.
///
/// The chosen row keeps its wash at every status — a selection that dims when
/// the pointer leaves is the kind of detail that makes a rail feel unfinished.
pub fn nav(chosen: bool, skin: Skin) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if chosen {
            Some(Background::Color(skin.on_card(0.10)))
        } else {
            match status {
                button::Status::Hovered => Some(Background::Color(skin.plain_hover())),
                button::Status::Pressed => Some(Background::Color(skin.plain_active())),
                _ => None,
            }
        };

        button::Style {
            background,
            text_color: if chosen { skin.primary() } else { skin.t75() },
            border: border(skin.radius(12.0)),
            shadow: Shadow::default(),
        }
    }
}

/// A hairline rule, one logical pixel tall.
pub fn line(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.divider())),
        ..container::Style::default()
    }
}

/// The dimmed backdrop behind a dialog.
pub fn scrim(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: if skin.is_dark() { 0.45 } else { 0.18 },
        })),
        ..container::Style::default()
    }
}

/// The dialog surface: a floating card, with a real shadow so it separates from
/// the page underneath.
pub fn dialog(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.card())),
        border: Border {
            color: skin.primary_alpha(0.12),
            width: 1.0,
            radius: skin.radius(18.0).into(),
        },
        shadow: Shadow {
            color: Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: if skin.is_dark() { 0.5 } else { 0.16 },
            },
            offset: iced::Vector::new(0.0, 8.0),
            blur_radius: 28.0,
        },
        ..container::Style::default()
    }
}

/// The icon tile in front of a navigation row or a field.
pub fn icon_tile(filled: bool, skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: if filled {
            Some(Background::Color(skin.regular()))
        } else {
            None
        },
        border: border(skin.radius(10.0)),
        ..container::Style::default()
    }
}

/// A translucent chip.
pub fn pill(accent: bool, skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(if accent {
            skin.regular()
        } else {
            skin.on_page(0.06)
        })),
        border: border(999.0),
        ..container::Style::default()
    }
}

/// The warning strip inside a confirmation.
pub fn notice(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.caution_tint(
            0.10,
            skin.tokens().card_bg,
        ))),
        border: border(skin.radius(12.0)),
        ..container::Style::default()
    }
}

/// The dashed-free slot a segmented control sits in.
pub fn segment_track(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.regular())),
        border: border(skin.radius(10.0)),
        ..container::Style::default()
    }
}

// --- segmented options ------------------------------------------------------

pub fn segment(chosen: bool, skin: Skin) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if chosen {
            Some(Background::Color(skin.card()))
        } else {
            match status {
                button::Status::Hovered => Some(Background::Color(skin.plain_hover())),
                button::Status::Pressed => Some(Background::Color(skin.plain_active())),
                _ => None,
            }
        };

        button::Style {
            background,
            text_color: if chosen { skin.title() } else { skin.t60() },
            border: border(skin.radius(8.0)),
            shadow: Shadow::default(),
        }
    }
}

// --- the switch -------------------------------------------------------------

pub fn track(on: bool, skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(if on {
            skin.primary()
        } else {
            skin.regular_active()
        })),
        border: border(13.0),
        ..container::Style::default()
    }
}

pub fn knob(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(if skin.is_dark() {
            Color::from_rgb(0.87, 0.87, 0.90)
        } else {
            Color::WHITE
        })),
        border: border(10.0),
        ..container::Style::default()
    }
}

/// The vertical accent bar in front of a section heading.
pub fn section_bar(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.primary())),
        border: border(2.0),
        ..container::Style::default()
    }
}

/// A small filled dot, used as a badge or a status lamp.
pub fn dot(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(color)),
        border: border(999.0),
        ..container::Style::default()
    }
}

/// The accent wash of the update tab: 12% of the hue over a card.
pub fn tinted(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.on_card(0.12))),
        border: border(skin.radius(12.0)),
        ..container::Style::default()
    }
}

// --- text input -------------------------------------------------------------

pub fn input(skin: Skin) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| {
        let (background, border_color) = match status {
            text_input::Status::Focused => (skin.card(), skin.primary()),
            text_input::Status::Hovered => (skin.card(), skin.primary_alpha(0.45)),
            _ => (skin.card(), skin.line()),
        };

        text_input::Style {
            background: Background::Color(background),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: skin.radius(10.0).into(),
            },
            icon: skin.t60(),
            placeholder: skin.t40(),
            value: skin.text(),
            selection: skin.primary_alpha(0.28),
        }
    }
}

/// The progress track, which is drawn as a container so no widget needs to know
/// about the accent colour.
pub fn progress_track(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.on_page(0.08))),
        border: border(4.0),
        ..container::Style::default()
    }
}

pub fn progress_fill(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.primary())),
        border: border(4.0),
        ..container::Style::default()
    }
}
