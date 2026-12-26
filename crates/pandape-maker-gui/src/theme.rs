//! The CPUI-side view of the design tokens.
//!
//! Every token comes from [`pandape_maker_core::tokens::Tokens`], which computes the
//! sRGB triplets from the accent hue at run time — the same table the finalized
//! Iced interface used.

use cpui::{Color, FontSet, FontSpec, FontWeight, FontWeights, Theme};
use pandape_maker_core::color::{Rgb, Rgba};
use pandape_maker_core::model::ThemeMode;
use pandape_maker_core::tokens::{MAX_CORNER_SCALE, RADIUS_LARGE, Tokens};

/// Embedded interface typeface (MiSans), subset to program-used characters
/// (~192 KiB instead of ~7.7 MiB). Identical on Win7 and Win11.
///
/// After adding UI strings, run `python scripts/subset_font.py` to rebuild the
/// subset from the full font (see the script docstring for `--source`).
pub const INTERFACE_FONT: &[u8] = include_bytes!("../assets/MiSans-Medium.ttf");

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

/// Darkens an RGB colour by `amount` (same curve as the old `style::deep`).
pub fn deepen(color: Color, amount: f32) -> Color {
    Color {
        r: color.r * (1.0 - amount),
        g: color.g * (1.0 - amount),
        b: color.b * (1.0 - amount),
        a: color.a,
    }
}

/// Linear interpolation between two colours.
pub fn mix_color(from: Color, to: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skin {
    tokens: Tokens,
    corner: f32,
}

impl Skin {
    pub fn new(mode: ThemeMode, hue: f32, corner_scale: f32) -> Self {
        Self {
            tokens: Tokens::with_hue(mode, hue),
            corner: corner_scale.clamp(0.0, MAX_CORNER_SCALE),
        }
    }

    pub fn is_dark(&self) -> bool {
        self.tokens.is_dark()
    }

    pub fn radius(&self, base: f32) -> f32 {
        base * self.corner
    }

    pub fn card_radius(&self) -> f32 {
        self.radius(RADIUS_LARGE)
    }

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

    pub fn divider(&self) -> Color {
        rgba(self.tokens.line_divider)
    }

    pub fn caution(&self) -> Color {
        rgb(self.tokens.caution)
    }

    pub fn success(&self) -> Color {
        rgb(self.tokens.success)
    }

    pub fn regular(&self) -> Color {
        rgb(self.tokens.btn_regular_bg)
    }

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

    pub fn card_hover(&self) -> Color {
        rgb(self.tokens.btn_card_bg_hover)
    }

    pub fn card_active(&self) -> Color {
        rgb(self.tokens.btn_card_bg_active)
    }

    pub fn primary_at(&self, hue: f32) -> Color {
        let mode = if self.is_dark() {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        rgb(Tokens::with_hue(mode, hue).primary)
    }

    pub fn on_card(&self, ratio: f32) -> Color {
        rgb(self.tokens.flatten_primary(ratio, self.tokens.card_bg))
    }

    pub fn on_page(&self, ratio: f32) -> Color {
        rgb(self.tokens.flatten_primary(ratio, self.tokens.page_bg))
    }

    pub fn caution_tint(&self, ratio: f32) -> Color {
        rgb(self.tokens.card_bg.mix(self.tokens.caution, ratio))
    }

    pub fn success_tint(&self, ratio: f32) -> Color {
        rgb(self.tokens.card_bg.mix(self.tokens.success, ratio))
    }

    pub fn primary_alpha(&self, ratio: f32) -> Color {
        rgba(self.tokens.primary_alpha(ratio))
    }

    /// Maps the Ethereal tokens onto CPUI's built-in controls.
    ///
    /// Built-in widget transitions run over 0.06s (instead of CPUI's slower
    /// defaults) so switches, sliders and dropdowns feel immediate. Shell
    /// animations use `crate::motion::Ease` and are not scaled by this.
    pub fn cpui_theme(&self, animate: bool) -> Theme {
        let mut theme = if self.is_dark() {
            Theme::dark()
        } else {
            Theme::light()
        };

        let black = Rgb::new(0, 0, 0);
        let accent_hover = rgb(self.tokens.primary.mix(black, if self.is_dark() { 0.0 } else { 0.07 }));

        theme.background = self.page();
        theme.surface = self.card();
        theme.foreground = self.t90();
        theme.muted = self.regular();
        theme.muted_foreground = self.t60();
        theme.border = self.primary_alpha(0.18);
        theme.border_strong = self.primary_alpha(0.45);
        theme.accent = self.primary();
        theme.accent_hover = accent_hover;
        theme.accent_active = deepen(self.primary(), 0.15);
        theme.accent_foreground = self.on_primary();
        theme.switch_thumb_off = Color::hex(0xFFFFFF);
        theme.secondary = self.regular();
        theme.secondary_foreground = self.content();
        theme.danger = self.caution();
        theme.danger_hover = deepen(self.caution(), 0.07);
        theme.danger_active = deepen(self.caution(), 0.15);
        theme.danger_foreground = Color::hex(0xFFFFFF);
        theme.success = self.success();
        theme.success_foreground = Color::hex(0xFFFFFF);
        theme.warning = self.caution();
        theme.warning_foreground = Color::hex(0xFFFFFF);
        theme.ring = self.primary_alpha(0.40);
        theme.shadow = rgba(Rgba::new(0, 0, 0, 0.10));
        theme.scrim = Color::hex(0x000000).alpha(if self.is_dark() { 0.45 } else { 0.18 });
        theme.tooltip = self.card();
        theme.tooltip_foreground = self.text();
        theme.selection = self.primary_alpha(0.28);

        theme.font_size = 14.0;
        theme.font_size_sm = 12.0;
        theme.font_size_heading = 18.0;
        theme.font_size_title = 20.0;
        theme.radius_sm = self.radius(8.0);
        theme.radius = self.radius(12.0);
        theme.radius_lg = self.card_radius();
        theme.control_height_sm = 32.0;
        theme.control_height = 38.0;
        theme.control_height_lg = 40.0;
        theme.row_height = 44.0;
        theme.spacing = 8.0;
        theme.motion = if animate { 0.06 } else { 0.0 };

        theme
    }

    pub fn font_set() -> FontSet {
        let mut fonts = FontSet::default();
        fonts.ui = vec![FontSpec::Bytes(INTERFACE_FONT)];
        fonts.mono = vec![FontSpec::Name("Consolas".to_string())];
        fonts.weights = FontWeights::uniform(FontWeight::NORMAL);
        fonts.cjk_language = Some("zh-CN".to_string());
        fonts
    }
}
