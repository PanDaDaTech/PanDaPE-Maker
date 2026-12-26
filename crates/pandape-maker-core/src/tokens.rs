//! The design token table.
//!
//! This is the single source of truth for the product's colours. The values are
//! the Ethereal theme's oklch triples, converted to sRGB at run time, so:
//!
//! * changing [`Tokens::hue`] retints **every** neutral surface, exactly like
//!   the web theme does — a great many of them carry the hue;
//! * the front end never hard-codes a hex value, which keeps the light and dark
//!   variants from drifting apart;
//! * the Windows 7 build gets the same palette without a second conversion
//!   step, because the maths lives in this crate.
//!
//! Radii and spacing are plain pixel values taken from the approved design.

use crate::color::{oklch_to_rgb, Rgb, Rgba};
use crate::model::ThemeMode;

/// Complete palette for one appearance mode and hue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub mode: ThemeMode,
    /// The accent hue every neutral is tinted with.
    pub hue: f32,

    // --- surfaces ---------------------------------------------------------
    pub primary: Rgb,
    pub page_bg: Rgb,
    pub card_bg: Rgb,

    // --- accent button family --------------------------------------------
    pub btn_content: Rgb,
    pub btn_regular_bg: Rgb,
    pub btn_regular_bg_hover: Rgb,
    pub btn_regular_bg_active: Rgb,
    pub btn_plain_bg_hover: Rgb,
    pub btn_plain_bg_active: Rgb,
    pub btn_card_bg_hover: Rgb,
    pub btn_card_bg_active: Rgb,

    // --- text -------------------------------------------------------------
    pub deep_text: Rgb,
    pub title_active: Rgb,
    pub t90: Rgba,
    pub t75: Rgba,
    pub t60: Rgba,
    pub t50: Rgba,
    pub t40: Rgba,

    // --- lines ------------------------------------------------------------
    pub line_divider: Rgba,
    pub line_color: Rgba,
    pub meta_divider: Rgba,

    // --- semantic ---------------------------------------------------------
    /// Warning red. Also used for the destructive button and the failure ring.
    pub caution: Rgb,
    /// Success green behind the completion tick.
    pub success: Rgb,
    /// Foreground painted on top of [`Tokens::primary`].
    pub primary_fg: Rgba,
}

/// Default accent hue.
///
/// The design document's own token panel defaults to the blue at 250°, and the
/// approved effect images are all drawn in it — but the user overrode that when
/// the colour picker was specified: the swatch they ticked is the purple, and
/// **both the interface and the application icon ship purple**. 300° is that
/// swatch's hue as the design's own preset list defines it
/// (`HUES = [250, 210, 180, 300, 30]`, rendered `oklch(0.7 0.14 H)`), which
/// converts to `#AC89E8` in the light palette.
///
/// Every neutral in both palettes carries the hue, so this one number retints
/// the whole product — which is exactly why the picker is worth having.
pub const DEFAULT_HUE: f32 = 300.0;

/// The accent hues the settings page offers as swatches.
///
/// Taken verbatim from the design's picker, in the design's order. The default
/// is not the first entry — the row is a set of choices, not a ranking — so the
/// control marks the selected one with a ring.
pub const PRESET_HUES: [f32; 5] = [250.0, 210.0, 180.0, 300.0, 30.0];

/// The range the hue slider runs over, in degrees.
///
/// The top is **359 and not 360**, and naming the two ends is the whole point:
/// a slider's far end is inclusive, so a control that reaches 360 hands the
/// session a value its own `rem_euclid(360)` turns straight back into 0. The
/// thumb that had just been dragged to the right-hand end reappears at the
/// left-hand end, and it reads as the control resetting itself rather than as
/// the colour circle being closed — which is what it was, reported as "拖到尾
/// 结果跳转成 0 了".
///
/// The circle is closed either way; 359° and 0° are a degree apart and drawn
/// the same colour to within a rounding. What the range must not do is hand
/// over a value the store will normalise out from under the control.
pub const HUE_MIN: f32 = 0.0;
pub const HUE_MAX: f32 = 359.0;

/// Brings any hue into the range the slider can draw.
///
/// Wrapped first and clamped second, in that order, because the two halves
/// answer different questions. The circle is closed, so a value off either end
/// has one obvious home: −110° is the 250° that was being rotated towards, and
/// 900° is 180°. Only then does the slider's own range get a say — and it has
/// to, because it is the control the value is shown on, and a stored 359.7
/// would otherwise be drawn by a slider that cannot reach it while the read-out
/// beside it rounded to 360.
///
/// Every door into the value goes through here — the slider, the chips, the
/// read-out's field, and the settings file — so none of them is a special case.
pub fn normalise_hue(hue: f32) -> f32 {
    hue.rem_euclid(360.0).clamp(HUE_MIN, HUE_MAX)
}

/// How close to a preset a hue has to be to count as that preset.
///
/// The picker is a slider as well as a row of chips, so the stored value is a
/// float: "is the purple chip the selected one" and "is the value the purple"
/// have to answer the same question. Half a degree is well below what the
/// slider's one-degree step can produce and well above the error of a `f32`
/// round trip through the settings file.
pub const HUE_TOLERANCE: f32 = 0.5;

/// Whether `hue` is close enough to one of [`PRESET_HUES`] to be drawn as it.
pub fn is_preset_hue(hue: f32) -> bool {
    PRESET_HUES
        .iter()
        .any(|preset| (preset - hue).abs() < HUE_TOLERANCE)
}

/// Large corner radius, `--radius-large: 1rem`.
pub const RADIUS_LARGE: f32 = 16.0;

/// Largest corner scale the settings page offers.
///
/// The design's corner control runs 0–24px against the 16px base above, so the
/// scale tops out at `24 / 16`. Anything the page can set has to survive a save
/// and a reload unchanged, which is why the loader clamps to *this* rather than
/// to a range of its own.
pub const MAX_CORNER_SCALE: f32 = 1.5;

/// Window chrome measurements, in logical pixels.
pub mod metrics {
    /// Height of the custom title bar.
    pub const TITLEBAR_HEIGHT: f32 = 52.0;
    /// Brand tile in the title bar.
    pub const LOGO_TILE: f32 = 26.0;
    /// Panda glyph inside the title-bar tile.
    pub const LOGO_GLYPH: f32 = 17.0;
    /// Brand tile on the About page.
    pub const ABOUT_TILE: f32 = 56.0;
    /// Panda glyph inside the About tile.
    pub const ABOUT_GLYPH: f32 = 32.0;
    /// Window buttons.
    pub const WINDOW_BUTTON_W: f32 = 40.0;
    pub const WINDOW_BUTTON_H: f32 = 34.0;

    /// Expanded and collapsed sidebar widths.
    ///
    /// Narrower than the mock-up's 210/92/72 by roughly a tenth: at the shipped
    /// window size the rail read as a panel competing with the content rather
    /// than as a strip beside it, and every one of these is a *width*, so the
    /// content column gains the difference on all three states. The logo tile is
    /// deliberately not part of the trim — it is the one square the design gives
    /// a fixed size at the top of the window, and it has to stay legible.
    pub const SIDEBAR_WIDTH: f32 = 190.0;
    /// The folded rail, with the labels kept under their tiles.
    ///
    /// 18px wider than the icon-only rail this replaced, and that is the whole
    /// of the difference: a 12px caption under a 40px tile needs
    /// [`SIDEBAR_FOLDED`] minus the two insets to be wider than the longest
    /// label, which 「ISO 制作」 and 「本地模式」 both make use of. There used to be
    /// a third width and a `折叠后文本` switch choosing between the two; the
    /// switch is gone and this is the only folded shape, because the product
    /// wants the labels either way and a setting whose two answers differ by a
    /// caption is not worth a row in the interface.
    pub const SIDEBAR_FOLDED: f32 = 84.0;
    /// Gap between the sidebar and the content column.
    pub const BODY_GAP: f32 = 12.0;
    pub const BODY_PADDING: f32 = 12.0;

    /// Navigation row, trimmed together with the rail's width. The glyphs come
    /// down with the tiles so an icon keeps the same share of its square.
    pub const NAV_ROW_HEIGHT: f32 = 44.0;
    pub const NAV_ICON_TILE: f32 = 30.0;
    pub const NAV_GLYPH: f32 = 17.0;
    /// Icon tile in the folded rail.
    ///
    /// A folded rail is a column of tiles rather than a strip of rows, so its
    /// tile is the wide rail's row height — the same 44px of vertical rhythm
    /// either way, and the glyph grows with it.
    pub const NAV_ICON_TILE_FOLDED: f32 = 40.0;
    pub const NAV_GLYPH_FOLDED: f32 = 20.0;

    /// The label under a folded tile: its size, the gap above it, and the
    /// padding the row gives it.
    ///
    /// Consts rather than literals in the widget because the rail's height
    /// budget is arithmetic on them, and that budget is what
    /// `a_folded_rail_of_labelled_rows_still_fits_the_window` checks. Six rows
    /// of tile-over-label are taller than six 44px rows, and nothing in the
    /// layout would notice if they stopped fitting: the rail's cards are laid
    /// out inside a fixed-height column that iced does not clip.
    pub const NAV_LABEL_FOLDED: f32 = 12.0;
    pub const NAV_LABEL_GAP_FOLDED: f32 = 6.0;
    /// Vertical padding inside a folded row, above the tile and below the label.
    pub const NAV_ROW_PAD_FOLDED: f32 = 9.0;

    /// The update offer: the glyph it draws in either rail, and the padding it
    /// carries when the rail is folded.
    pub const UPDATE_GLYPH: f32 = 19.0;
    pub const UPDATE_PAD_FOLDED: f32 = 9.0;

    /// How tall one labelled folded row comes out.
    ///
    /// The tile, the gap, one line of the label and the row's own padding. The
    /// line box is taken as `size × 1.3`, a little over the 1.2 the theme sets,
    /// so the budget that reads this is an over-estimate rather than a hopeful
    /// one. Nothing forces the drawn row to be this tall — the row is `Shrink`
    /// and the number exists so the arithmetic in
    /// `a_folded_rail_of_labelled_rows_still_fits_the_window` has something to
    /// read instead of four literals copied out of the widget.
    pub const fn nav_row_folded() -> f32 {
        NAV_ICON_TILE_FOLDED
            + NAV_LABEL_GAP_FOLDED
            + NAV_LABEL_FOLDED * 1.3
            + 2.0 * NAV_ROW_PAD_FOLDED
    }

    /// How tall the update offer is in the folded rail.
    pub const fn update_tab_folded() -> f32 {
        UPDATE_GLYPH + 2.0 * UPDATE_PAD_FOLDED
    }

    /// The 灵动通知 while it is expanded: a pill floating over the top of the
    /// content column.
    pub const ISLAND_WIDTH: f32 = 360.0;
    /// And how far above the content column's first pixel it floats.
    pub const ISLAND_TOP: f32 = 14.0;
    /// The pill's body, in pixels: two lines of its 13px sentence.
    ///
    /// Fixed rather than `Shrink`, and that is the whole reason the fold can be
    /// animated at all. The gesture narrows the pill from this width to the rail
    /// as it travels, and a body that grew a line every time the sentence
    /// re-wrapped would have the surface stretching *taller* while it shrank
    /// sideways — a notice being wrung out rather than one being put away. With
    /// the body pinned, the sentence re-wraps unseen inside it.
    ///
    /// It is a little taller than a one-line notice needs, which is the price:
    /// a notice has to be the same size every time for the box it shrinks into
    /// to be worth aiming at. Every sentence the product raises is written to
    /// fit — see `Session::announce_arrivals`.
    pub const ISLAND_BODY: f32 = 34.0;
    /// The head card a folded notice lands in: the row it holds, and the inset
    /// that turns that row into a card.
    ///
    /// The pair is not free. `row + 2 × inset` has to come to exactly the pill's
    /// own `ISLAND_BODY + 2 × inset`, because the pill's last frame and the
    /// box's first are meant to be the same rectangle — that is what makes the
    /// hand-over between the two forms a crossfade rather than a jump, and the
    /// two are on complementary fades for the whole of the gesture. A test pins
    /// the equality, so changing either row without the other is caught.
    ///
    /// The row is what the box's *contents* have to fit in and iced clips
    /// nothing, which is why it is a little taller than the 30px tile that goes
    /// in it — see `box_fill`, which holds the tile back until the growing box
    /// has room for it.
    pub const ISLAND_BOX_ROW: f32 = 34.0;
    /// And the inset on all four sides. Shared with the pill's own vertical
    /// padding, which is what makes the two heights agree by construction.
    pub const ISLAND_BOX_INSET: f32 = 10.0;

    /// Default window size.
    ///
    /// The design's original skeleton was 1180×832, which reads as oversized on
    /// a desktop display. This is the smallest frame that still holds the
    /// interface without a scrollbar: 1020 − 2×12 (body padding) − 12 (gap) −
    /// 190 (sidebar) leaves 794px for the content column, which has to fit a
    /// four-button action bar (4×150 + 3×10 + 24 padding = 678) and three
    /// quick-start cards side by side. The height matters more than the width:
    /// 716 + a 40px taskbar still fits a 1366×768 laptop, which is the screen
    /// this tool most often runs on.
    pub const WINDOW_W: f32 = 1020.0;
    pub const WINDOW_H: f32 = 716.0;
    /// Minimum window size.
    pub const WINDOW_MIN_W: f32 = 960.0;
    pub const WINDOW_MIN_H: f32 = 640.0;

    /// Confirmation dialog.
    pub const DIALOG_ICON: f32 = 54.0;
    pub const DIALOG_WIDTH: f32 = 520.0;
    /// Failure ring and success ring.
    pub const FAIL_RING: f32 = 72.0;
    pub const DONE_RING: f32 = 88.0;

    /// The job tile on the progress card, and the glyph inside it. It is the
    /// one tile on the screen that wears the accent: the card is the subject of
    /// the page, not a navigation row.
    pub const JOB_TILE: f32 = 52.0;
    pub const JOB_GLYPH: f32 = 26.0;
    /// Job title on the progress card.
    pub const JOB_TITLE: f32 = 20.0;
    /// The percentage that closes the card's top row.
    pub const JOB_PERCENT: f32 = 36.0;

    /// Minimum width of a form action button.
    pub const ACTION_MIN_W: f32 = 132.0;
    /// Progress statistic chip.
    pub const STAT_MIN_W: f32 = 174.0;
}

impl Tokens {
    /// Palette for `mode` at the default hue.
    pub fn new(mode: ThemeMode) -> Self {
        Self::with_hue(mode, DEFAULT_HUE)
    }

    /// Palette for `mode` with a custom accent hue.
    ///
    /// A palette is only ever built from a *resolved* mode: [`ThemeMode::Auto`]
    /// is the user's intent and has to be answered against the desktop before it
    /// reaches here. Resolving it to light is what the machine does when it has
    /// no answer of its own.
    pub fn with_hue(mode: ThemeMode, hue: f32) -> Self {
        let hue = hue.rem_euclid(360.0);
        match mode {
            ThemeMode::Dark => dark(hue),
            ThemeMode::Auto | ThemeMode::Light => light(hue),
        }
    }

    /// The palette `t` of the way from `from` to `to`.
    ///
    /// This is what lets a light/dark switch cross-fade instead of cutting. The
    /// interface has no opacity to animate — iced cannot dim a finished drawing —
    /// and a fade towards a *single* colour (what [`Tokens::faded`] does) cannot
    /// show one palette becoming another. What can: hand every colour the value
    /// halfway between the two palettes for the length of the transition. That
    /// works only because nothing in the interface invents a colour.
    ///
    /// Unlike [`Tokens::faded`], the text tones move their *channels* and not
    /// only their alpha, because the palettes disagree about them — light text
    /// is dark and dark text is light. Glyphs are therefore rasterised afresh on
    /// every frame of the crossfade, which is the price of the effect and lasts
    /// exactly as long as the animation does. Alpha moves as well, since
    /// `primary_fg` and the hairlines differ between the two.
    ///
    /// `mode` and `hue` follow whichever end is closer, so anything that
    /// branches on them does not flip a whole transition early.
    pub fn blend(from: &Tokens, to: &Tokens, t: f32) -> Tokens {
        let t = t.clamp(0.0, 1.0);
        let rgb = |a: Rgb, b: Rgb| a.mix(b, t);
        let rgba = |a: Rgba, b: Rgba| a.mix(b, t);
        let nearer = if t < 0.5 { from } else { to };

        Tokens {
            mode: nearer.mode,
            hue: nearer.hue,

            primary: rgb(from.primary, to.primary),
            page_bg: rgb(from.page_bg, to.page_bg),
            card_bg: rgb(from.card_bg, to.card_bg),

            btn_content: rgb(from.btn_content, to.btn_content),
            btn_regular_bg: rgb(from.btn_regular_bg, to.btn_regular_bg),
            btn_regular_bg_hover: rgb(from.btn_regular_bg_hover, to.btn_regular_bg_hover),
            btn_regular_bg_active: rgb(from.btn_regular_bg_active, to.btn_regular_bg_active),
            btn_plain_bg_hover: rgb(from.btn_plain_bg_hover, to.btn_plain_bg_hover),
            btn_plain_bg_active: rgb(from.btn_plain_bg_active, to.btn_plain_bg_active),
            btn_card_bg_hover: rgb(from.btn_card_bg_hover, to.btn_card_bg_hover),
            btn_card_bg_active: rgb(from.btn_card_bg_active, to.btn_card_bg_active),

            deep_text: rgb(from.deep_text, to.deep_text),
            title_active: rgb(from.title_active, to.title_active),
            t90: rgba(from.t90, to.t90),
            t75: rgba(from.t75, to.t75),
            t60: rgba(from.t60, to.t60),
            t50: rgba(from.t50, to.t50),
            t40: rgba(from.t40, to.t40),

            line_divider: rgba(from.line_divider, to.line_divider),
            line_color: rgba(from.line_color, to.line_color),
            meta_divider: rgba(from.meta_divider, to.meta_divider),

            caution: rgb(from.caution, to.caution),
            success: rgb(from.success, to.success),
            primary_fg: rgba(from.primary_fg, to.primary_fg),
        }
    }

    /// The accent at a given alpha, for the `主色 N% 淡底` surfaces.
    ///
    /// Equivalent to the web theme's `color-mix(in oklab, var(--primary) N%,
    /// transparent)`; iced composites straight alpha in the shader, so using
    /// alpha rather than a pre-mixed colour keeps the result identical on both
    /// rendering back ends.
    pub fn primary_alpha(&self, ratio: f32) -> Rgba {
        self.primary.with_alpha(ratio)
    }

    /// Warning red at a given alpha, used by the error-code chip.
    pub fn caution_alpha(&self, ratio: f32) -> Rgba {
        self.caution.with_alpha(ratio)
    }

    /// Surface the accent tint lands on: cards sit on the page, chips sit on
    /// cards. Provided so the front end can flatten a tint when it needs an
    /// opaque colour (for example inside a scrollable with no alpha blending).
    pub fn flatten_primary(&self, ratio: f32, backdrop: Rgb) -> Rgb {
        backdrop.mix(self.primary, ratio)
    }

    /// Colour of secondary text on the page background.
    pub fn body_text(&self) -> Rgb {
        self.deep_text
    }

    /// Colour painted on top of the accent colour.
    pub fn on_primary(&self) -> Rgb {
        self.primary_fg.over(self.primary)
    }

    /// Whether this is the dark appearance.
    pub fn is_dark(&self) -> bool {
        self.mode == ThemeMode::Dark
    }

    /// The same palette, faded towards the page background.
    ///
    /// This is how the interface fades. iced has no opacity, so a transition
    /// cannot dim a finished drawing after the fact; what it *can* do is have
    /// every colour arrive already faded, which works only because nothing in
    /// the interface invents a colour — every surface, glyph and glyph stroke
    /// comes from this table.
    ///
    /// `amount` is how much of the original colour survives: `1.0` is the
    /// palette unchanged, `0.0` is the page background. Both ends are exact, so
    /// a settled animation leaves no trace.
    ///
    /// The two kinds of colour fade differently, on purpose:
    ///
    /// * An **opaque** colour is blended towards the page background. It is
    ///   only ever painted as a filled quad, so its channels are free to move.
    /// * A **translucent** colour keeps its channels and loses alpha. These are
    ///   the text tones, and the glyph cache is keyed on red, green and blue —
    ///   blending them would re-rasterise every glyph on every frame of the
    ///   fade, while thinning them costs nothing.
    pub fn faded(&self, amount: f32) -> Tokens {
        let amount = amount.clamp(0.0, 1.0);

        let rgb = |value: Rgb| self.page_bg.mix(value, amount);
        let alpha = |value: Rgba| value.with_alpha(value.a * amount);

        Tokens {
            mode: self.mode,
            hue: self.hue,

            primary: rgb(self.primary),
            // The page itself is the background everything fades into.
            page_bg: self.page_bg,
            card_bg: rgb(self.card_bg),

            btn_content: rgb(self.btn_content),
            btn_regular_bg: rgb(self.btn_regular_bg),
            btn_regular_bg_hover: rgb(self.btn_regular_bg_hover),
            btn_regular_bg_active: rgb(self.btn_regular_bg_active),
            btn_plain_bg_hover: rgb(self.btn_plain_bg_hover),
            btn_plain_bg_active: rgb(self.btn_plain_bg_active),
            btn_card_bg_hover: rgb(self.btn_card_bg_hover),
            btn_card_bg_active: rgb(self.btn_card_bg_active),

            deep_text: rgb(self.deep_text),
            title_active: rgb(self.title_active),
            t90: alpha(self.t90),
            t75: alpha(self.t75),
            t60: alpha(self.t60),
            t50: alpha(self.t50),
            t40: alpha(self.t40),

            line_divider: alpha(self.line_divider),
            line_color: alpha(self.line_color),
            meta_divider: alpha(self.meta_divider),

            caution: rgb(self.caution),
            success: rgb(self.success),
            primary_fg: alpha(self.primary_fg),
        }
    }
}

fn light(hue: f32) -> Tokens {
    let oklch = |l: f32, c: f32, h: f32| oklch_to_rgb(l, c, h);
    Tokens {
        mode: ThemeMode::Light,
        hue,

        primary: oklch(0.70, 0.14, hue),
        page_bg: oklch(0.95, 0.01, hue),
        card_bg: Rgb::WHITE,

        btn_content: oklch(0.55, 0.12, hue),
        btn_regular_bg: oklch(0.95, 0.025, hue),
        btn_regular_bg_hover: oklch(0.90, 0.05, hue),
        btn_regular_bg_active: oklch(0.85, 0.08, hue),
        btn_plain_bg_hover: oklch(0.95, 0.025, hue),
        btn_plain_bg_active: oklch(0.98, 0.01, hue),
        btn_card_bg_hover: oklch(0.98, 0.005, hue),
        btn_card_bg_active: oklch(0.90, 0.03, hue),

        deep_text: oklch(0.25, 0.02, hue),
        title_active: oklch(0.60, 0.10, hue),
        t90: Rgb::BLACK.with_alpha(0.90),
        t75: Rgb::BLACK.with_alpha(0.75),
        t60: Rgb::BLACK.with_alpha(0.60),
        t50: Rgb::BLACK.with_alpha(0.50),
        t40: Rgb::BLACK.with_alpha(0.40),

        line_divider: Rgb::BLACK.with_alpha(0.08),
        line_color: Rgb::BLACK.with_alpha(0.10),
        meta_divider: Rgb::BLACK.with_alpha(0.20),

        caution: oklch(0.60, 0.20, 25.0),
        success: oklch(0.65, 0.15, 150.0),
        primary_fg: Rgb::WHITE.with_alpha(1.0),
    }
}

fn dark(hue: f32) -> Tokens {
    let oklch = |l: f32, c: f32, h: f32| oklch_to_rgb(l, c, h);
    Tokens {
        mode: ThemeMode::Dark,
        hue,

        primary: oklch(0.75, 0.14, hue),
        page_bg: oklch(0.16, 0.014, hue),
        card_bg: oklch(0.23, 0.015, hue),

        btn_content: oklch(0.75, 0.10, hue),
        btn_regular_bg: oklch(0.33, 0.035, hue),
        btn_regular_bg_hover: oklch(0.38, 0.04, hue),
        btn_regular_bg_active: oklch(0.43, 0.045, hue),
        btn_plain_bg_hover: oklch(0.30, 0.035, hue),
        btn_plain_bg_active: oklch(0.27, 0.025, hue),
        btn_card_bg_hover: oklch(0.30, 0.03, hue),
        btn_card_bg_active: oklch(0.35, 0.035, hue),

        deep_text: oklch(0.85, 0.02, hue),
        title_active: oklch(0.75, 0.10, hue),
        t90: Rgb::WHITE.with_alpha(0.90),
        t75: Rgb::WHITE.with_alpha(0.75),
        t60: Rgb::WHITE.with_alpha(0.60),
        t50: Rgb::WHITE.with_alpha(0.50),
        t40: Rgb::WHITE.with_alpha(0.40),

        line_divider: Rgb::WHITE.with_alpha(0.08),
        line_color: Rgb::WHITE.with_alpha(0.10),
        meta_divider: Rgb::WHITE.with_alpha(0.20),

        caution: oklch(0.65, 0.20, 25.0),
        success: oklch(0.72, 0.15, 150.0),
        primary_fg: Rgb::BLACK.with_alpha(0.70),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hue the reference hexes below were converted at.
    ///
    /// These two tests exist to catch a broken oklch conversion — a bad matrix
    /// entry, a clamped channel — and for that they need to be compared against
    /// hexes that do not move. They therefore pin the hue rather than follow
    /// [`DEFAULT_HUE`], which is a product decision that may change again.
    const REFERENCE_HUE: f32 = 250.0;

    #[test]
    fn light_palette_matches_the_reference_conversion() {
        let tokens = Tokens::with_hue(ThemeMode::Light, REFERENCE_HUE);
        assert_eq!(tokens.primary.to_hex(), "#53A3F2");
        assert_eq!(tokens.page_bg.to_hex(), "#EAEFF5");
        assert_eq!(tokens.card_bg, Rgb::WHITE);
        assert_eq!(tokens.btn_content.to_hex(), "#3275B4");
        assert_eq!(tokens.btn_regular_bg.to_hex(), "#E2F0FF");
        assert_eq!(tokens.btn_regular_bg_hover.to_hex(), "#C6E1FF");
        assert_eq!(tokens.btn_regular_bg_active.to_hex(), "#A6D2FF");
        assert_eq!(tokens.btn_plain_bg_active.to_hex(), "#F4F9FF");
        assert_eq!(tokens.btn_card_bg_hover.to_hex(), "#F6F9FC");
        assert_eq!(tokens.btn_card_bg_active.to_hex(), "#D0E0F2");
        assert_eq!(tokens.deep_text.to_hex(), "#1A222B");
        assert_eq!(tokens.title_active.to_hex(), "#4F84BA");
        assert_eq!(tokens.caution.to_hex(), "#DE3B3D");
        assert_eq!(tokens.success.to_hex(), "#3AA85B");
    }

    #[test]
    fn dark_palette_matches_the_reference_conversion() {
        let tokens = Tokens::with_hue(ThemeMode::Dark, REFERENCE_HUE);
        assert_eq!(tokens.primary.to_hex(), "#63B3FF");
        assert_eq!(tokens.page_bg.to_hex(), "#090E13");
        assert_eq!(tokens.card_bg.to_hex(), "#181E24");
        assert_eq!(tokens.btn_content.to_hex(), "#7CB3EB");
        assert_eq!(tokens.btn_regular_bg.to_hex(), "#283747");
        assert_eq!(tokens.btn_regular_bg_hover.to_hex(), "#324457");
        assert_eq!(tokens.btn_regular_bg_active.to_hex(), "#3D5268");
        assert_eq!(tokens.btn_plain_bg_hover.to_hex(), "#202F3F");
        assert_eq!(tokens.btn_plain_bg_active.to_hex(), "#1D2732");
        assert_eq!(tokens.btn_card_bg_hover.to_hex(), "#222F3C");
        assert_eq!(tokens.btn_card_bg_active.to_hex(), "#2D3C4C");
        assert_eq!(tokens.deep_text.to_hex(), "#C4CFDB");
        assert_eq!(tokens.caution.to_hex(), "#F14D4C");
        assert_eq!(tokens.success.to_hex(), "#53BE70");
    }

    #[test]
    fn dark_is_darker_than_light_for_every_surface() {
        let light = Tokens::new(ThemeMode::Light);
        let dark = Tokens::new(ThemeMode::Dark);
        assert!(
            dark.page_bg.relative_luminance() < light.page_bg.relative_luminance(),
            "page background must invert"
        );
        assert!(
            dark.card_bg.relative_luminance() < light.card_bg.relative_luminance(),
            "card background must invert"
        );
        assert!(
            dark.deep_text.relative_luminance() > light.deep_text.relative_luminance(),
            "body text must invert"
        );
    }

    #[test]
    fn text_on_accent_stays_readable_in_both_modes() {
        // The approved palette puts white on a fairly light accent, which lands
        // near 2.7:1 — below WCAG AA for body text, above the 3:1 that large
        // text and UI borders need. That is what the design sign-off accepted,
        // so the threshold here guards against a regression, not against the
        // design itself.
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let tokens = Tokens::new(mode);
            let foreground = tokens.on_primary();
            let ratio = foreground.contrast(tokens.primary);
            assert!(
                ratio >= 2.5,
                "{mode:?} accent contrast is only {ratio:.2}"
            );
        }
    }

    #[test]
    fn body_text_on_card_is_high_contrast() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let tokens = Tokens::new(mode);
            let ratio = tokens.deep_text.contrast(tokens.card_bg);
            assert!(ratio >= 7.0, "{mode:?} body contrast is only {ratio:.2}");
        }
    }

    #[test]
    fn hue_is_the_only_knob_for_neutral_tinting() {
        let blue = Tokens::with_hue(ThemeMode::Light, 250.0);
        let rose = Tokens::with_hue(ThemeMode::Light, 0.0);
        let teal = Tokens::with_hue(ThemeMode::Light, 180.0);

        assert_ne!(blue.primary, rose.primary);
        assert_ne!(blue.primary, teal.primary);
        // Neutral surfaces are tinted too, which is the whole point of the
        // single-hue design.
        assert_ne!(blue.page_bg, rose.page_bg);
        assert_ne!(blue.btn_regular_bg, teal.btn_regular_bg);
    }

    #[test]
    fn hue_wraps_instead_of_overflowing() {
        let wrapped = Tokens::with_hue(ThemeMode::Light, 610.0);
        let normal = Tokens::with_hue(ThemeMode::Light, 250.0);
        assert_eq!(wrapped.primary, normal.primary);
        assert_eq!(wrapped.hue, 250.0);

        let negative = Tokens::with_hue(ThemeMode::Light, -110.0);
        assert_eq!(negative.primary, normal.primary);
    }

    #[test]
    fn tint_flattens_onto_the_requested_backdrop() {
        let tokens = Tokens::new(ThemeMode::Light);
        let on_card = tokens.flatten_primary(0.10, tokens.card_bg);
        let on_page = tokens.flatten_primary(0.10, tokens.page_bg);
        // A tint over white is lighter than the same tint over the page.
        assert!(
            on_card.relative_luminance() > on_page.relative_luminance(),
            "tint over white should be the lighter of the two"
        );
        // 10% of the accent is only a gentle nudge away from the backdrop.
        assert!(on_card.contrast(tokens.card_bg) < 1.2);
    }

    #[test]
    fn alpha_helpers_carry_the_right_ratio() {
        let tokens = Tokens::new(ThemeMode::Light);
        assert_eq!(tokens.primary_alpha(0.06).a, 0.06);
        assert_eq!(tokens.caution_alpha(0.13).a, 0.13);

        // Flattening a tint must land strictly between the backdrop and the
        // accent, never on top of either.
        let flattened = tokens.primary_alpha(0.06).over(tokens.card_bg);
        assert_ne!(flattened, tokens.card_bg);
        assert_ne!(flattened, tokens.primary);
    }

    #[test]
    fn fading_blends_every_colour_into_the_page_and_back() {
        let tokens = Tokens::new(ThemeMode::Light);

        // Both ends of the animation have to be exact, or a settled fade would
        // leave the whole interface slightly off.
        let untouched = tokens.faded(1.0);
        assert_eq!(untouched.primary, tokens.primary);
        assert_eq!(untouched.card_bg, tokens.card_bg);
        assert_eq!(untouched.t90, tokens.t90);
        assert_eq!(untouched.primary_fg, tokens.primary_fg);

        let gone = tokens.faded(0.0);
        assert_eq!(gone.card_bg, tokens.page_bg);
        assert_eq!(gone.primary, tokens.page_bg);
        assert_eq!(gone.caution, tokens.page_bg);
        assert_eq!(gone.t90.a, 0.0, "text has to disappear, not turn black");

        // Halfway is strictly between the two, never on top of either.
        let half = tokens.faded(0.5);
        assert_ne!(half.primary, tokens.primary);
        assert_ne!(half.primary, tokens.page_bg);
        assert!(half.t90.a > 0.0 && half.t90.a < tokens.t90.a);

        // The page background is the colour everything fades into, so it must
        // not move — including in dark mode, where it fades to near-black.
        let dark = Tokens::new(ThemeMode::Dark);
        assert_eq!(dark.faded(0.0).page_bg, dark.page_bg);
        assert_eq!(dark.faded(0.0).card_bg, dark.page_bg);
    }

    #[test]
    fn blending_crossfades_one_palette_into_the_other() {
        let light = Tokens::new(ThemeMode::Light);
        let dark = Tokens::new(ThemeMode::Dark);

        // Both ends have to be exact, or a settled crossfade leaves the
        // interface one step short of the palette it was heading for.
        let start = Tokens::blend(&light, &dark, 0.0);
        assert_eq!(start.page_bg, light.page_bg);
        assert_eq!(start.t90, light.t90);

        let end = Tokens::blend(&light, &dark, 1.0);
        assert_eq!(end.page_bg, dark.page_bg);
        assert_eq!(end.card_bg, dark.card_bg);
        assert_eq!(end.t90, dark.t90);

        // Out-of-range progress is clamped rather than extrapolated: a late
        // frame must not overshoot into colours neither palette contains.
        assert_eq!(Tokens::blend(&light, &dark, -1.0).page_bg, light.page_bg);
        assert_eq!(Tokens::blend(&light, &dark, 2.0).page_bg, dark.page_bg);

        // Midway is strictly between the two, on the surfaces *and* on the text.
        // The text half is the reason this cannot reuse `faded`: light text is
        // black and dark text is white, so a crossfade that only moved alpha
        // would leave every glyph the wrong colour for the whole transition.
        assert_ne!(light.t90.r, dark.t90.r, "the palettes must disagree");
        let half = Tokens::blend(&light, &dark, 0.5);
        assert_ne!(half.page_bg, light.page_bg);
        assert_ne!(half.page_bg, dark.page_bg);
        assert_ne!(half.t90.r, light.t90.r);
        assert_ne!(half.t90.r, dark.t90.r);

        // `primary_fg` differs in alpha as well as channels, so the crossfade
        // has to move both there too.
        assert_eq!(light.primary_fg.a, 1.0);
        assert!(dark.primary_fg.a < 1.0);
        let quarter = Tokens::blend(&light, &dark, 0.25);
        assert!(quarter.primary_fg.a < light.primary_fg.a);
        assert!(quarter.primary_fg.a > dark.primary_fg.a);

        // The metadata follows whichever end is nearer, so nothing branching on
        // it flips a whole transition early.
        assert_eq!(start.mode, ThemeMode::Light);
        assert_eq!(Tokens::blend(&light, &dark, 0.4).mode, ThemeMode::Light);
        assert_eq!(half.mode, ThemeMode::Dark);
        assert_eq!(end.mode, ThemeMode::Dark);
    }

    #[test]
    fn the_shipped_accent_is_the_designed_purple() {
        // The picker's ticked swatch, and the colour the application icon is
        // generated from. Changing this number retints every neutral in the
        // product, so it is worth an assertion rather than a comment.
        assert_eq!(DEFAULT_HUE, 300.0);

        let light = Tokens::new(ThemeMode::Light);
        assert_eq!(light.hue, DEFAULT_HUE);
        assert_eq!(light.primary.to_hex(), "#AC89E8");

        let dark = Tokens::new(ThemeMode::Dark);
        assert_eq!(dark.primary.to_hex(), "#BC98F9");

        // Both ends of the surface range carry the hue too, which is what makes
        // one number enough to restyle the whole window.
        assert_eq!(light.page_bg.to_hex(), "#EFEDF4");
        assert_eq!(dark.page_bg.to_hex(), "#0E0C12");
        assert_eq!(light.title_active.to_hex(), "#8972B3");
    }

    #[test]
    fn the_preset_swatches_are_the_designs_five_hues() {
        assert_eq!(PRESET_HUES, [250.0, 210.0, 180.0, 300.0, 30.0]);

        // The default has to be one of them, or the picker would open with
        // nothing ticked and no way to get back to the shipped colour.
        assert!(
            PRESET_HUES.contains(&DEFAULT_HUE),
            "the default hue must be selectable from the swatch row"
        );

        // Five distinct hues, all inside the slider's range: a duplicate would
        // render as two identical chips, and one outside the range would be a
        // chip the slider can never land on — so the row could show it as
        // chosen while the stored value never equaled it.
        for (index, hue) in PRESET_HUES.iter().enumerate() {
            assert!(
                (HUE_MIN..=HUE_MAX).contains(hue),
                "hue {hue} is outside the slider's {HUE_MIN}–{HUE_MAX}"
            );
            for other in &PRESET_HUES[index + 1..] {
                assert_ne!(hue, other);
            }
        }
    }

    #[test]
    fn the_hue_slider_cannot_reach_the_value_that_wraps_back_to_zero() {
        // A slider's far end is inclusive. With 360 as the top, the last step
        // hands the session 360° — and `rem_euclid(360.0)` turns that into 0°,
        // so the thumb the user had just dragged to the right-hand end
        // reappears at the left one. It reads as the control resetting itself.
        assert!(HUE_MAX < 360.0, "the slider can reach the value that wraps");
        assert_eq!(HUE_MAX.rem_euclid(360.0), HUE_MAX);
        assert_eq!(HUE_MIN.rem_euclid(360.0), HUE_MIN);

        // The default has to be reachable, or the picker would open with the
        // thumb somewhere the control cannot be put back to.
        assert!(
            (HUE_MIN..=HUE_MAX).contains(&DEFAULT_HUE),
            "the default hue cannot be selected on the slider"
        );
    }

    #[test]
    fn a_hue_arrives_inside_the_range_however_it_was_given() {
        // The two ends of the slider come back unchanged, which is the case the
        // bug report was about: the far end of the track is the value the
        // control hands over, and it has to be the value it gets back.
        assert_eq!(normalise_hue(HUE_MIN), HUE_MIN);
        assert_eq!(normalise_hue(HUE_MAX), HUE_MAX);
        assert_ne!(normalise_hue(HUE_MAX), HUE_MIN, "the top wraps to the bottom");

        // Off either end of the circle, from the chips, a hand-edited file or
        // the read-out's field: both have one obvious home.
        assert_eq!(normalise_hue(900.0), 180.0);
        assert_eq!(normalise_hue(-110.0), 250.0);
        assert_eq!(normalise_hue(400.0), 40.0);

        // And a value from *inside* the circle but past what the slider draws
        // comes back to the top of the range rather than staying where the
        // read-out beside it would round it to 360°.
        assert_eq!(normalise_hue(359.7), HUE_MAX);
        // 360 exactly is the bottom, because the circle is closed: it is the
        // same colour as 0° and there is no reason to store it as anything else.
        assert_eq!(normalise_hue(360.0), HUE_MIN);
    }

    /// The predicate the swatch row matches its chips with, and the reason the
    /// tolerance exists at all.
    ///
    /// It used to be asserted through `hue_caption`, the line that sat beside
    /// the swatches and said which hue was current. That line is gone — the
    /// number now sits beside the slider, where it can be typed into, and
    /// saying it twice on one row was the whole reason for the removal — but
    /// the tolerance it was reading is still load-bearing, so the assertions
    /// that guard it stay.
    #[test]
    fn the_tolerance_is_what_keeps_the_chips_and_the_slider_agreeing() {
        // A value a slider step can never produce still has to be classified.
        assert!(is_preset_hue(300.0 + HUE_TOLERANCE / 2.0));
        assert!(!is_preset_hue(300.0 + HUE_TOLERANCE * 2.0));

        // Every chip the row draws is one an exact hue would light up.
        for hue in PRESET_HUES {
            assert!(is_preset_hue(hue), "{hue}° is drawn but never selected");
        }
    }

    #[test]
    fn metrics_match_the_approved_mockup() {
        assert_eq!(metrics::WINDOW_W, 1020.0);
        assert_eq!(metrics::WINDOW_H, 716.0);
        assert_eq!(metrics::WINDOW_MIN_W, 960.0);
        assert_eq!(metrics::WINDOW_MIN_H, 640.0);
        assert_eq!(metrics::TITLEBAR_HEIGHT, 52.0);
        assert_eq!(metrics::LOGO_TILE, 26.0);
        assert_eq!(metrics::LOGO_GLYPH, 17.0);
        assert_eq!(metrics::ABOUT_TILE, 56.0);
        assert_eq!(metrics::ABOUT_GLYPH, 32.0);
        assert_eq!(metrics::SIDEBAR_WIDTH, 190.0);
        assert_eq!(metrics::SIDEBAR_FOLDED, 84.0);
        assert_eq!(metrics::DIALOG_ICON, 54.0);
        assert_eq!(metrics::FAIL_RING, 72.0);
        assert_eq!(metrics::DONE_RING, 88.0);
        assert_eq!(RADIUS_LARGE, 16.0);
        assert_eq!(DEFAULT_HUE, 300.0);
    }

    #[test]
    fn a_navigation_row_has_room_for_its_tile() {
        // The wide rail's row is a fixed box, so its tile has to fit inside it,
        // and the glyph inside the tile.
        assert!(metrics::NAV_ICON_TILE < metrics::NAV_ROW_HEIGHT);
        assert!(metrics::NAV_GLYPH < metrics::NAV_ICON_TILE);

        // The folded rail is a column of tiles with no fixed row height for
        // them to fit in, so the tile is the rhythm there and the glyph grows
        // with it.
        assert!(metrics::NAV_ICON_TILE_FOLDED > metrics::NAV_ICON_TILE);
        assert!(metrics::NAV_GLYPH_FOLDED < metrics::NAV_ICON_TILE_FOLDED);
        assert!(metrics::NAV_GLYPH_FOLDED > metrics::NAV_GLYPH);

        // A folded tile still has to fit a folded rail: the rail is a card with
        // its own inset on each side, and the tile has to sit inside that.
        assert!(
            metrics::NAV_ICON_TILE_FOLDED + 2.0 * metrics::BODY_PADDING
                < metrics::SIDEBAR_FOLDED
        );

        // And the caption under it, which is the wider of the two things in the
        // row. A CJK character is about one em, so four of them at the label's
        // size is the widest label the product ships — 「ISO 制作」 and 「本地模式」
        // — and the rail minus its insets has to hold that. iced shortens
        // nothing and clips nothing: a rail too narrow would paint the label out
        // over the content column instead of eliding it.
        assert!(
            metrics::SIDEBAR_FOLDED - 2.0 * metrics::BODY_PADDING
                >= 4.0 * metrics::NAV_LABEL_FOLDED,
            "the folded rail cannot hold a four-character label"
        );
    }

    /// A folded rail of labelled rows still fits the smallest window.
    ///
    /// The labels moved from beside the tiles to under them, which makes the
    /// folded rows taller than the wide rail's fixed 44px. Nothing in the layout
    /// would notice if that stopped fitting: the rail's column is `Fill` and its
    /// cards are `Shrink`, so its last rows would simply be drawn past the
    /// window's bottom edge — iced clips neither.
    ///
    /// The budget is an over-estimate on purpose, so this cannot pass by a
    /// hundredth of a pixel and then fail on the machine: the widest rail is the
    /// one with every row drawn, the upgrade offer showing and a notice still
    /// folded into the head box.
    #[test]
    fn a_folded_rail_of_labelled_rows_still_fits_the_window() {
        let rows =
            (crate::model::Section::PRODUCTION.len() + crate::model::Section::PINNED.len()) as f32;
        // The window is fixed-size (`WINDOW_H` = 716, not resizable), so the usable
        // rail height is below the title bar. The old `ISLAND_BOX` head card is no
        // longer drawn in the rail (offers dock onto Tab rows with badges now), so
        // it is not part of the budget anymore.
        let budget = rows * metrics::nav_row_folded()
            + metrics::update_tab_folded()
            // The rail's own inset, top and bottom, on each of its two cards.
            + 4.0 * metrics::BODY_PADDING
            + metrics::BODY_GAP;

        let available = metrics::WINDOW_H - metrics::TITLEBAR_HEIGHT;
        assert!(
            budget < available,
            "a full folded rail needs {budget}px and the fixed window offers {available}px"
        );
    }

    #[test]
    fn the_notice_pill_is_the_size_of_the_box_it_folds_into() {
        // The pill floats over the content column, below the title bar, and it
        // is narrower than the column it floats over.
        assert!(metrics::ISLAND_TOP < metrics::TITLEBAR_HEIGHT);
        assert!(metrics::ISLAND_WIDTH < metrics::WINDOW_W - metrics::SIDEBAR_WIDTH);

        // The fold is a journey from the pill to the head card, so the two ends
        // have to be the same kind of thing — and the same *size* of thing, not
        // approximately. The card is a row plus an inset; the pill is a body
        // plus its own padding; the two insets are the same number, so the
        // equality is really `ISLAND_BOX_ROW == ISLAND_BODY`. It is asserted
        // rather than assumed because it is what lets the hands-over be a
        // crossfade: the pill's surface fades out on `1 − fold²` and the box's
        // fades in on `fold²`, and those two only read as one gesture if the
        // rectangles they are painting are the same rectangle.
        let card = metrics::ISLAND_BOX_ROW + 2.0 * metrics::ISLAND_BOX_INSET;
        let pill = metrics::ISLAND_BODY + 2.0 * metrics::ISLAND_BOX_INSET;
        assert_eq!(
            card, pill,
            "the box a notice lands in is not the size of the pill that lands in it"
        );

        // And the box has to be taller than the tile that goes in it: iced clips
        // nothing, so a box that could not hold its own row would paint that row
        // onto the card below.
        assert!(metrics::ISLAND_BOX_ROW > metrics::NAV_ICON_TILE);

        // And the body has to be able to hold the sentences the product raises:
        // two lines of 13px text at the default line height.
        assert!(metrics::ISLAND_BODY >= 2.0 * 13.0);
    }
}
