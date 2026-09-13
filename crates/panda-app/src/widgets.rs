//! The shared vocabulary of the interface.
//!
//! Every page is assembled from these, so a change to the card padding or the
//! action-bar rhythm lands everywhere at once instead of being retyped per
//! screen.

use iced::widget::{button, container, mouse_area, row, text, Row, Space};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::icons::{self, Glyph};
use crate::style::{self, Kind};
use crate::theme::Skin;

/// The page background: one flat surface behind everything else.
pub fn page<'a, M: 'a>(content: Element<'a, M>, skin: Skin) -> Element<'a, M> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(style::page(skin))
        .into()
}

/// A card at the standard radius.
pub fn card<'a, M: 'a>(
    content: Element<'a, M>,
    skin: Skin,
    padding: f32,
) -> Element<'a, M> {
    container(content)
        .width(Length::Fill)
        .padding(padding)
        .style(style::card(skin))
        .into()
}

/// A card that pads unevenly, which the form rows need.
pub fn card_padded<'a, M: 'a>(
    content: Element<'a, M>,
    skin: Skin,
    padding: Padding,
) -> Element<'a, M> {
    container(content)
        .width(Length::Fill)
        .padding(padding)
        .style(style::card(skin))
        .into()
}

/// A section heading: a 4×16 accent bar and an 18px bold label.
pub fn section<'a, M: 'a>(label: &str, skin: Skin) -> Element<'a, M> {
    let bar = container(Space::new(Length::Fill, Length::Fill))
        .width(Length::Fixed(4.0))
        .height(Length::Fixed(16.0))
        .style(style::section_bar(skin));

    row![
        bar,
        text(label.to_owned())
            .size(18)
            .font(skin.ui_font())
            .color(skin.title())
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// A form row: a fixed-width label and the control beside it.
pub fn field<'a, M: 'a>(
    label: &str,
    control: Element<'a, M>,
    skin: Skin,
) -> Element<'a, M> {
    let label = container(
        text(label.to_owned())
            .size(14)
            .font(skin.ui_font())
            .color(skin.t90()),
    )
    .width(Length::Fixed(150.0));

    row![label, control]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// An explanatory line under a control.
pub fn hint<'a, M: 'a>(body: impl Into<String>, skin: Skin) -> Element<'a, M> {
    container(
        text(body.into())
            .size(12)
            .font(skin.ui_font())
            .color(skin.t50())
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// A hint that switches with the current choice, indented past the label column
/// so it lines up with the control it explains.
pub fn hint_indented<'a, M: 'a>(body: impl Into<String>, skin: Skin) -> Element<'a, M> {
    container(hint::<M>(body, skin))
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: 162.0,
        })
        .width(Length::Fill)
        .into()
}

/// The page header: the navigation icon enlarged, then the title.
pub fn page_header<'a, M: 'a>(
    glyph: Glyph,
    title: &str,
    subtitle: Option<&str>,
    skin: Skin,
) -> Element<'a, M> {
    let tile = container(icons::icon(glyph, 22.0, skin.primary()))
        .width(Length::Fixed(38.0))
        .height(Length::Fixed(38.0))
        .center_x(Length::Fixed(38.0))
        .center_y(Length::Fixed(38.0))
        .style(style::icon_tile(false, skin));

    let mut titles: Vec<Element<'a, M>> = vec![text(title.to_owned())
        .size(26)
        .font(skin.ui_font())
        .color(skin.title())
        .into()];

    if let Some(subtitle) = subtitle {
        titles.push(
            text(subtitle.to_owned())
                .size(13)
                .font(skin.ui_font())
                .color(skin.t60())
                .into(),
        );
    }

    row![tile, iced::widget::Column::with_children(titles).spacing(1.0)]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
}

/// The 46×26 switch from the design.
pub fn switch<'a, M: Clone + 'a>(on: bool, skin: Skin, message: M) -> Element<'a, M> {
    let knob = container(Space::new(Length::Fill, Length::Fill))
        .width(Length::Fixed(20.0))
        .height(Length::Fixed(20.0))
        .style(style::knob(skin));

    let track = container(knob)
        .width(Length::Fixed(46.0))
        .height(Length::Fixed(26.0))
        .padding(3)
        .align_x(if on {
            Alignment::End
        } else {
            Alignment::Start
        })
        .style(style::track(on, skin));

    mouse_area(track).on_press(message).into()
}

/// A segmented control. Options carry their own value, so the caller does not
/// have to map an index back to a variant.
pub fn segmented<'a, M, T>(
    options: &[(&'static str, T)],
    selected: T,
    skin: Skin,
    on_select: impl Fn(T) -> M + 'a,
) -> Element<'a, M>
where
    T: Copy + PartialEq,
    M: Clone + 'a,
{
    let mut items: Vec<Element<'a, M>> = Vec::new();

    for (label, value) in options {
        let chosen = *value == selected;

        items.push(
            button(
                text(label.to_owned())
                    .size(14)
                    .font(skin.ui_font())
                    .color(if chosen { skin.title() } else { skin.t60() }),
            )
            .padding(Padding::from([8.0, 18.0]))
            .style(style::segment(chosen, skin))
            .on_press(on_select(*value))
            .into(),
        );
    }

    container(Row::with_children(items).spacing(4.0))
        .padding(3)
        .style(style::segment_track(skin))
        .into()
}

/// The colour a button paints its label and icon in.
fn foreground(kind: Kind, skin: Skin) -> Color {
    match kind {
        Kind::Primary => skin.on_primary(),
        Kind::Danger => Color::WHITE,
        Kind::DangerSoft => skin.caution(),
        Kind::Regular | Kind::Plain => skin.content(),
    }
}

/// An action button.
///
/// `glyph` is `None` for primary actions on purpose: the accent colour already
/// marks them, and a leading icon on both the primary and the secondary buttons
/// makes the bar read as a row of equals.
pub fn action<'a, M: Clone + 'a>(
    label: &str,
    glyph: Option<Glyph>,
    kind: Kind,
    width: Length,
    skin: Skin,
    on_press: Option<M>,
) -> Element<'a, M> {
    let mut parts: Vec<Element<'a, M>> = Vec::new();

    if let Some(glyph) = glyph {
        parts.push(icons::icon(glyph, 15.0, foreground(kind, skin)));
    }

    parts.push(
        text(label.to_owned())
            .size(14)
            .font(skin.ui_font())
            .into(),
    );

    let inner = Row::with_children(parts).spacing(7.0).align_y(Alignment::Center);

    button(inner)
        .width(width)
        .height(Length::Fixed(40.0))
        .padding(Padding::from([0.0, 18.0]))
        .style(style::button(kind, skin.radius(10.0), skin))
        .on_press_maybe(on_press)
        .into()
}

/// A read-only chip: version numbers, checksums, the chosen label.
pub fn pill<'a, M: 'a>(label: impl Into<String>, accent: bool, skin: Skin) -> Element<'a, M> {
    container(
        text(label.into())
            .size(12)
            .font(skin.ui_font())
            .color(if accent { skin.primary() } else { skin.t75() }),
    )
    .padding(Padding::from([5.0, 12.0]))
    .style(style::pill(accent, skin))
    .into()
}

/// A monospaced chip, for error codes and checksums.
pub fn code_pill<'a, M: 'a>(
    label: impl Into<String>,
    caution: bool,
    skin: Skin,
) -> Element<'a, M> {
    container(
        text(label.into())
            .size(12)
            .font(skin.mono_font())
            .color(if caution {
                skin.caution()
            } else {
                skin.t75()
            }),
    )
    .padding(Padding::from([5.0, 12.0]))
    .style(style::pill(caution, skin))
    .into()
}

/// The warning strip. `.notice` in the design, with its 14px top gap.
pub fn notice<'a, M: 'a>(body: impl Into<String>, skin: Skin) -> Element<'a, M> {
    let strip = row![
        icons::icon(Glyph::Warn, 15.0, skin.caution()),
        text(body.into())
            .size(12)
            .font(skin.ui_font())
            .color(skin.caution())
            .width(Length::Fill)
    ]
    .spacing(8.0)
    .align_y(Alignment::Start);

    container(strip)
        .width(Length::Fill)
        .padding(Padding::from([10.0, 12.0]))
        .style(style::notice(skin))
        .into()
}

/// The sticky footer of a form page.
///
/// `fit` right-aligns the bar and lets it shrink to its content, which is what
/// the form pages want; the running and result screens pass `false` so the bar
/// spans the card.
pub fn action_bar<'a, M: 'a>(
    buttons: Vec<Element<'a, M>>,
    fit: bool,
    skin: Skin,
) -> Element<'a, M> {
    let mut row = Row::with_children(buttons).spacing(10.0);
    row = row.align_y(Alignment::Center);

    let inner: Element<'a, M> = if fit {
        row.into()
    } else {
        row.width(Length::Fill).into()
    };

    let line = container(Space::new(Length::Fill, Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(style::line(skin));

    iced::widget::Column::with_children(vec![line, inner])
        .spacing(14.0)
        .width(Length::Fill)
        .into()
}

/// A one-pixel divider.
pub fn divider<'a, M: 'a>(skin: Skin) -> Element<'a, M> {
    container(Space::new(Length::Fill, Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(style::line(skin))
        .into()
}

/// The metadata line: small grey text joined by `·`.
///
/// The separator is spelled `\u{a0}· ` — a non-breaking space glues the dot to
/// the item before it, so a wrap can never leave a dot stranded at the start of
/// a line. A full-width space was tried and rejected: it is a whole em wide on
/// each side, which makes the dot float in the middle of a gap.
pub fn meta_line<'a, M: 'a>(parts: &[String], skin: Skin) -> Element<'a, M> {
    let mut items: Vec<Element<'a, M>> = Vec::new();

    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            items.push(
                text("\u{a0}· ")
                    .size(12)
                    .font(skin.ui_font())
                    .color(skin.meta())
                    .into(),
            );
        }

        items.push(
            text(part.clone())
                .size(12)
                .font(skin.ui_font())
                .color(skin.t50())
                .into(),
        );
    }

    Row::with_children(items).align_y(Alignment::Center).into()
}

/// A horizontal progress track.
pub fn progress<'a, M: 'a>(percent: f32, skin: Skin) -> Element<'a, M> {
    let filled = container(Space::new(Length::Fill, Length::Fill))
        .width(Length::FillPortion(
            (percent.clamp(0.0, 1.0) * 1000.0).round().max(1.0) as u16,
        ))
        .height(Length::Fill)
        .style(style::progress_fill(skin));

    let rest = container(Space::new(Length::Fill, Length::Fill))
        .width(Length::FillPortion(
            ((1.0 - percent.clamp(0.0, 1.0)) * 1000.0).round().max(1.0) as u16,
        ))
        .height(Length::Fill);

    let track = container(
        row![filled, rest]
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(8.0))
    .style(style::progress_track(skin));

    track.into()
}

/// A vertical gap.
pub fn gap<'a, M: 'a>(height: f32) -> Element<'a, M> {
    Space::new(Length::Fill, Length::Fixed(height)).into()
}

/// A clickable card row, for list entries and the completed-PE card.
pub fn card_row<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    active: bool,
    padding: Padding,
    skin: Skin,
    on_press: Option<M>,
) -> Element<'a, M> {
    button(content)
        .width(Length::Fill)
        .padding(padding)
        .style(style::card_button(active, skin))
        .on_press_maybe(on_press)
        .into()
}
