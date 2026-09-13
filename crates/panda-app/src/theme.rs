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
/// "Microsoft YaHei" ships with every Windows from Vista onwards — including
/// Windows 7, which does not have the "Microsoft YaHei UI" variant — so one
/// name covers the whole supported range and the Chinese text never falls back
/// to a bitmap face.
pub const UI_FONT: &str = "Microsoft YaHei";

/// Used for error codes, checksums and the log tail, where digits must line up.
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
            corner: corner_scale.clamp(0.0, 2.0),
        }
    }

    pub fn tokens(&self) -> &Tokens {
        &self.tokens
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

    pub fn line(&self) -> Color {
        rgba(self.tokens.line_color)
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

    // --- fonts --------------------------------------------------------------

    pub fn ui_font(&self) -> Font {
        Font::with_name(UI_FONT)
    }

    pub fn mono_font(&self) -> Font {
        Font::with_name(MONO_FONT)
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
