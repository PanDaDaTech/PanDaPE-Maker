//! The shared vocabulary of the interface.
//!
//! Every page is assembled from these, so a change to the card padding or the
//! action-bar rhythm lands everywhere at once instead of being retyped per
//! screen.

use iced::widget::{
    button, container, mouse_area, row, text, text_input, tooltip, Column, Row, Space,
};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::icons::{self, Glyph};
use crate::style::{self, Kind};
use crate::theme::Skin;

/// The design's `.card-pad` — `padding:16px 20px`.
///
/// The two axes differ on purpose: the extra 4px sideways keep a label's first
/// character off the card's edge, which is the whole reason [`card`] takes a
/// `Padding` rather than a single number.
pub const CARD_PAD: [f32; 2] = [16.0, 20.0];

/// A card at the standard radius.
pub fn card<'a, M: 'a>(
    content: Element<'a, M>,
    skin: Skin,
    padding: impl Into<Padding>,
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
///
/// The vertical padding and the hairline that separates it from the row above
/// come from [`form_card`], which sees the whole stack.
///
/// ## Why the row centres rather than top-aligns
///
/// The mock-up asks for `align-items:flex-start`, and under it the label's
/// `padding-top:6px` puts its first line level with a 32px control. The app's
/// controls are taller than the mock-up's — a segment is 40 logical pixels
/// where the web one is 32, because it sits in a 3px track — and a fixed six
/// pixel nudge that fits a 32px control leaves a 40px one hanging five pixels
/// below the label and eleven below the label's own optical centre. On a page
/// of nothing but these rows (`U 盘制作`, `ISO 制作`, `本地模式`, the About
/// page's links) that reads as the label having slipped off its line.
///
/// Centring is what makes the relationship independent of the control's
/// height: label, control and tile all take the row's centre line, so a
/// segmented control, a 32px button, a 40px input and a 26px switch all line
/// up with the same label without any of them knowing the others' size.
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
    .width(Length::Fixed(110.0));

    row![label, control]
        .spacing(18)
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

/// A single-line text field, styled once for the whole application.
///
/// Every field in the design is 40px tall with 14px of side padding, so the
/// inner padding lives here rather than being retyped at each call site where
/// it had already drifted between 12 and 14.
pub fn input<'a, M: Clone + 'a>(
    placeholder: &str,
    value: &str,
    on_input: impl Fn(String) -> M + 'a,
    width: Length,
    skin: Skin,
) -> Element<'a, M> {
    text_input(placeholder, value)
        .on_input(on_input)
        .size(14)
        .font(skin.ui_font())
        .padding(Padding::from([10.0, 14.0]))
        .style(style::input(skin))
        .width(width)
        .into()
}

/// A control with its explanation beside it.
///
/// The design's `.field-body` is a wrapping flex row of `align-items:center`, so
/// a short `.hint` sits *centred on* the control's own line and only the
/// `.hint.block` variant drops to a line of its own. Reading the explanation
/// next to the control it describes is the whole point of the layout: a form
/// whose labels are two words and whose rules are two clauses needs somewhere to
/// put the clauses, and the settings page was the only page that had been given
/// them.
///
/// The parameter is called `body` rather than `hint` for a reason that cost a
/// CI round: naming it `hint` shadows the [`hint`] function inside this
/// scope, and `hint(hint, skin)` then reads as "call this `&str`" — `E0618:
/// expected function, found &str`.
pub fn with_hint<'a, M: 'a>(
    control: Element<'a, M>,
    body: &str,
    skin: Skin,
) -> Element<'a, M> {
    row![control, hint(body, skin)]
        .spacing(12.0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// The page header: an optional way back, the navigation icon enlarged, then
/// the title.
///
/// The tile keeps the *unselected* navigation treatment — `btn-regular-bg`
/// behind `btn-content` — rather than the accent. The page header is not a
/// control and must not compete with the one primary button on the screen.
///
/// `back` is `None` on the page the application opens on and on any page the
/// user has not arrived at from somewhere else; when it is `Some` the message
/// returns to the page they came from.
pub fn page_header<'a, M: Clone + 'a>(
    glyph: Glyph,
    title: &str,
    subtitle: Option<&str>,
    back: Option<M>,
    skin: Skin,
) -> Element<'a, M> {
    let tile = container(icons::icon(glyph, 20.0, skin.content()))
        .width(Length::Fixed(38.0))
        .height(Length::Fixed(38.0))
        .center_x(Length::Fixed(38.0))
        .center_y(Length::Fixed(38.0))
        .style(style::icon_tile(true, skin));

    let mut titles: Vec<Element<'a, M>> = vec![text(title.to_owned())
        .size(26)
        .font(skin.ui_font())
        .color(skin.t90())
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

    let mut items: Vec<Element<'a, M>> = Vec::new();

    if let Some(message) = back {
        items.push(back_button(message, skin));
    }

    items.push(tile.into());
    items.push(iced::widget::Column::with_children(titles).spacing(2.0).into());

    Row::with_children(items)
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
}

/// The way back to the page the user came from.
///
/// It is deliberately quieter than the header tile it sits beside — a plain
/// button at the neutral text colour — because stepping back is an offer, not
/// the point of the page.
fn back_button<'a, M: Clone + 'a>(message: M, skin: Skin) -> Element<'a, M> {
    const SIZE: f32 = 32.0;

    button(
        container(icons::icon(Glyph::Back, 16.0, skin.t60()))
            .width(Length::Fixed(SIZE))
            .height(Length::Fixed(SIZE))
            .center_x(Length::Fixed(SIZE))
            .center_y(Length::Fixed(SIZE)),
    )
    .width(Length::Fixed(SIZE))
    .height(Length::Fixed(SIZE))
    .padding(Padding::from([0.0, 0.0]))
    .style(style::button(Kind::Plain, skin.radius(9.0), skin))
    .on_press(message)
    .into()
}

/// The page header without the icon tile.
///
/// The progress screen is the one page that carries no tile: it is somewhere
/// the user is put rather than somewhere they navigated to, so the glyph that
/// means "this is a navigation target" would be misleading up here. The job's
/// own icon appears on the card below instead.
pub fn bare_header<'a, M: 'a>(title: &str, subtitle: &str, skin: Skin) -> Element<'a, M> {
    iced::widget::Column::with_children(vec![
        text(title.to_owned())
            .size(26)
            .font(skin.ui_font())
            .color(skin.t90())
            .into(),
        text(subtitle.to_owned())
            .size(13)
            .font(skin.ui_font())
            .color(skin.t60())
            .into(),
    ])
    .spacing(6.0)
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

/// A tab strip: text tabs with the accent rule under the selected one.
///
/// Used inside a page rather than for navigation between pages, which is why it
/// is not the segmented control: a segment is a value the user is picking, a tab
/// is a view they are opening. The two would otherwise read as the same control
/// in the same card.
pub fn tabs<'a, M, T>(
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

        // The rule is laid out whether or not the tab is selected — an
        // unfilled space of the same height when it is not — so the strip does
        // not jump by three pixels as the selection moves across it. The space
        // above it pushes both to the bottom of the tab, which is where the
        // strip's own hairline runs.
        let rule: Element<'a, M> = if chosen {
            container(Space::new(Length::Fill, Length::Fill))
                .width(Length::Fill)
                .height(Length::Fixed(TAB_RULE))
                .style(style::underline(skin))
                .into()
        } else {
            Space::new(Length::Fill, Length::Fixed(TAB_RULE)).into()
        };

        // The label is centred on the tab, not stacked above the rule.
        //
        // `Column` pins its children to the top and hands the slack to the one
        // `Fill` child, so `[label][Fill][rule]` puts the caption on the tab's
        // top edge with a wide band of nothing under it. A browser centres a
        // `<button>`'s caption for free, which is what `.set-tabs button` gets
        // in the mock-up, so the two disagreed by twelve logical pixels — the
        // caption read as if it had slipped out of its own tab.
        //
        // Two `Fill` spaces, one on each side of the label, split the slack
        // evenly (`flex::resolve` gives each fill `remaining / fill_sum`) and
        // therefore centre the label in what is left after the rule. What is
        // left is three pixels short of the full height, so a band the same
        // thickness as the rule goes on top: the label's centre then lands on
        // the tab's centre, which is where the mock-up's caption sits.
        // The mock-up's tab carries `padding:0 2px` and hangs its rule off
        // `left:0;right:0`, which resolves against the *padding* box: the rule is
        // four pixels wider than the word above it, 32 against a 28px label.
        // Padding the button instead puts those four pixels in the same place
        // for the pointer but leaves the rule the width of the word, which is
        // how it came out 28.6 against the mock-up's 32. The padding has to be
        // on the label for the rule, which is a `Fill` and so takes the column's
        // width, to inherit it — and the button itself is then explicitly
        // zero-padded rather than left alone, which is not the same thing.
        let caption = container(
            text(label.to_owned())
                .size(14)
                .font(skin.ui_font()),
        )
        .padding(Padding::from([0.0, TAB_PAD]));

        let mut parts: Vec<Element<'a, M>> = Vec::new();
        parts.push(Space::new(Length::Shrink, Length::Fixed(TAB_RULE)).into());
        parts.push(Space::new(Length::Fill, Length::Fill).into());
        parts.push(caption.into());
        parts.push(Space::new(Length::Fill, Length::Fill).into());
        parts.push(rule);

        // Both of these have to be pinned to `Shrink`, and for a reason that is
        // easy to miss: `Column::push` runs `width.enclose(child.width)`, and
        // `Length::enclose(Shrink, Fill)` is `Fill`. The rule pushed above is
        // `Fill` so that it can span whatever width it is handed, so it drags the
        // column — and then `Button::new`'s `size.width.fluid()` drags the button,
        // up to `Fill` as well. The row then splits its width equally between four
        // stretched tabs: each label sat at the left of a 202px column and the
        // accent rule ran three times wider than the word above it. The mock-up's
        // tabs are exactly as wide as their label — `padding:0 2px` and no
        // `flex-grow` — packed to the left with a 28px gap.
        let tab = Column::with_children(parts)
            .spacing(0.0)
            .width(Length::Shrink)
            .height(Length::Fixed(TAB_HEIGHT));

        items.push(
            button(tab)
                .width(Length::Shrink)
                .height(Length::Fixed(TAB_HEIGHT))
                // `Button::new` starts from `DEFAULT_PADDING`, which is ten
                // pixels on each side and five top and bottom — not zero.
                // Dropping this call does not mean "no padding", it means
                // "the default padding", and the tab grows twenty pixels
                // wider and rides ten pixels short: the label ends up 34
                // pixels off the bottom instead of 39, and four tabs spread
                // over 80 logical pixels of pitch instead of the mock-up's
                // 60. Every other button in this file passes a padding; this
                // one has to pass zero.
                .padding(Padding::ZERO)
                .style(style::tab(chosen, skin))
                .on_press(on_select(*value))
                .into(),
        );
    }

    // The hairline runs under the whole strip, tabs and empty space alike,
    // which is what makes the strip read as a shelf the tabs sit on — and the
    // selected tab's rule sits directly on top of it.
    let strip = Column::with_children(vec![
        Row::with_children(items)
            .spacing(TAB_GAP)
            .align_y(Alignment::End)
            .padding(Padding::from([0.0, TAB_INSET]))
            .into(),
        divider(skin),
    ])
    .width(Length::Fill);

    strip.into()
}

/// A tab's height, matching `.set-tabs button` in the mock-up.
const TAB_HEIGHT: f32 = 42.0;

/// The gap between two tabs.
const TAB_GAP: f32 = 28.0;

/// How thick the rule under the selected tab is.
const TAB_RULE: f32 = 3.0;

/// The strip's own left and right inset, matching `.set-tabs{padding:0 4px}`.
const TAB_INSET: f32 = 4.0;

/// A tab's own left and right inset, matching `.set-tabs button{padding:0 2px}`.
///
/// On the label rather than on the button, so that the accent rule — which the
/// mock-up stretches across the whole padding box — picks it up too.
const TAB_PAD: f32 = 2.0;

/// One settings row: a 30px icon tile, a fixed label column, then the control.
///
/// The tile is the same one the sidebar uses, so a settings row and a
/// navigation row read as the same family of control.
///
/// The row carries no vertical padding of its own: [`form_card`] gives every
/// row the design's 12px, which is what lets the last row be tightened without
/// the row knowing it is last.
pub fn setting<'a, M: 'a>(
    glyph: Glyph,
    label: &str,
    control: Element<'a, M>,
    skin: Skin,
) -> Element<'a, M> {
    let tile = container(icons::icon(glyph, 17.0, skin.content()))
        .width(Length::Fixed(30.0))
        .height(Length::Fixed(30.0))
        .center_x(Length::Fixed(30.0))
        .center_y(Length::Fixed(30.0))
        .style(style::icon_tile(true, skin));

    let label = container(
        text(label.to_owned())
            .size(14)
            .font(skin.ui_font())
            .color(skin.t90()),
    )
    .width(Length::Fixed(110.0));

    row![tile, label, control]
        .spacing(18.0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// The breathing room the design gives every form row: `.field{padding:12px 0}`.
const FIELD_ROW_PAD: f32 = 12.0;

/// What the last row gets instead: `.field:last-child{padding-bottom:2px}`.
///
/// The mock-up tightens the last row because the card's own padding already
/// holds the bottom edge away; without this the card grows 10px of dead space
/// under its last line on every page that stacks rows.
const FIELD_LAST_PAD: f32 = 2.0;

/// Stacks form rows into a card, with the design's hairline *between* them.
///
/// A row draws no rule of its own and carries no vertical padding — [`field`]
/// and [`setting`] build the line only. Both the padding and the rule live here
/// because the mock-up treats the whole stack as one element:
/// `.field{padding:12px 0;border-bottom:1px solid var(--line-divider)}` together
/// with `.field:last-child{border-bottom:0;padding-bottom:2px}`. Per-row padding
/// would have to be retyped at every call site, and the `:last-child` exception
/// could not be written at all: a row cannot know whether it is the last one.
///
/// The rule never follows the last row — a card whose final row is underlined
/// reads as if something had been cut off.
pub fn form_card<'a, M: 'a>(rows: Vec<Element<'a, M>>, skin: Skin) -> Element<'a, M> {
    let count = rows.len();
    let mut items: Vec<Element<'a, M>> = Vec::new();

    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            items.push(divider(skin));
        }

        let bottom = if index + 1 == count {
            FIELD_LAST_PAD
        } else {
            FIELD_ROW_PAD
        };

        items.push(
            container(row)
                .width(Length::Fill)
                .padding(Padding {
                    top: FIELD_ROW_PAD,
                    right: 0.0,
                    bottom,
                    left: 0.0,
                })
                .into(),
        );
    }

    card(Column::with_children(items).into(), skin, CARD_PAD)
}

/// One form row on its own, for a card that is not a plain stack of rows.
///
/// The log group is the only such card: its second half is a panel rather than
/// a field, so it cannot go through [`form_card`] and has to give its one row
/// the same padding by hand.
pub fn form_row<'a, M: 'a>(row: Element<'a, M>) -> Element<'a, M> {
    container(row)
        .width(Length::Fill)
        .padding(Padding {
            top: FIELD_ROW_PAD,
            right: 0.0,
            bottom: FIELD_ROW_PAD,
            left: 0.0,
        })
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

/// The two button heights the design defines.
///
/// `.btn` is the action bar's 40px button; `.btn-sm` is the 32px one that sits
/// inline beside a field, where a full-height button would stand taller than the
/// input it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    /// `.btn` — 40px, 12px radius, 20px side padding.
    Bar,
    /// `.btn-sm` — 32px, 8px radius, 14px side padding.
    Inline,
}

impl Weight {
    /// Height, side padding, font size, corner radius.
    fn metrics(self) -> (f32, f32, u16, f32) {
        match self {
            Weight::Bar => (40.0, 20.0, 14, 12.0),
            Weight::Inline => (32.0, 14.0, 13, 8.0),
        }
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
    action_weighted(label, glyph, kind, width, Weight::Bar, skin, on_press)
}

/// The same button one step down, for a control that sits beside a field
/// rather than in the action bar.
pub fn action_inline<'a, M: Clone + 'a>(
    label: &str,
    glyph: Option<Glyph>,
    kind: Kind,
    width: Length,
    skin: Skin,
    on_press: Option<M>,
) -> Element<'a, M> {
    action_weighted(label, glyph, kind, width, Weight::Inline, skin, on_press)
}

fn action_weighted<'a, M: Clone + 'a>(
    label: &str,
    glyph: Option<Glyph>,
    kind: Kind,
    width: Length,
    weight: Weight,
    skin: Skin,
    on_press: Option<M>,
) -> Element<'a, M> {
    let (height, padding, size, radius) = weight.metrics();
    let mut parts: Vec<Element<'a, M>> = Vec::new();

    if let Some(glyph) = glyph {
        parts.push(icons::icon(glyph, 15.0, foreground(kind, skin)));
    }

    parts.push(
        text(label.to_owned())
            .size(size)
            .font(skin.ui_font())
            .into(),
    );

    let inner = Row::with_children(parts)
        .spacing(6.0)
        .align_y(Alignment::Center);

    // A button wider than its label has to be filled and centred by the
    // content itself: `Button` performs no content alignment of its own — its
    // `layout` is `padded`, which drops the child at the padding origin — so a
    // shrinking row is pinned to the *left* of whatever width the button was
    // given, and the wider the button the further off-centre the label ends up.
    // On the ISO page the action bar hands each button 157px around a 78px
    // label, which put the glyph and text 21px left of centre.
    //
    // ★ …but the fill-based centring is only correct when the button can
    // actually be wider than its label. `padded` resolves a `Shrink` width to
    // the *content* size, and `Container::size()` is that container's own
    // `width` field — so a `Fill`/`Fill` wrapper turns a `Shrink` button into a
    // full-width one, because `Fill` inside the content resolves against the
    // parent's limit. That silently blew up the home banner: its two shrinking
    // buttons each ate the whole row, squeezed the `Fill` copy column to zero,
    // and the wrapped description pushed the card to ~586px tall, emptying the
    // page. `Fixed` widths are immune (`limits.width(Fixed)` pins min = max),
    // which is why only `Shrink` buttons regressed.
    //
    // A `Shrink` button also needs the height half of the same treatment: its
    // width already equals the label, but `padded` still drops the row at the
    // padding origin, so an 18px row in a 40px button sat ~10px above centre.
    // Pinning the wrapper's own width to `Shrink` keeps the label-sized button,
    // and the container then centres the row inside the fixed height for both.
    let wide = !matches!(width, Length::Shrink);

    let body: Element<'a, M> = container(inner)
        .width(if wide {
            Length::Fill
        } else {
            Length::Shrink
        })
        .height(Length::Fill)
        .align_x(if wide {
            Alignment::Center
        } else {
            Alignment::Start
        })
        .align_y(Alignment::Center)
        .into();

    button(body)
        .width(width)
        .height(Length::Fixed(height))
        .padding(Padding::from([0.0, padding]))
        .style(style::button(kind, skin.radius(radius), skin))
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
///
/// The face is chosen from the label rather than fixed: a code or a checksum is
/// ASCII and stays monospaced, while the same chip used as a path read-out
/// (`D:\输出\PanDaPE-ISO-20260919.iso`) has to fall back to the interface face,
/// because `Consolas` cannot draw a single one of those characters. See
/// [`Skin::mono_or_ui`].
pub fn code_pill<'a, M: 'a>(
    label: impl Into<String>,
    caution: bool,
    skin: Skin,
) -> Element<'a, M> {
    let label = label.into();
    let face = skin.mono_or_ui(&label);

    container(
        text(label)
            .size(12)
            .font(face)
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
    notice_with(body, Vec::new(), skin)
}

/// The same strip with controls on its right-hand end.
///
/// The design's `.notice` is a sentence and nothing else. The one place that is
/// not enough is a strip that reports something the user can fix on the spot —
/// "no removable device" and a `刷新` button — where a separate row carrying the
/// button would read as a second, unrelated thing.
pub fn notice_with<'a, M: 'a>(
    body: impl Into<String>,
    trailing: Vec<Element<'a, M>>,
    skin: Skin,
) -> Element<'a, M> {
    let mut parts: Vec<Element<'a, M>> = vec![
        icons::icon(Glyph::Warn, 15.0, skin.caution()).into(),
        text(body.into())
            .size(12)
            .font(skin.ui_font())
            .color(skin.caution())
            .width(Length::Fill)
            .into(),
    ];

    parts.extend(trailing);

    container(
        Row::with_children(parts)
            .spacing(10.0)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([10.0, 12.0]))
    .style(style::notice(skin))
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

/// The separator between two facts on one line: a non-breaking space, the
/// middle dot, then an ordinary space.
///
/// The NBSP glues the dot to the value in front of it, so a wrapped line can
/// never begin with a lonely `·`. A full-width space was tried and rejected: at
/// a whole em on each side the dot floats in the middle of a gap, which reads
/// as a break in the line rather than a separator.
pub const META_SEPARATOR: &str = "\u{a0}· ";

/// A run of small facts, separated by [`META_SEPARATOR`].
///
/// The separator is a widget rather than characters in a string so it can carry
/// its own, dimmer colour.
pub fn meta_line<'a, M: 'a>(parts: &[String], skin: Skin) -> Element<'a, M> {
    let mut items: Vec<Element<'a, M>> = Vec::new();

    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            items.push(
                text(META_SEPARATOR)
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
    .height(Length::Fixed(12.0))
    .style(style::progress_track(skin));

    track.into()
}

/// A row of accent chips, for picking the theme hue.
///
/// The design's `.sws` is an inline flex row of 26px squares with an 8px gap,
/// packed to the left; the row is as wide as the chips in it, so it takes
/// `Length::Shrink` and lets the caption beside it sit right after the last one.
///
/// Matching is done on the hue itself rather than on a "preset" identity: the
/// slider next to this row can land anywhere in 0–360, and once it has been
/// moved a preset is no longer what is selected — the value is. A half-degree
/// tolerance is there because the value arrives as a float from a slider.
pub fn swatches<'a, M: Clone + 'a>(
    hues: &[f32],
    selected: f32,
    skin: Skin,
    on_select: impl Fn(f32) -> M + 'a,
) -> Element<'a, M> {
    let mut items: Vec<Element<'a, M>> = Vec::new();

    for hue in hues {
        let chosen = (*hue - selected).abs() < 0.5;

        items.push(swatch(*hue, chosen, skin, on_select(*hue)));
    }

    Row::with_children(items)
        .spacing(SWATCH_GAP)
        .align_y(Alignment::Center)
        .width(Length::Shrink)
        .into()
}

/// One chip: the coloured square, the card-coloured ring the selection mark
/// sits in, and the accent ring outside that.
///
/// Every chip is the same size whether or not it is selected, which is why the
/// rings are laid out as nested padding rather than as a border that appears on
/// selection — a border would have widened the chosen chip by 8px and shifted
/// the four chips after it.
fn swatch<'a, M: Clone + 'a>(hue: f32, chosen: bool, skin: Skin, message: M) -> Element<'a, M> {
    let chip = container(Space::new(Length::Fill, Length::Fill))
        .width(Length::Fixed(SWATCH_SIZE))
        .height(Length::Fixed(SWATCH_SIZE))
        .style(style::swatch(skin.primary_at(hue), skin));

    let ring = container(chip)
        .width(Length::Fixed(SWATCH_SIZE + SWATCH_RING * 2.0))
        .height(Length::Fixed(SWATCH_SIZE + SWATCH_RING * 2.0))
        .padding(Padding::from([SWATCH_RING, SWATCH_RING]))
        .style(style::swatch_ring(chosen, skin));

    // `Button` adds no padding of its own here, and the content is a fixed
    // square rather than a row of text, so the usual "content sticks to the
    // padding origin" trap cannot bite: the numbers already add up to the
    // button's own width and height.
    button(ring)
        .width(Length::Fixed(SWATCH_SIZE + SWATCH_RING * 4.0))
        .height(Length::Fixed(SWATCH_SIZE + SWATCH_RING * 4.0))
        .padding(Padding::from([SWATCH_RING, SWATCH_RING]))
        .style(style::swatch_button(chosen, skin))
        .on_press(message)
        .into()
}

/// One chip, from `.swatch{width:26px;height:26px}`.
const SWATCH_SIZE: f32 = 26.0;

/// One spread step of the selection mark, from `box-shadow:0 0 0 2px …`.
const SWATCH_RING: f32 = 2.0;

/// The gap between two chips, from `.sws{gap:8px}`.
const SWATCH_GAP: f32 = 8.0;

/// A 40px tile, the size the design gives a list row's leading icon.
pub fn row_tile<'a, M: 'a>(glyph: Glyph, skin: Skin) -> Element<'a, M> {
    container(icons::icon(glyph, 20.0, skin.content()))
        .width(Length::Fixed(40.0))
        .height(Length::Fixed(40.0))
        .center_x(Length::Fixed(40.0))
        .center_y(Length::Fixed(40.0))
        .style(style::icon_tile(true, skin))
        .into()
}

/// A list row: a tile, a two-line body, then whatever the caller puts on the
/// right. Used by the device list, the quick-start cards and the history.
pub fn list_row<'a, M: Clone + 'a>(
    glyph: Glyph,
    title: impl Into<String>,
    detail: impl Into<String>,
    trailing: Vec<Element<'a, M>>,
    skin: Skin,
    on_press: Option<M>,
) -> Element<'a, M> {
    let body = iced::widget::Column::with_children(vec![
        text(title.into())
            .size(14)
            .font(skin.ui_font())
            .color(skin.t90())
            .into(),
        text(detail.into())
            .size(12)
            .font(skin.ui_font())
            .color(skin.t50())
            .into(),
    ])
    .spacing(2.0)
    .width(Length::Fill);

    let mut parts: Vec<Element<'a, M>> = vec![row_tile(glyph, skin), body.into()];
    parts.extend(trailing);

    button(Row::with_children(parts).spacing(14.0).align_y(Alignment::Center))
        .width(Length::Fill)
        .padding(Padding::from([14.0, 16.0]))
        .style(style::list_row(skin))
        .on_press_maybe(on_press)
        .into()
}

/// The "快捷开始" card: the tile on top of the label rather than beside it, so
/// three of them read as a row of destinations instead of a list of rows.
pub fn quick_card<'a, M: Clone + 'a>(
    glyph: Glyph,
    title: impl Into<String>,
    detail: impl Into<String>,
    skin: Skin,
    on_press: Option<M>,
) -> Element<'a, M> {
    let title = title.into();
    let detail = detail.into();
    let body = iced::widget::Column::with_children(vec![
        row_tile(glyph, skin),
        text(title)
            .size(15)
            .font(skin.ui_font())
            .color(skin.t90())
            .into(),
        text(detail)
            .size(12)
            .font(skin.ui_font())
            .color(skin.t50())
            .width(Length::Fill)
            .into(),
    ])
    .spacing(8.0)
    .width(Length::Fill);

    button(body)
        .width(Length::Fill)
        .padding(Padding::from([18.0, 18.0]))
        .style(style::list_row(skin))
        .on_press_maybe(on_press)
        .into()
}

/// A status chip: "已就绪", "校验通过", "已完成".
pub fn chip<'a, M: 'a>(label: impl Into<String>, tone: style::Chip, skin: Skin) -> Element<'a, M> {
    container(
        text(label.into())
            .size(12)
            .font(skin.ui_font())
            .color(match tone {
                style::Chip::Accent => skin.primary(),
                style::Chip::Ready => skin.success(),
                style::Chip::Caution => skin.caution(),
            }),
    )
    .padding(Padding::from([4.0, 10.0]))
    .style(style::chip(tone, skin))
    .into()
}

/// The same, but a control: hovering it says what it does.
///
/// `FollowCursor` rather than a side of the widget, and the difference is not
/// cosmetic. Each of these is the last thing in a row that already runs the
/// width of a card, so a tooltip anchored above or below one would cover the
/// description it belongs to, and one anchored to the right would hang off the
/// card's edge with nothing between it and the window frame. Following the
/// pointer puts it wherever there is room.
///
/// The surface is the one every other floating thing in the interface wears —
/// see [`style::island`] — so a hover reads as part of the same product as the
/// 灵动通知 rather than as a browser-style yellow box.
pub fn tip<'a, M: 'a>(
    content: Element<'a, M>,
    label: impl Into<String>,
    skin: Skin,
) -> Element<'a, M> {
    let body = container(
        text(label.into())
            .size(12)
            .font(skin.ui_font())
            .color(skin.t90()),
    )
    .padding(Padding::from([5.0, 10.0]))
    .style(style::island(skin, 1.0));

    tooltip(content, body, tooltip::Position::FollowCursor)
        .gap(6.0)
        // The widget's own 5px of padding would sit outside the container's,
        // which is where the capsule's border is — so it is turned off and the
        // container's own padding is the whole of the inset.
        .padding(0.0)
        .into()
}

/// A round button carrying nothing but a glyph: one way into one place.
///
/// The size is the tile every other icon in the interface is drawn on, and the
/// radius is half of it, which makes it a circle rather than a rounded square —
/// the shape the design gives the row of marks under a community heading. The
/// glyph is centred by hand for the reason [`action_weighted`] gives: a `Button`
/// lays its content out at the padding origin and has no alignment of its own.
pub fn icon_button<'a, M: Clone + 'a>(
    glyph: Glyph,
    skin: Skin,
    on_press: Option<M>,
) -> Element<'a, M> {
    /// 34px across, 17px of glyph: the size of the smallest tile in the
    /// interface, and a glyph at half of it.
    const SIZE: f32 = 34.0;
    const GLYPH: f32 = 17.0;

    button(
        container(icons::icon(glyph, GLYPH, skin.content()))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(SIZE))
    .height(Length::Fixed(SIZE))
    .padding(Padding::from([0.0, 0.0]))
    .style(style::button(Kind::Regular, SIZE / 2.0, skin))
    .on_press_maybe(on_press)
    .into()
}
