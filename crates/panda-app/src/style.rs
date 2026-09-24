//! Every widget style in the interface, in one place.
//!
//! Styles are produced as closures over a [`Skin`], which is what lets a
//! running window repaint itself when the accent hue changes: the closure is
//! rebuilt from the new token table on the next frame, so no style is cached
//! against a stale palette.

// The iced module is aliased because this file also exports a function called
// `button`: the name in scope has to be the widget's status and style types,
// not the constructor of a widget this layer never builds.
use iced::widget::{button as button_widget, container, text_input};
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

/// Blends two colours, for the disabled state of a filled button.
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

pub fn button(kind: Kind, radius: f32, skin: Skin) -> impl Fn(&Theme, button_widget::Status) -> button_widget::Style {
    move |_theme, status| {
        let (background, text_color) = match kind {
            Kind::Primary => (
                match status {
                    button_widget::Status::Active => skin.primary(),
                    button_widget::Status::Hovered => deep(skin.primary(), 0.07),
                    button_widget::Status::Pressed => deep(skin.primary(), 0.15),
                    button_widget::Status::Disabled => blend(
                        skin.primary(),
                        skin.card(),
                        0.5,
                    ),
                },
                skin.on_primary(),
            ),

            Kind::Regular => (
                match status {
                    button_widget::Status::Active => skin.regular(),
                    button_widget::Status::Hovered => skin.regular_hover(),
                    button_widget::Status::Pressed => skin.regular_active(),
                    button_widget::Status::Disabled => skin.regular(),
                },
                skin.content(),
            ),

            Kind::Plain => match status {
                button_widget::Status::Active => (Color::TRANSPARENT, skin.content()),
                button_widget::Status::Hovered => (skin.plain_hover(), skin.primary()),
                button_widget::Status::Pressed => (skin.plain_active(), skin.primary()),
                button_widget::Status::Disabled => (Color::TRANSPARENT, skin.t40()),
            },

            Kind::Danger => (
                match status {
                    button_widget::Status::Active => skin.caution(),
                    button_widget::Status::Hovered => deep(skin.caution(), 0.07),
                    button_widget::Status::Pressed => deep(skin.caution(), 0.15),
                    button_widget::Status::Disabled => blend(skin.caution(), skin.card(), 0.5),
                },
                Color::WHITE,
            ),

            Kind::DangerSoft => match status {
                button_widget::Status::Hovered => (
                    blend(skin.caution(), skin.card(), 0.82),
                    deep(skin.caution(), 0.1),
                ),
                button_widget::Status::Pressed => (
                    blend(skin.caution(), skin.card(), 0.74),
                    deep(skin.caution(), 0.18),
                ),
                _ => (blend(skin.caution(), skin.card(), 0.88), skin.caution()),
            },
        };

        button_widget::Style {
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

/// A list row: a card with the one outlined border the design uses for entries
/// that are things rather than sections.
pub fn list_row(skin: Skin) -> impl Fn(&Theme, button_widget::Status) -> button_widget::Style {
    move |_theme, status| {
        let background = match status {
            button_widget::Status::Hovered => skin.card_hover(),
            button_widget::Status::Pressed => skin.card_active(),
            _ => skin.card(),
        };

        button_widget::Style {
            background: Some(Background::Color(background)),
            text_color: skin.text(),
            border: Border {
                color: skin.primary_alpha(0.15),
                width: 1.0,
                radius: skin.radius(16.0).into(),
            },
            shadow: Shadow::default(),
        }
    }
}

/// What a status chip is saying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    /// The accent wash: a fact, not a verdict — "已完成".
    Accent,
    /// The success wash: a check passed.
    Ready,
    /// The warning wash: something needs attention.
    Caution,
}

/// A status chip. The washes are the ones the design uses on list rows: 12% of
/// the tone over the page, with the tone itself for the text.
pub fn chip(tone: Chip, skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(match tone {
            Chip::Accent => skin.on_page(0.12),
            Chip::Ready => skin.success_tint(0.14),
            Chip::Caution => skin.caution_tint(0.12, skin.tokens().page_bg),
        })),
        border: border(skin.radius(8.0)),
        ..container::Style::default()
    }
}

/// The banner on the home page, and the "已完成" card: the accent washed over
/// the card colour rather than the page, so it stands out against both.
pub fn banner(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.on_card(0.08))),
        border: border(skin.radius(16.0)),
        ..container::Style::default()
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

/// A navigation row.
///
/// The chosen row keeps its wash at every status — a selection that dims when
/// the pointer leaves is the kind of detail that makes a rail feel unfinished.
pub fn nav(chosen: bool, skin: Skin) -> impl Fn(&Theme, button_widget::Status) -> button_widget::Style {
    move |_theme, status| {
        let background = if chosen {
            Some(Background::Color(skin.on_card(0.10)))
        } else {
            match status {
                button_widget::Status::Hovered => Some(Background::Color(skin.plain_hover())),
                button_widget::Status::Pressed => Some(Background::Color(skin.plain_active())),
                _ => None,
            }
        };

        button_widget::Style {
            background,
            text_color: if chosen { skin.primary() } else { skin.t75() },
            border: border(skin.radius(12.0)),
            shadow: Shadow::default(),
        }
    }
}

/// The accent rule under the selected settings tab.
///
/// The same fill as a section heading's bar, which is deliberate: both mean
/// "this is the one you are looking at".
pub fn underline(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.primary())),
        border: border(2.0),
        ..container::Style::default()
    }
}

/// A settings tab.
///
/// No background at any status — the design gives a tab nothing but its own
/// colour to react with — so the label's colour is set here rather than on the
/// text, which is what lets it respond to the pointer. (`Text` inherits the
/// `text_color` a button passes down, and only an explicit colour on the text
/// would override it.)
pub fn tab(chosen: bool, skin: Skin) -> impl Fn(&Theme, button_widget::Status) -> button_widget::Style {
    move |_theme, status| button_widget::Style {
        background: None,
        text_color: if chosen {
            skin.primary()
        } else {
            match status {
                button_widget::Status::Hovered | button_widget::Status::Pressed => skin.t75(),
                _ => skin.t50(),
            }
        },
        border: border(0.0),
        shadow: Shadow::default(),
    }
}

/// A hairline rule, one logical pixel tall.
pub fn line(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.divider())),
        ..container::Style::default()
    }
}

/// The dimmed backdrop behind a dialog, at `amount` of its own opacity.
///
/// The scrim fades *with* the panel rather than arriving ahead of it, and the
/// reason is in [`Skin::faded`]: at zero the panel is painted in the page's own
/// background colour, so it is only invisible while nothing has dimmed the page
/// behind it yet. Both ends of the entrance therefore have to move together.
pub fn scrim(skin: Skin, amount: f32) -> impl Fn(&Theme) -> container::Style {
    let alpha = if skin.is_dark() { 0.45 } else { 0.18 } * amount.clamp(0.0, 1.0);

    move |_theme| container::Style {
        background: Some(Background::Color(Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: alpha,
        })),
        ..container::Style::default()
    }
}

/// The dialog surface: a floating card, with a real shadow so it separates from
/// the page underneath.
pub fn dialog(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    dialog_arriving(skin, 1.0)
}

/// The same surface on its way in, with its shadow at `amount` of its opacity.
///
/// Only the shadow needs the amount. The card's own colours are read from the
/// skin, which the caller has already faded, but a shadow is not a colour the
/// skin owns — left alone it lands at full strength a fifth of a second before
/// the panel it belongs to, which reads as a smudge on the page rather than as
/// a card above it.
pub fn dialog_arriving(skin: Skin, amount: f32) -> impl Fn(&Theme) -> container::Style {
    let shadow = if skin.is_dark() { 0.5 } else { 0.16 } * amount.clamp(0.0, 1.0);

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
                a: shadow,
            },
            offset: iced::Vector::new(0.0, 8.0),
            blur_radius: 28.0,
        },
        ..container::Style::default()
    }
}

/// The 灵动通知's pill: a floating card, like a dialog, at a smaller radius.
///
/// The shadow takes the amount for the same reason [`dialog_arriving`] does — a
/// shadow is not a colour the skin owns, so nothing the caller fades reaches it
/// and it would otherwise land at full strength a fifth of a second before the
/// pill it belongs to. The pill is the only surface in the interface that moves
/// while it is on screen, so it is also the only one where a shadow left behind
/// is unmistakable.
pub fn island(skin: Skin, amount: f32) -> impl Fn(&Theme) -> container::Style {
    let shadow = if skin.is_dark() { 0.45 } else { 0.14 } * amount.clamp(0.0, 1.0);

    move |_theme| container::Style {
        background: Some(Background::Color(skin.card())),
        border: Border {
            color: skin.primary_alpha(0.12),
            width: 1.0,
            radius: skin.radius(14.0).into(),
        },
        shadow: Shadow {
            color: Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: shadow,
            },
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 22.0,
        },
        ..container::Style::default()
    }
}

/// The 灵动通知 once it has docked into the rail: the pill's card at a smaller
/// radius, with the shadow gone.
///
/// It is inset in the rail rather than floating over the workspace, and a shadow
/// against the rail's own edge reads as a seam. The wash is mixed over the
/// *card* rather than the page, because the rail is a card and that is what the
/// strip sits on — the same 12% the update tab uses for its accent face.
pub fn docked(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.on_card(0.12))),
        border: border(skin.radius(12.0)),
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

/// The tile behind the brand mark in the title bar.
///
/// It has to be the accent rather than a neutral, because the panda is drawn
/// two-tone: its face is cut *out* of the accent, so it only reads against the
/// accent itself.
pub fn brand_tile(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.primary())),
        border: border(skin.radius(8.0)),
        ..container::Style::default()
    }
}

/// The square a navigation glyph sits in.
///
/// A chosen row fills it with the accent; an unchosen one uses the neutral
/// `btn-regular` wash every secondary tile in the theme shares. The radius is
/// the design's 10px — the folded rail is wider but does not change the corner.
pub fn nav_tile(chosen: bool, skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(if chosen {
            skin.primary()
        } else {
            skin.regular()
        })),
        border: border(skin.radius(10.0)),
        ..container::Style::default()
    }
}

/// A window button in the title bar.
///
/// `close` is the only control in the whole interface whose hover turns red,
/// because it is the only one that ends the program.
///
/// The other one does *not* hover with `--btn-plain-bg-hover`, although that is
/// what `.win-btn:hover` asks for. That wash is `oklch(0.95 0.025 hue)`, which
/// against the title bar's white card is a delta of five parts in a hundred and
/// effectively invisible — reproduced on the machine, the minimise button read
/// as inert while the close button beside it turned red. It takes the regular
/// family one step up instead, which is the same light purple but at 0.90
/// lightness, and is what every other secondary control in the interface hovers
/// with.
pub fn chrome(close: bool, skin: Skin) -> impl Fn(&Theme, button_widget::Status) -> button_widget::Style {
    move |_theme, status| {
        let (background, text_color) = if close {
            match status {
                button_widget::Status::Hovered => (Color::from_rgb8(0xe5, 0x48, 0x4d), Color::WHITE),
                button_widget::Status::Pressed => (deep(Color::from_rgb8(0xe5, 0x48, 0x4d), 0.12), Color::WHITE),
                _ => (Color::TRANSPARENT, skin.t60()),
            }
        } else {
            match status {
                button_widget::Status::Hovered => (skin.regular_hover(), skin.primary()),
                button_widget::Status::Pressed => (skin.regular_active(), skin.primary()),
                _ => (Color::TRANSPARENT, skin.t60()),
            }
        };

        button_widget::Style {
            background: Some(Background::Color(background)),
            text_color,
            border: border(skin.radius(8.0)),
            shadow: Shadow::default(),
        }
    }
}

/// The action bar at the bottom of a page.
///
/// A card with a shadow that reaches *upward*, rather than the hairline rule
/// earlier revisions used, so it reads as floating above the content that
/// scrolls underneath it.
pub fn actbar(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.card())),
        border: border(skin.radius(16.0)),
        shadow: Shadow {
            color: Color {
                r: 20.0 / 255.0,
                g: 24.0 / 255.0,
                b: 35.0 / 255.0,
                a: 0.09,
            },
            offset: iced::Vector::new(0.0, -2.0),
            blur_radius: 18.0,
        },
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

pub fn segment(chosen: bool, skin: Skin) -> impl Fn(&Theme, button_widget::Status) -> button_widget::Style {
    move |_theme, status| {
        let background = if chosen {
            Some(Background::Color(skin.card()))
        } else {
            match status {
                button_widget::Status::Hovered => Some(Background::Color(skin.plain_hover())),
                button_widget::Status::Pressed => Some(Background::Color(skin.plain_active())),
                _ => None,
            }
        };

        button_widget::Style {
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

/// The accent wash of the update tab, 12% of the hue over a card. It deepens
/// under the pointer, which is the only affordance the tab has: it carries no
/// border and no icon of its own.
pub fn tinted(skin: Skin) -> impl Fn(&Theme, button_widget::Status) -> button_widget::Style {
    move |_theme, status| {
        let background = match status {
            button_widget::Status::Hovered => skin.on_card(0.18),
            button_widget::Status::Pressed => skin.on_card(0.24),
            _ => skin.on_card(0.12),
        };

        button_widget::Style {
            background: Some(Background::Color(background)),
            text_color: skin.primary(),
            border: border(skin.radius(12.0)),
            shadow: Shadow::default(),
        }
    }
}

// --- the result screens -----------------------------------------------------

/// The tinted "已完成" card on the home page.
///
/// The design mixes the accent 10% over `card-bg` rather than over the page,
/// which is what keeps the wash readable when the card sits on a darker page.
/// It is the same 10% the web theme uses for a filled accent surface.
pub fn accent_card(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.on_card(0.10))),
        border: border(skin.radius(16.0)),
        ..container::Style::default()
    }
}

/// The remaining-time box in the running header. The caller gives it a fixed
/// width so a shrinking estimate never nudges the progress bar.
pub fn stat(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.on_card(0.06))),
        border: border(skin.radius(12.0)),
        ..container::Style::default()
    }
}

/// A solid disc with the given radius: the green circle behind the tick.
pub fn ring(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(color)),
        border: border(radius),
        ..container::Style::default()
    }
}

/// The same shape at 16% opacity, for three different jobs: the outward halo of
/// the done circle, the whole surface of the failure ring, and the round tile
/// behind a dialog's icon. Only one wash strength is needed for all three, so
/// the radius is the only thing the caller varies.
pub fn halo(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(Color { a: 0.16, ..color })),
        border: border(radius),
        ..container::Style::default()
    }
}

// --- the accent picker ------------------------------------------------------

/// One colour chip in the accent picker: a plain filled square.
///
/// The colour is passed in rather than read off the skin, because the whole
/// point of the row is that the chips are *not* the current accent — each one
/// is what the accent would become.
pub fn swatch(color: Color, skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(color)),
        border: border(skin.radius(SWATCH_RADIUS)),
        ..container::Style::default()
    }
}

/// The inner ring of the selection mark.
///
/// The design draws it with a two-stop `box-shadow` —
/// `0 0 0 2px var(--card-bg), 0 0 0 4px var(--primary)` — which is a card-coloured
/// gap between the chip and the accent ring. iced has no shadows on quads, so
/// the spans are built as nested containers: chip 26, this ring 30, the button
/// around it 34. Kept as a ring rather than a border so the chip's own colour
/// reaches all four edges of its square.
pub fn swatch_ring(chosen: bool, skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(if chosen {
            skin.card()
        } else {
            Color::TRANSPARENT
        })),
        border: border(skin.radius(SWATCH_RADIUS_WIDE)),
        ..container::Style::default()
    }
}

/// The pressable halo around a chip.
///
/// Only the hover colour lives here: the chosen state is the ring above, which
/// this cannot paint because a button's background goes on before its content.
/// An unchosen chip therefore shows the accent *before* it is picked, which is
/// what the mock-up's `transform:scale(1.08)` hover is doing in spirit — the row
/// has no room to grow a chip by 8% without nudging its neighbours.
pub fn swatch_button(chosen: bool, skin: Skin) -> impl Fn(&Theme, button_widget::Status) -> button_widget::Style {
    move |_theme, status| button_widget::Style {
        background: Some(Background::Color(match status {
            button_widget::Status::Hovered if !chosen => skin.primary_alpha(0.22),
            _ if chosen => skin.primary(),
            _ => Color::TRANSPARENT,
        })),
        text_color: Color::TRANSPARENT,
        border: border(skin.radius(SWATCH_RADIUS_OUTER)),
        shadow: Shadow::default(),
    }
}

/// The chip's own radius, from `.swatch` in the mock-up.
const SWATCH_RADIUS: f32 = 8.0;
/// The radius of the card-coloured ring, one spread step out.
const SWATCH_RADIUS_WIDE: f32 = 10.0;
/// The radius of the accent ring, two spread steps out.
const SWATCH_RADIUS_OUTER: f32 = 12.0;

/// The tinted panel the log tab's export block sits in.
///
/// `.log-block` in the mock-up: `background: var(--btn-card-bg-hover)`, which is
/// the same wash a card row turns under the pointer. That is deliberately a
/// *neutral* — everything around it is a white card, so one tinted panel reads
/// as an aside without having to be outlined.
pub fn log_block(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.card_hover())),
        border: border(skin.radius(panda_core::tokens::RADIUS_LARGE)),
        ..container::Style::default()
    }
}

/// The panel that carries the error reasons and the suggested fixes. It is a
/// tinted neutral rather than an accent wash: a failure screen should not
/// borrow the colour that means "this is the thing to press".
pub fn detail(skin: Skin) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(skin.regular())),
        border: border(skin.radius(12.0)),
        ..container::Style::default()
    }
}

// --- text input -------------------------------------------------------------

pub fn input(skin: Skin) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| {
        // The design tints the resting field with the accent rather than
        // outlining it in the hairline grey the cards use:
        //
        //     border: 1.5px solid color-mix(in oklab, var(--primary) 18%, transparent)
        //     background: color-mix(in oklab, var(--primary) 4%, transparent)
        //
        // Read against the card that means a real, if faint, accent border and
        // a barely-there wash. A grey 1px outline on white reads as a gap in the
        // card instead of as something you can type into, which is what the
        // first pass looked like.
        let (background, border_color, width) = match status {
            text_input::Status::Focused => (skin.card(), skin.primary(), 1.5),
            text_input::Status::Hovered => (skin.on_card(0.04), skin.primary_alpha(0.35), 1.5),
            _ => (skin.on_card(0.04), skin.primary_alpha(0.18), 1.5),
        };

        text_input::Style {
            background: Background::Color(background),
            border: Border {
                color: border_color,
                width,
                radius: skin.radius(12.0).into(),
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
