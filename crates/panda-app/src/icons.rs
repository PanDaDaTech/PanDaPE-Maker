//! Every icon in the interface, as an inline vector SVG.
//!
//! These are not hand-drawn for the app: the geometry is copied verbatim out of
//! the layout mockup in `outputs/主界面效果图-Ethereal风格.html`, which is the
//! design source of truth. Keeping the two in step is what stops the built
//! program from drifting away from the pictures the design was reviewed as.
//!
//! The markup is built as a string at paint time and handed to iced as an
//! in-memory SVG. Two consequences are worth naming:
//!
//! * **Colour.** The accent hue is a user setting, so an icon has to follow it.
//!   The placeholder `{FG}` in a body is replaced with the ink colour and
//!   `{HOLE}` with the second colour — which is how the brand mark gets its
//!   cut-out eyes and nose without `fill-rule="evenodd"`. Note that resvg has no
//!   CSS cascade: `currentColor` and `var(--token)` mean nothing to it, which is
//!   why every colour is baked in as a literal here.
//!
//!   `svg::Handle` values are also cached per `(glyph, size, ink, hole)` in a
//!   thread-local map, so steady frames reuse the handle without rebuilding or
//!   re-hashing the SVG markup, and the rasteriser's content-hash cache hits.
//!
//! * **Alignment.** All glyphs share one 24-unit grid, so a 15px icon next to a
//!   15px icon always has the same optical weight and the same stroke width —
//!   which is what keeps an action bar from looking ragged. The two window
//!   buttons are the exception, drawn on the mockup's 12-unit grid.
//!
//! Glyphs are addressed by what they mean, not by what they look like.

use iced::widget::{container, svg};
use iced::{Color, Element, Length};
use std::cell::RefCell;
use std::collections::HashMap;

type HandleKey = (Glyph, u32, [u32; 4], [u32; 4]);

thread_local! {
    static HANDLES: RefCell<HashMap<HandleKey, svg::Handle>> =
        RefCell::new(HashMap::new());
}

fn rgba_bits(color: Color) -> [u32; 4] {
    [color.r.to_bits(), color.g.to_bits(), color.b.to_bits(), color.a.to_bits()]
}

fn handle_for(glyph: Glyph, size: f32, ink: Color, hole: Color) -> svg::Handle {
    let key = (glyph, size.to_bits(), rgba_bits(ink), rgba_bits(hole));
    HANDLES.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(handle) = map.get(&key) {
            return handle.clone();
        }
        let document = render(glyph.art(), size, ink, hole);
        if map.len() >= 1024 {
            map.clear();
        }
        let handle = svg::Handle::from_memory(document.into_bytes());
        map.insert(key, handle.clone());
        handle
    })
}

/// What an icon stands for.
///
/// The set is drawn as a vocabulary, so a few entries — `Search`, `Clock`,
/// `ChevronDown` and `Doc` — are ready before the screens that will use them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub enum Glyph {
    /// The brand mark. Two-tone: this is the only glyph that uses `{HOLE}`.
    Panda,

    // navigation
    Home,
    Usb,
    Disc,
    Drive,
    Gear,
    Info,

    // window chrome
    Minimize,
    Close,
    FoldBack,
    FoldForward,
    ChevronDown,

    // the home page header, which changes with the time of day
    Sunrise,
    Sun,
    Sunset,
    Moon,

    // actions
    ArrowUp,
    Update,
    Play,
    Rewind,
    /// A folder with an arrow rising out of it: "the external configuration
    /// that gets written alongside PE". It was called `Swap` once, which is
    /// what it is emphatically not.
    FolderUp,
    Folder,
    FolderOpen,
    Power,
    Trash,
    Install,
    Export,
    Copy,
    Back,
    Forward,
    Shield,
    Search,
    Retry,

    // settings rows
    Contrast,
    Palette,
    Radius,
    Panel,
    Bolt,
    Doc,

    // outcomes
    Check,
    SmallCheck,
    Warn,
    WarnRing,
    Clock,
    External,

    // the floating notice, which is the one kind that is not about any part of
    // the product: a plain bell, not a picture of a device or a component.
    Bell,

    // the round icon at the head of a confirmation
    DialogUp,
    DialogPlay,
    DialogInfo,

    /// The busy state: a device with an arrow going into it.
    UsbDown,
    /// The watermark bleeding off the corner of the "已完成" card.
    MadeMark,

    // outbound links, drawn as the marks people already know rather than as a
    // generic "goes somewhere" arrow: the row is a row of logos, and a row of
    // four identical arrows would tell nobody which one is the video channel.
    Globe,
    Github,
    Bilibili,
    /// The sponsor offer. The heart is the *ask*, not the act — nothing in this
    /// program gives anything away, so a gift glyph would be a lie.
    Heart,
}

/// One glyph's geometry.
struct Art {
    /// The size of the grid the body is plotted on. 24 everywhere except the
    /// two window buttons, which the mockup draws on a 12-unit grid.
    grid: f32,
    /// The markup inside the `<svg>` element. `{FG}` and `{HOLE}` are colour
    /// slots filled in by [`render`].
    body: &'static str,
}

/// An icon in a single colour.
pub fn icon<'a, Message: 'a>(
    glyph: Glyph,
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    build(glyph, size, color, color)
}

/// An icon whose detail is painted in a second colour — the brand mark, and the
/// two-tone glyphs in the completion and failure panels.
pub fn icon_two_tone<'a, Message: 'a>(
    glyph: Glyph,
    size: f32,
    color: Color,
    accent: Color,
) -> Element<'a, Message> {
    build(glyph, size, color, accent)
}

/// The brand mark in its two colours: `ink` for the panda, `tile` for the
/// cut-outs. The mark only reads correctly on a tile of `tile`'s colour, which
/// is why the caller passes the surface it is about to be placed on.
pub fn brand<'a, Message: 'a>(
    size: f32,
    ink: Color,
    tile: Color,
) -> Element<'a, Message> {
    icon_two_tone(Glyph::Panda, size, ink, tile)
}

fn build<'a, Message: 'a>(
    glyph: Glyph,
    size: f32,
    ink: Color,
    hole: Color,
) -> Element<'a, Message> {
    let mark: Element<'a, Message> =
        svg::Svg::new(handle_for(glyph, size, ink, hole))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .into();

    // The glyph is given a box of its own before it meets the outside world.
    //
    // A bare `Svg` inherits whatever limits its parent hands down, and a
    // `Button` pins `min` to its own frame: `button::layout` goes through
    // `layout::padded`, which — unlike `container::layout` — never calls
    // `loose()`. So a 14px fold chevron inside a 24px button resolved to 24px,
    // and the 12px window glyphs inside 40×34 buttons resolved to 40×34. A fixed
    // container re-states the intended box and *does* loosen the limits it passes
    // on, so the rasteriser is told the size the caller actually asked for.
    container(mark)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .into()
}

/// Fills the colour slots and wraps the body in an `<svg>` element.
///
/// The explicit `width`/`height` are what let the rasteriser know the size to
/// draw at, and `xmlns` is what lets it accept the document as SVG 1.1.
fn render(art: Art, size: f32, ink: Color, hole: Color) -> String {
    let body = art
        .body
        .replace("{FG}", &hex(ink))
        .replace("{HOLE}", &hex(hole));

    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{size}\" height=\"{size}\" \
         viewBox=\"0 0 {grid} {grid}\" fill=\"none\">{body}</svg>",
        size = size,
        grid = art.grid,
        body = body,
    )
}

/// The colour as a token for one of the art strings' `{FG}`/`{HOLE}` slots.
///
/// The alpha has to travel with it. Every tone in the palette — `t90` down to
/// `t40` — *is* black with an alpha, which is what lets one colour cover the
/// whole text hierarchy; dropping it here made every glyph drawn in a tone
/// opaque black instead of a soft grey. That is not a subtle difference: it is
/// why the floating notice's close glyph stayed hard black while the notice
/// itself was faded to nothing, and why the title bar's buttons, the page back
/// arrow and the rail's fold chevron all read darker than the labels beside
/// them.
///
/// Eight hex digits rather than `rgba(...)`: a slot sits inside a `stroke` *or*
/// a `fill` attribute, and one bare token keeps every art string unchanged.
/// `svgtypes` 0.15 parses `#rrggbbaa` (CSS Color 4 hex notation), which is what
/// `usvg` reads these documents with. Six digits when the colour is opaque, so
/// the overwhelmingly common case keeps the document it has always had.
fn hex(color: Color) -> String {
    let [red, green, blue, alpha] = color.into_rgba8();
    if alpha == 0xff {
        format!("#{red:02x}{green:02x}{blue:02x}")
    } else {
        format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}")
    }
}

impl Glyph {
    /// The geometry of this glyph, on its own grid.
    fn art(self) -> Art {
        let body = match self {
            Glyph::Panda => "<g transform=\"translate(.8 1.2)\"><circle cx=\"5.88\" cy=\"6.48\" r=\"2.7\" fill=\"{FG}\" stroke=\"none\"/><circle cx=\"18.12\" cy=\"6.48\" r=\"2.7\" fill=\"{FG}\" stroke=\"none\"/><path fill=\"{FG}\" stroke=\"none\" d=\"M10.55 5.25h2.8a7.2 7.2 0 0 1 0 14.4h-2.8a7.2 7.2 0 0 1 0-14.4Z\"/><ellipse cx=\"8.46\" cy=\"11.47\" rx=\"2.05\" ry=\"2.25\" transform=\"rotate(16 8.46 11.47)\" fill=\"{HOLE}\" stroke=\"none\"/><ellipse cx=\"15.54\" cy=\"11.47\" rx=\"2.05\" ry=\"2.25\" transform=\"rotate(-16 15.54 11.47)\" fill=\"{HOLE}\" stroke=\"none\"/><ellipse cx=\"9.37\" cy=\"11.45\" rx=\".66\" ry=\".92\" transform=\"rotate(16 9.37 11.45)\" fill=\"{FG}\" stroke=\"none\"/><ellipse cx=\"14.63\" cy=\"11.45\" rx=\".66\" ry=\".92\" transform=\"rotate(-16 14.63 11.45)\" fill=\"{FG}\" stroke=\"none\"/><path fill=\"{HOLE}\" stroke=\"none\" d=\"M11.32 13.02H12.68a.3 .3 0 0 1 .104 .228l-.588 .684a.3 .3 0 0 1-.392 0l-.588-.684a.3 .3 0 0 1 .104-.228Z\"/><path d=\"M9.75 15.65 10.7 16.5 12 15.4 13.3 16.5 14.25 15.65\" fill=\"none\" stroke=\"{HOLE}\" stroke-width=\".6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></g>",

            Glyph::Home => "<path d=\"M4 10.5L12 4l8 6.5V20H4z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9.5 20v-5h5v5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Usb => "<rect x=\"7.5\" y=\"8\" width=\"9\" height=\"12\" rx=\"2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M10 8V4.5h4V8\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M11 14h2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Disc => "<circle cx=\"12\" cy=\"12\" r=\"7.5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><circle cx=\"12\" cy=\"12\" r=\"2.4\" fill=\"{FG}\" stroke=\"none\"/>",
            Glyph::Drive => "<rect x=\"3.5\" y=\"5\" width=\"17\" height=\"11\" rx=\"1.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9 19.5h6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 16v3.5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Gear => "<circle cx=\"12\" cy=\"12\" r=\"3.1\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.85\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M19.1 14.9a1.7 1.7 0 0 0 .34 1.87l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.7 1.7 0 0 0-1.87-.34 1.7 1.7 0 0 0-1.03 1.56V21a2 2 0 1 1-4 0v-.09A1.7 1.7 0 0 0 8.7 19.4a1.7 1.7 0 0 0-1.87.34l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.7 1.7 0 0 0 .34-1.87 1.7 1.7 0 0 0-1.56-1.03H2.6a2 2 0 1 1 0-4h.09A1.7 1.7 0 0 0 4.25 8.7a1.7 1.7 0 0 0-.34-1.87l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.7 1.7 0 0 0 1.87.34h.04A1.7 1.7 0 0 0 9.68 2.78V2.6a2 2 0 1 1 4 0v.09a1.7 1.7 0 0 0 1.03 1.56 1.7 1.7 0 0 0 1.87-.34l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.7 1.7 0 0 0-.34 1.87v.04a1.7 1.7 0 0 0 1.56 1.03h.09a2 2 0 1 1 0 4h-.09a1.7 1.7 0 0 0-1.56 1.03z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.85\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Info => "<circle cx=\"12\" cy=\"12\" r=\"8.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 11v5.5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><circle cx=\"12\" cy=\"7.8\" r=\"1\" fill=\"{FG}\" stroke=\"none\"/>",

            Glyph::Minimize => "<path d=\"M2 8h8\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.3\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Close => "<path d=\"M3 3l6 6M9 3l-6 6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.3\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::FoldBack => "<path d=\"M14.5 6.5L9 12l5.5 5.5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"2.1\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::FoldForward => "<path d=\"M9.5 6.5L15 12l-5.5 5.5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"2.1\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::ChevronDown => "<path d=\"M6 9l6 6 6-6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",

            Glyph::Sunrise => "<path d=\"M12 8.5V3.5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9.8 5.7L12 3.5l2.2 2.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M2.5 19h19\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8 19a4 4 0 0 1 8 0\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Sun => "<circle cx=\"12\" cy=\"12\" r=\"4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6L7 7M17 17l1.4 1.4M18.4 5.6L17 7M7 17l-1.4 1.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Sunset => "<path d=\"M12 3.5v5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9.8 6.3L12 8.5l2.2-2.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M2.5 19h19\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8 19a4 4 0 0 1 8 0\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Moon => "<path d=\"M20.2 14.6A8.6 8.6 0 0 1 9.4 3.8a8.6 8.6 0 1 0 10.8 10.8z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",

            Glyph::ArrowUp => "<path d=\"M12 19.4V4.9\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M6.6 10.3 12 4.9l5.4 5.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Update => "<circle cx=\"12\" cy=\"12\" r=\"8.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 16.3V8.3\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8.6 11.7L12 8.3l3.4 3.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Play => "<path d=\"M8.8 5.6 19.2 12l-10.4 6.4z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Rewind => "<path d=\"M4.6 10.1h10.3a4.4 4.4 0 0 1 0 8.8H8.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8.4 6.3 4.4 10.1l4 3.8\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::FolderUp => "<path d=\"M3.5 7.5h4.6l1.5 2h10.9v9.5h-17z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 12.4v4.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M10.1 14.3L12 12.4l1.9 1.9\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Folder => "<path d=\"M4.5 7.4a2 2 0 0 1 2-2h3.1l1.8 2.2h6.1a2 2 0 0 1 2 2v6.9a2 2 0 0 1-2 2H6.5a2 2 0 0 1-2-2z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::FolderOpen => "<path d=\"M3.5 7.5h5l1.6 2H20.5v9.5h-17z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Power => "<path d=\"M12 3.8v7.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M18.3 6.5a8.2 8.2 0 1 1-12.6 0\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Trash => "<path d=\"M5.5 7.6h13\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9.6 7.6V5.7a1.1 1.1 0 0 1 1.1-1.1h2.6a1.1 1.1 0 0 1 1.1 1.1v1.9\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M7.5 7.6l.8 10.5a2 2 0 0 0 2 1.9h3.4a2 2 0 0 0 2-1.9l.8-10.5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Install => "<path d=\"M12 4v10\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8 10.5l4 4 4-4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M5 19.5h14\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Export => "<path d=\"M12 3.8v10.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8.3 10.4 12 14.1l3.7-3.7\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M4.6 16.2v1.8a2.5 2.5 0 0 0 2.5 2.5h9.8a2.5 2.5 0 0 0 2.5-2.5v-1.8\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Copy => "<rect x=\"8.6\" y=\"8.6\" width=\"11.4\" height=\"11.4\" rx=\"2.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M15.4 5.6A2.1 2.1 0 0 0 13.4 4H6.5A2.5 2.5 0 0 0 4 6.5v6.9a2.1 2.1 0 0 0 1.6 2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Back => "<path d=\"M19 12H5.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M10.4 6.4 5 12l5.4 5.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Forward => "<path d=\"M5 12h13.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M13.6 6.4 19 12l-5.4 5.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Shield => "<path d=\"M12 4.2L19.2 7.2v5.2c0 4.2-3.4 6.6-7.2 7.8-3.8-1.2-7.2-3.6-7.2-7.8V7.2z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8.9 12.1l2.3 2.3 4.2-4.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Search => "<circle cx=\"10.8\" cy=\"10.8\" r=\"6.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M15.6 15.6 20 20\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Retry => "<path d=\"M19.6 12a7.6 7.6 0 1 1-2.3-5.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M19.6 4.6V9h-4.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",

            Glyph::Contrast => "<circle cx=\"12\" cy=\"12\" r=\"8.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 3.8v16.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 6.4a5.6 5.6 0 0 1 0 11.2z\" fill=\"{FG}\" stroke=\"none\"/>",
            // A painter's palette, and the shape carries the meaning rather
            // than the dabs do: a disc with paint on it is a *face* — which is
            // what the mockup's version, a circle with three dots in a triangle,
            // actually read as, and what got reported. The thumb hole is what
            // makes it a palette, and it is drawn the way the conventional
            // palette icons draw it — as a concave bite out of the outline
            // rather than as a circle inside, which at 17px reads as a washer.
            //
            // The bite is the one glyph here that borrows its outline from
            // another icon set, so it is scaled rather than redrawn: the source
            // artwork fills the whole 24px grid, and the group brings it in to
            // the 3.7–20.3 box every neighbour occupies. `stroke-width` is
            // divided by the same 0.84, which is what leaves the line 2.0px wide
            // — the weight `Bolt` beside it is drawn at, chosen by eye against
            // it at the 17px the tile actually paints.
            Glyph::Palette => "<g transform=\"translate(12 12) scale(.84) translate(-12 -12)\"><path d=\"M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"2.38\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></g><circle cx=\"8.3\" cy=\"9\" r=\"1.35\" fill=\"{FG}\" stroke=\"none\"/><circle cx=\"12.4\" cy=\"7.5\" r=\"1.35\" fill=\"{FG}\" stroke=\"none\"/><circle cx=\"15.9\" cy=\"10.2\" r=\"1.35\" fill=\"{FG}\" stroke=\"none\"/>",
            Glyph::Radius => "<path d=\"M4 9.2A5.2 5.2 0 0 1 9.2 4h5.6A5.2 5.2 0 0 1 20 9.2v5.6A5.2 5.2 0 0 1 14.8 20H9.2A5.2 5.2 0 0 1 4 14.8z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Panel => "<rect x=\"3.5\" y=\"4.5\" width=\"17\" height=\"15\" rx=\"2.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9.6 4.5v15\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12.8 9.4h4.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12.8 12.8h3\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Bolt => "<path d=\"M13.2 3.4L5.6 13.2H11l-.9 7.4 8.3-10.2H13z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Doc => "<path d=\"M6 3.5h12v17H6z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9 8h6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9 11.6h6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M9 15.2h3.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",

            Glyph::Check => "<path d=\"M5.6 12.6l4.3 4.3 8.5-10.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"2.6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::SmallCheck => "<path d=\"M4.5 12.5l5 5 10-11\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"3.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Warn => "<path d=\"M12 8.4v5.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><circle cx=\"12\" cy=\"17\" r=\"1\" fill=\"{FG}\" stroke=\"none\"/><path d=\"M12 3.6L21.4 20H2.6z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::WarnRing => "<circle cx=\"12\" cy=\"12\" r=\"9\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"2.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 7.5v6.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"2.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><circle cx=\"12\" cy=\"17.3\" r=\"1.3\" fill=\"{FG}\" stroke=\"none\"/>",
            Glyph::Clock => "<circle cx=\"12\" cy=\"12\" r=\"8.3\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 7.2v5.2l4 2.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::External => "<path d=\"M13.4 5.2h5.4v5.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M18.8 5.2l-7.2 7.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M16 13.8v5H5.2V8h5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Bell => "<path d=\"M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M10.3 21a1.94 1.94 0 0 0 3.4 0\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",

            Glyph::DialogUp => "<circle cx=\"12\" cy=\"12\" r=\"8.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 16.4V8\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M8.5 11.5L12 8l3.5 3.5\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::DialogPlay => "<circle cx=\"12\" cy=\"12\" r=\"8.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M10.4 8.6l5 3.4-5 3.4z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::DialogInfo => "<circle cx=\"12\" cy=\"12\" r=\"8.6\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 11.2v5.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><circle cx=\"12\" cy=\"7.9\" r=\"1.05\" fill=\"{FG}\" stroke=\"none\"/>",

            Glyph::UsbDown => "<rect x=\"7.5\" y=\"8\" width=\"9\" height=\"12\" rx=\"2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M10 8V4.5h4V8\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M12 11.5v4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M10 13.5l2 2 2-2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::MadeMark => "<circle cx=\"12\" cy=\"12\" r=\"9.3\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M7.4 12.4l3.2 3.2 6.1-7.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",

            // Three marks that are not this interface's own vocabulary: the
            // shape is the logo, and none of them is redrawn into a house
            // style — a globe that is not the globe is a worse signpost than
            // the word it replaced.
            Glyph::Globe => "<circle cx=\"12\" cy=\"12\" r=\"8.4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M3.6 12h16.8\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\"/><path d=\"M12 3.6c2.2 2.3 3.4 5.2 3.4 8.4S14.2 18.1 12 20.4c-2.2-2.3-3.4-5.2-3.4-8.4S9.8 5.9 12 3.6z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Glyph::Github => "<path d=\"M12 2.6a9.4 9.4 0 0 0-2.97 18.32c.47.09.64-.2.64-.45v-1.57c-2.6.56-3.15-1.25-3.15-1.25-.43-1.08-1.04-1.37-1.04-1.37-.85-.58.07-.57.07-.57.94.07 1.44.97 1.44.97.84 1.44 2.2 1.02 2.73.78.08-.61.33-1.02.6-1.26-2.07-.23-4.25-1.04-4.25-4.61 0-1.02.36-1.86.97-2.51-.1-.24-.42-1.19.09-2.48 0 0 .78-.25 2.56.95a8.9 8.9 0 0 1 4.66 0c1.78-1.2 2.55-.95 2.55-.95.51 1.29.19 2.24.1 2.48.6.65.96 1.49.96 2.51 0 3.58-2.18 4.37-4.26 4.6.34.29.64.86.64 1.74v2.58c0 .25.16.55.65.45A9.4 9.4 0 0 0 12 2.6z\" fill=\"{FG}\" stroke=\"none\"/>",
            Glyph::Bilibili => "<rect x=\"2.8\" y=\"7.6\" width=\"18.4\" height=\"12.2\" rx=\"4\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><path d=\"M7.2 4.4l2.7 3.2M16.8 4.4l-2.7 3.2\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/><rect x=\"8.4\" y=\"11.6\" width=\"2.1\" height=\"4.2\" rx=\"1.05\" fill=\"{FG}\" stroke=\"none\"/><rect x=\"13.5\" y=\"11.6\" width=\"2.1\" height=\"4.2\" rx=\"1.05\" fill=\"{FG}\" stroke=\"none\"/>",
            Glyph::Heart => "<path d=\"M12 20.2C10.3 18.9 4.4 14.6 4.4 10.7A4.1 4.1 0 0 1 12 8.4a4.1 4.1 0 0 1 7.6 2.3c0 3.9-5.9 8.2-7.6 9.5z\" fill=\"none\" stroke=\"{FG}\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
        };

        Art {
            grid: if matches!(self, Glyph::Minimize | Glyph::Close) {
                12.0
            } else {
                24.0
            },
            body,
        }
    }
}

// --- tests ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Skin;
    use panda_core::model::ThemeMode;

    /// A tone carries its alpha into the art token, and an opaque colour does
    /// not carry a redundant one.
    ///
    /// The palette's whole text hierarchy — `t90` down to `t40` — is black with
    /// an alpha rather than five greys, so a colour that loses its alpha here is
    /// not "a little darker": it is a different colour, and a much harder one.
    /// That is the bug this covers — every glyph drawn in a tone came out solid
    /// black, which is why the floating notice's close glyph stayed hard black
    /// while the notice it sat on was faded to nothing.
    #[test]
    fn a_tone_keeps_its_alpha_in_the_art_token() {
        // Half alpha is the case the tokens are built on, and 0x80 is what
        // rounding 127.5 gives; the two ends are here for the branch either
        // side of it.
        assert_eq!(hex(Color::from_rgba(0.0, 0.0, 0.0, 0.5)), "#00000080");
        assert_eq!(hex(Color::from_rgba(0.0, 0.0, 0.0, 1.0)), "#000000");
        assert_eq!(hex(Color::from_rgba(0.0, 0.0, 0.0, 0.0)), "#00000000");

        // And an accent, which is opaque and so keeps the six digits it has
        // always had: the accent is the overwhelmingly common ink.
        assert_eq!(hex(Color::from_rgb(0.67, 0.53, 0.91)), "#ab87e8");
    }

    /// The same token, against the colours the interface actually hands it.
    #[test]
    fn the_palette_tone_reaches_the_token_intact() {
        let skin = Skin::new(ThemeMode::Light, 300.0, 1.0);

        for (name, tone) in [
            ("t90", skin.t90()),
            ("t75", skin.t75()),
            ("t60", skin.t60()),
            ("t50", skin.t50()),
            ("t40", skin.t40()),
        ] {
            let token = hex(tone);

            assert!(tone.a < 1.0, "`{name}` is a tone, not a solid: {tone:?}");
            assert!(
                token.starts_with("#000000"),
                "`{name}` is not the palette's black: {token}"
            );
            assert_eq!(
                token.len(),
                9,
                "`{name}` reached the token without its alpha: {token}"
            );
        }
    }
}
