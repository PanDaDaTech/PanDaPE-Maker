//! The iced-side view of the design tokens.
//!
//! Nothing here invents a colour. Every value comes from
//! [`panda_core::tokens::Tokens`], which computes the sRGB triplets from the
//! accent hue at run time — so moving the hue slider recolours the whole window
//! exactly the way the web theme does, including in dark mode, without a single
//! hard-coded hex value in the interface layer.

use iced::theme::Palette;
use iced::{Color, Font, Theme};
use panda_core::color::{Rgb, Rgba};
use panda_core::model::ThemeMode;
use panda_core::tokens::Tokens;

/// The interface font.
///
/// MiSans is compiled into the executable (see [`INTERFACE_FONT`]) rather than
/// looked up on the system, so the interface is the same typeface on Windows 7
/// and on Windows 11, in every language, whatever fonts the user happens to
/// have installed. It is also the first face the design was reviewed as.
///
/// The name has to match the family the font file declares: `MiSans` is its
/// typographic family, "MiSans Medium" its regular family. Either resolves;
/// the typographic one is the stable choice, because it does not change when a
/// second weight is added to the family.
pub const UI_FONT: &str = "MiSans";

/// The bytes of [`UI_FONT`], handed to iced at start-up.
///
/// Not subsetted on purpose: the full face keeps every CJK glyph the interface
/// can ever be asked to show available, including the ones that only appear in
/// paths, device labels and log lines produced at run time.
///
/// # The asset is not byte-identical to upstream MiSans
///
/// Its `OS/2.usWeightClass` was rewritten from `380` to `400`; nothing else was
/// touched. Upstream MiSans Medium declares a non-standard `380`, and iced can
/// only ever ask for one of nine weights (`Weight` has no in-between steps), so
/// the requested weight could never equal the face weight. `cosmic-text` picks
/// the *default family* only when those two match exactly
/// (`FontMatchKey::font_weight_diff == 0`) — a mismatch makes it skip the family
/// outright and shape with whatever system font comes first. The interface
/// therefore rendered in a fallback face while every Chinese glyph came out as a
/// `.notdef` box. Re-tagging the weight to `400` is what makes [`UI_FONT`]
/// actually resolve; see also the shaping patch in `vendor/iced_tiny_skia`.
pub const INTERFACE_FONT: &[u8] = include_bytes!("../assets/MiSans-Medium.ttf");

/// Used for error codes, checksums and the log tail, where digits must line up.
///
/// Deliberately still a system face: MiSans has no monospaced companion, and a
/// column of hex offsets that does not line up is worse than a second family
/// in the window.
pub const MONO_FONT: &str = "Consolas";

fn rgb(value: Rgb) -> Color {
    Color {
        r: value.r as f32 / 255.0,
        g: value.g as f32 / 255.0,
        b: value.b as f32 / 255.0,
        a: 1.0,
    }
}

fn rgba(value: Rgba) -> Color {
    Color {
        r: value.r as f32 / 255.0,
        g: value.g as f32 / 255.0,
        b: value.b as f32 / 255.0,
        a: value.a,
    }
}

/// A token table plus the corner-radius scale, which is the only piece of
/// appearance that is not a colour.
#[derive(Debug, Clone, Copy)]
pub struct Skin {
    tokens: Tokens,
    corner: f32,
}

impl Skin {
    pub fn new(mode: ThemeMode, hue: f32, corner_scale: f32) -> Self {
        Self {
            tokens: Tokens::with_hue(mode, hue),
            corner: corner_scale.clamp(0.0, panda_core::tokens::MAX_CORNER_SCALE),
        }
    }

    /// The skin `amount` of the way from `from` to `to`.
    ///
    /// The light/dark transition. Every page already reads its colours one at a
    /// time through [`Skin`], so handing the whole interface an interpolated
    /// token table is enough to cross-fade the entire window — including the
    /// parts that are not redrawn, because there is no such thing here: the
    /// palette *is* the drawing.
    ///
    /// The corner scale travels with the destination from the first frame: a
    /// radius is a measurement rather than a colour, and animating it would make
    /// the interface look like it was being resized.
    pub fn blend(from: &Skin, to: &Skin, amount: f32) -> Self {
        Self {
            tokens: Tokens::blend(&from.tokens, &to.tokens, amount),
            corner: to.corner,
        }
    }

    pub fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    /// The accent as it would look at a different hue, in this skin's
    /// appearance.
    ///
    /// Used by the settings page's swatch row, where each chip has to *be* the
    /// colour it selects. Building a whole `Skin` per chip would work but would
    /// convert two dozen oklch triples to draw five squares.
    pub fn primary_at(&self, hue: f32) -> Color {
        let mode = if self.is_dark() {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        rgb(Tokens::with_hue(mode, hue).primary)
    }

    /// The same skin, faded towards the page background.
    ///
    /// This is the whole of the page-transition animation. iced cannot dim a
    /// drawing once it exists — there is no opacity anywhere in the renderer —
    /// so instead of fading the frame, the colours the frame is *made of* are
    /// handed over already blended. It works because nothing in the interface
    /// invents a colour: every one of them is read out of this skin.
    ///
    /// `amount` is how much of the interface is visible, `1.0` being all of it.
    pub fn faded(&self, amount: f32) -> Self {
        Self {
            tokens: self.tokens.faded(amount),
            corner: self.corner,
        }
    }

    pub fn is_dark(&self) -> bool {
        self.tokens.is_dark()
    }

    /// Applies the user's corner-radius preference to a base radius.
    pub fn radius(&self, base: f32) -> f32 {
        base * self.corner
    }

    // --- surfaces -----------------------------------------------------------

    pub fn primary(&self) -> Color {
        rgb(self.tokens.primary)
    }

    pub fn on_primary(&self) -> Color {
        rgb(self.tokens.on_primary())
    }

    pub fn page(&self) -> Color {
        rgb(self.tokens.page_bg)
    }

    pub fn card(&self) -> Color {
        rgb(self.tokens.card_bg)
    }

    // --- text ---------------------------------------------------------------

    pub fn text(&self) -> Color {
        rgb(self.tokens.deep_text)
    }

    pub fn title(&self) -> Color {
        rgb(self.tokens.title_active)
    }

    pub fn t90(&self) -> Color {
        rgba(self.tokens.t90)
    }

    pub fn t75(&self) -> Color {
        rgba(self.tokens.t75)
    }

    pub fn t60(&self) -> Color {
        rgba(self.tokens.t60)
    }

    pub fn t50(&self) -> Color {
        rgba(self.tokens.t50)
    }

    pub fn t40(&self) -> Color {
        rgba(self.tokens.t40)
    }

    // --- lines --------------------------------------------------------------

    pub fn divider(&self) -> Color {
        rgba(self.tokens.line_divider)
    }

    pub fn meta(&self) -> Color {
        rgba(self.tokens.meta_divider)
    }

    // --- semantics ----------------------------------------------------------

    pub fn caution(&self) -> Color {
        rgb(self.tokens.caution)
    }

    pub fn success(&self) -> Color {
        rgb(self.tokens.success)
    }

    // --- button families ----------------------------------------------------

    pub fn regular(&self) -> Color {
        rgb(self.tokens.btn_regular_bg)
    }

    /// The text colour that sits inside [`Skin::regular`].
    pub fn content(&self) -> Color {
        rgb(self.tokens.btn_content)
    }

    pub fn regular_hover(&self) -> Color {
        rgb(self.tokens.btn_regular_bg_hover)
    }

    pub fn regular_active(&self) -> Color {
        rgb(self.tokens.btn_regular_bg_active)
    }

    pub fn plain_hover(&self) -> Color {
        rgb(self.tokens.btn_plain_bg_hover)
    }

    pub fn plain_active(&self) -> Color {
        rgb(self.tokens.btn_plain_bg_active)
    }

    pub fn card_hover(&self) -> Color {
        rgb(self.tokens.btn_card_bg_hover)
    }

    pub fn card_active(&self) -> Color {
        rgb(self.tokens.btn_card_bg_active)
    }

    // --- tints --------------------------------------------------------------

    /// The accent wash used by the "已完成" card and the update hint.
    ///
    /// Flattened rather than alpha-blended, so it stays correct when it lands
    /// on top of another translucent surface.
    pub fn accent_tint(&self, ratio: f32, backdrop: Rgb) -> Color {
        rgb(self.tokens.flatten_primary(ratio, backdrop))
    }

    pub fn on_card(&self, ratio: f32) -> Color {
        self.accent_tint(ratio, self.tokens.card_bg)
    }

    pub fn on_page(&self, ratio: f32) -> Color {
        self.accent_tint(ratio, self.tokens.page_bg)
    }

    pub fn caution_tint(&self, ratio: f32, backdrop: Rgb) -> Color {
        rgb(backdrop.mix(self.tokens.caution, ratio))
    }

    pub fn success_tint(&self, ratio: f32) -> Color {
        rgb(self.tokens.page_bg.mix(self.tokens.success, ratio))
    }

    /// The translucent accent, for outlines that really should blend.
    pub fn primary_alpha(&self, ratio: f32) -> Color {
        rgba(self.tokens.primary_alpha(ratio))
    }

    /// The accent's own foreground at a given alpha.
    ///
    /// The one place this is needed is the notice's dot when it lands on a
    /// *chosen* navigation tile: that tile is filled with the accent, so an
    /// accent dot on it would be a dot the colour of the thing it sits on. Every
    /// other surface takes [`Skin::primary_alpha`]. See `app::mark_dot`.
    pub fn on_primary_alpha(&self, ratio: f32) -> Color {
        Color {
            a: ratio,
            ..self.on_primary()
        }
    }

    // --- fonts --------------------------------------------------------------

    pub fn ui_font(&self) -> Font {
        Font::with_name(UI_FONT)
    }

    pub fn mono_font(&self) -> Font {
        Font::with_name(MONO_FONT)
    }

    /// The face for a run that would like a fixed pitch, given the run.
    ///
    /// `Consolas` has no CJK at all — 2 488 code points, every one of them
    /// Latin or punctuation — and asking for a family cosmic-text *did* resolve
    /// means the fallback chain never gets consulted for the glyphs it is
    /// missing. So the Chinese directory inside `D:\输出\…` reached the screen
    /// as a row of `.notdef` boxes while the ASCII around it was drawn
    /// perfectly.
    ///
    /// A run that is pure ASCII still wants the fixed pitch, because lining up
    /// an error code or a column of hex is the whole reason the chip is
    /// monospaced in the first place. So the face is chosen per label: fixed
    /// pitch while the label allows it, the interface face as soon as it does
    /// not. `is_ascii` is the right test rather than a scan for CJK because
    /// what matters is whether the face can draw the run, and `Consolas`
    /// covers ASCII and little else.
    pub fn mono_or_ui(&self, label: &str) -> Font {
        if label.is_ascii() {
            self.mono_font()
        } else {
            self.ui_font()
        }
    }

    // --- iced's own theme ---------------------------------------------------

    /// The theme handed to iced itself.
    ///
    /// Custom widgets style themselves from the token table, so this only has
    /// to cover what iced paints on its own: the window background, focus rings
    /// and the internal widgets we do not override.
    pub fn iced_theme(&self) -> Theme {
        Theme::custom(
            "PanDa PE".to_owned(),
            Palette {
                background: self.page(),
                text: self.text(),
                primary: self.primary(),
                success: self.success(),
                danger: self.caution(),
            },
        )
    }
}
