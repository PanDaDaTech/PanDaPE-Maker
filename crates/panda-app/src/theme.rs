//! The CPUI-side view of the design tokens.
//!
//! Nothing here invents a colour. Every value comes from
//! [`panda_core::tokens::Tokens`], which computes the sRGB triplets from the
//! accent hue at run time — so moving the hue slider recolours the whole window
//! exactly the way the web theme does, including in dark mode.

use cpui::{Color, FontSet, FontSpec, FontWeight, FontWeights, Theme};
use panda_core::color::{Rgb, Rgba};
use panda_core::model::ThemeMode;
use panda_core::tokens::{MAX_CORNER_SCALE, RADIUS_LARGE, Tokens};

/// The bytes of the interface typeface, compiled into the executable so the
/// interface looks the same on Windows 7 and Windows 11 whatever fonts the user
/// happens to have installed.
///
/// The file's `OS/2.usWeightClass` is `400`; CPUI derives bolder weights from
/// this face for semibold runs rather than substituting a system CJK font.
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

/// A token table plus the corner-radius scale, which is the only piece of
/// appearance that is not a colour.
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

    /// Applies the user's corner-radius preference to a base radius.
    pub fn radius(&self, base: f32) -> f32 {
        base * self.corner
    }

    /// Ethereal's card radius (`1rem` at the default corner scale).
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

    pub fn plain_hover(&self) -> Color {
        rgb(self.tokens.btn_plain_bg_hover)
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


    pub fn caution_tint(&self, ratio: f32) -> Color {
        let base = if self.is_dark() {
            self.tokens.card_bg
        } else {
            self.tokens.page_bg
        };
        rgb(base.mix(self.tokens.caution, ratio))
    }

    pub fn success_tint(&self, ratio: f32) -> Color {
        rgb(self.tokens.card_bg.mix(self.tokens.success, ratio))
    }

    pub fn primary_alpha(&self, ratio: f32) -> Color {
        rgba(self.tokens.primary_alpha(ratio))
    }

    /// Maps the Ethereal token table onto CPUI's own theme so built-in controls
    /// (switch, segmented control, select, slider, dialog chrome, toasts) wear
    /// the same accent and surfaces as the hand-built rows around them.
    pub fn cpui_theme(&self, animate: bool) -> Theme {
        let mut theme = if self.is_dark() {
            Theme::dark()
        } else {
            Theme::light()
        };

        let black = Rgb::new(0, 0, 0);
        let hover_darken = self.tokens.caution.mix(black, 0.10);
        let active_darken = self.tokens.caution.mix(black, 0.18);
        let accent_hover = self.tokens.primary.mix(
            black,
            if self.is_dark() { 0.0 } else { 0.06 },
        );

        theme.background = self.page();
        theme.surface = self.card();
        theme.foreground = self.text();
        theme.muted = self.regular();
        theme.muted_foreground = self.t60();
        theme.border = self.divider();
        theme.border_strong = self.primary_alpha(0.30);
        theme.accent = self.primary();
        theme.accent_hover = if self.is_dark() {
            rgb(self.tokens.primary.mix(Rgb::new(255, 255, 255), 0.10))
        } else {
            rgb(accent_hover)
        };
        theme.accent_active = rgb(self.tokens.primary.mix(black, 0.14));
        theme.accent_foreground = self.on_primary();
        theme.switch_thumb_off = Color::hex(0xFFFFFF);
        theme.secondary = self.regular();
        theme.secondary_foreground = self.content();
        theme.danger = self.caution();
        theme.danger_hover = rgb(hover_darken);
        theme.danger_active = rgb(active_darken);
        theme.danger_foreground = Color::hex(0xFFFFFF);
        theme.success = self.success();
        theme.success_foreground = Color::hex(0xFFFFFF);
        theme.warning = self.caution();
        theme.warning_foreground = Color::hex(0xFFFFFF);
        theme.ring = self.primary_alpha(0.40);
        theme.shadow = rgba(Rgba::new(0, 0, 0, 0.14));
        theme.scrim = rgba(Rgba::new(0, 0, 0, 0.32));
        theme.tooltip = self.card();
        theme.tooltip_foreground = self.text();
        theme.selection = self.on_card(0.22);

        theme.font_size = 14.0;
        theme.font_size_sm = 12.0;
        theme.font_size_heading = 16.0;
        theme.font_size_title = 20.0;
        theme.radius_sm = self.radius(6.0);
        theme.radius = self.radius(8.0);
        theme.radius_lg = self.card_radius();
        theme.control_height_sm = 30.0;
        theme.control_height = 36.0;
        theme.control_height_lg = 42.0;
        theme.row_height = 44.0;
        theme.spacing = 8.0;
        if !animate {
            theme.motion = 0.0;
        }

        theme
    }

    /// The font configuration passed to `Options::fonts`.
    pub fn font_set() -> FontSet {
        let mut fonts = FontSet::default();
        fonts.ui = vec![FontSpec::Bytes(INTERFACE_FONT)];
        fonts.mono = vec![FontSpec::Name("Consolas".to_string())];
        fonts.weights = FontWeights::uniform(FontWeight::NORMAL);
        fonts.cjk_language = Some("zh-CN".to_string());
        fonts
    }
}
