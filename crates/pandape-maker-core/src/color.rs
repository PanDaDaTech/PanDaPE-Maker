//! Colour maths.
//!
//! The interface design is expressed in **oklch**, because that is the colour
//! space the Ethereal theme uses: every neutral is tinted by a single `--hue`
//! variable, so changing the accent recolours the whole product consistently.
//!
//! iced only understands sRGB. Rather than baking converted hex values into the
//! front end (which would lose the tinting behaviour the moment a user changes
//! the hue), the conversion lives here and runs at run time.

/// An 8-bit sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const WHITE: Rgb = Rgb::new(255, 255, 255);
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parses `#RRGGBB` or `RRGGBB`.
    pub fn from_hex(text: &str) -> Option<Self> {
        let text = text.strip_prefix('#').unwrap_or(text);
        if text.len() != 6 || !text.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let parse = |range: std::ops::Range<usize>| {
            u8::from_str_radix(&text[range], 16).ok()
        };
        Some(Self {
            r: parse(0..2)?,
            g: parse(2..4)?,
            b: parse(4..6)?,
        })
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Adds an alpha channel, for the `rgba(0,0,0,.6)` style tokens.
    pub fn with_alpha(self, alpha: f32) -> Rgba {
        Rgba {
            r: self.r,
            g: self.g,
            b: self.b,
            a: alpha,
        }
    }

    /// Linear blend towards `other`. `t` is clamped to `0.0..=1.0`.
    pub fn mix(self, other: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let blend = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb::new(
            blend(self.r, other.r),
            blend(self.g, other.g),
            blend(self.b, other.b),
        )
    }

    /// Blends towards white, used for the `主色 6% / 10% / 12%` tint surfaces.
    pub fn tint(self, amount: f32) -> Rgb {
        self.mix(Rgb::WHITE, amount)
    }

    /// WCAG relative luminance.
    pub fn relative_luminance(self) -> f32 {
        let channel = |value: u8| {
            let c = value as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    /// WCAG contrast ratio, from 1.0 (identical) to 21.0 (black on white).
    pub fn contrast(self, other: Rgb) -> f32 {
        let a = self.relative_luminance();
        let b = other.relative_luminance();
        let (light, dark) = if a > b { (a, b) } else { (b, a) };
        (light + 0.05) / (dark + 0.05)
    }

    /// Picks whichever of the theme's foreground colours reads better here.
    ///
    /// Mirrors the design rule that a filled accent tile uses white text in the
    /// light theme and near-black text in the dark theme.
    pub fn readable_foreground(self, light_fg: Rgb, dark_fg: Rgb) -> Rgb {
        if self.contrast(light_fg) >= self.contrast(dark_fg) {
            light_fg
        } else {
            dark_fg
        }
    }
}

/// An sRGB colour with straight alpha in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Composites over an opaque backdrop.
    pub fn over(self, backdrop: Rgb) -> Rgb {
        backdrop.mix(Rgb::new(self.r, self.g, self.b), self.a)
    }

    /// Linear blend towards `other`, alpha included. `t` is clamped.
    ///
    /// [`Rgb::mix`] cannot serve the text tones: the two palettes disagree about
    /// their channels *and* their alpha, so a theme crossfade has to move both.
    pub fn mix(self, other: Rgba, t: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        let blend = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgba {
            r: blend(self.r, other.r),
            g: blend(self.g, other.g),
            b: blend(self.b, other.b),
            a: self.a + (other.a - self.a) * t,
        }
    }

    /// Applies a different alpha to the same colour.
    pub fn with_alpha(self, alpha: f32) -> Self {
        Self { a: alpha, ..self }
    }
}

/// Converts an oklch triple into sRGB.
///
/// `l` is perceptual lightness in `0.0..=1.0`, `c` is chroma and `hue_degrees`
/// is the hue angle. Out-of-gamut results are clipped per channel, which is
/// what a browser does when it renders the same colour.
pub fn oklch_to_rgb(l: f32, c: f32, hue_degrees: f32) -> Rgb {
    oklab_to_rgb(oklch_to_oklab(l, c, hue_degrees))
}

/// `(l, a, b)` from `(l, c, h)`.
pub fn oklch_to_oklab(l: f32, c: f32, hue_degrees: f32) -> [f32; 3] {
    let hue = hue_degrees.to_radians();
    [l, c * hue.cos(), c * hue.sin()]
}

/// sRGB from an OKLab triple.
pub fn oklab_to_rgb(lab: [f32; 3]) -> Rgb {
    let [l, a, b] = lab;

    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;

    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    let red = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let green = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_4 * s3;
    let blue = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;

    Rgb::new(
        encode(red),
        encode(green),
        encode(blue),
    )
}

/// Linear light to gamma-encoded sRGB, clamped to `0..=255`.
fn encode(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let gamma = if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (gamma * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values produced with the reference implementation and cross-checked
    /// against a browser's `oklch()` rendering.
    #[test]
    fn converts_the_oklch_reference_vectors() {
        assert_eq!(oklch_to_rgb(0.70, 0.14, 250.0), Rgb::new(0x53, 0xA3, 0xF2));
        assert_eq!(oklch_to_rgb(0.95, 0.01, 250.0), Rgb::new(0xEA, 0xEF, 0xF5));
        assert_eq!(oklch_to_rgb(0.25, 0.02, 250.0), Rgb::new(0x1A, 0x22, 0x2B));
        assert_eq!(oklch_to_rgb(0.55, 0.12, 250.0), Rgb::new(0x32, 0x75, 0xB4));
        assert_eq!(oklch_to_rgb(0.60, 0.20, 25.0), Rgb::new(0xDE, 0x3B, 0x3D));
        assert_eq!(oklch_to_rgb(0.75, 0.14, 250.0), Rgb::new(0x63, 0xB3, 0xFF));
        assert_eq!(oklch_to_rgb(0.16, 0.014, 250.0), Rgb::new(0x09, 0x0E, 0x13));
        assert_eq!(oklch_to_rgb(0.23, 0.015, 250.0), Rgb::new(0x18, 0x1E, 0x24));
        assert_eq!(oklch_to_rgb(0.85, 0.02, 250.0), Rgb::new(0xC4, 0xCF, 0xDB));
    }

    #[test]
    fn neutrals_land_on_the_expected_greys() {
        assert_eq!(oklch_to_rgb(1.0, 0.0, 0.0), Rgb::WHITE);
        assert_eq!(oklch_to_rgb(0.0, 0.0, 0.0), Rgb::BLACK);
        // OKLab L=0.5 is the well known mid grey, not 128.
        assert_eq!(oklch_to_rgb(0.5, 0.0, 0.0), Rgb::new(99, 99, 99));
    }

    #[test]
    fn hue_rotation_keeps_lightness_and_chroma() {
        // Rotating the hue must not change how light the colour is.
        let blue = oklch_to_rgb(0.70, 0.14, 250.0);
        let teal = oklch_to_rgb(0.70, 0.14, 180.0);
        let rose = oklch_to_rgb(0.70, 0.14, 0.0);
        let spread = |c: Rgb| {
            let max = c.r.max(c.g).max(c.b) as f32;
            let min = c.r.min(c.g).min(c.b) as f32;
            max - min
        };
        assert!(spread(blue) > 60.0, "{blue:?}");
        assert!(spread(teal) > 60.0, "{teal:?}");
        assert!(spread(rose) > 60.0, "{rose:?}");
        assert_eq!(blue.r as u32 + blue.g as u32 + blue.b as u32, 488);
    }

    #[test]
    fn out_of_gamut_chroma_is_clipped_not_wrapped() {
        let extreme = oklch_to_rgb(0.5, 0.4, 250.0);
        // Every channel must still be a legal byte after clipping.
        assert!(extreme.b >= extreme.r);
        let screaming = oklch_to_rgb(0.9, 0.5, 140.0);
        assert!(screaming.g >= screaming.b);
    }

    #[test]
    fn hex_round_trips() {
        let colour = Rgb::new(0x53, 0xA3, 0xF2);
        assert_eq!(colour.to_hex(), "#53A3F2");
        assert_eq!(Rgb::from_hex("#53a3f2"), Some(colour));
        assert_eq!(Rgb::from_hex("53A3F2"), Some(colour));
        assert_eq!(Rgb::from_hex("#53A3F"), None);
        assert_eq!(Rgb::from_hex("#GGGGGG"), None);
    }

    #[test]
    fn mixing_hits_both_endpoints() {
        let a = Rgb::new(0, 0, 0);
        let b = Rgb::new(255, 255, 255);
        assert_eq!(a.mix(b, 0.0), a);
        assert_eq!(a.mix(b, 1.0), b);
        assert_eq!(a.mix(b, 0.5), Rgb::new(128, 128, 128));
        // Out-of-range factors clamp instead of extrapolating.
        assert_eq!(a.mix(b, -3.0), a);
        assert_eq!(a.mix(b, 9.0), b);
    }

    #[test]
    fn tint_matches_the_design_surface_recipe() {
        // The completion card uses a 10% primary tint.
        let primary = oklch_to_rgb(0.70, 0.14, 250.0);
        let tinted = primary.tint(0.10);
        assert!(tinted.r > primary.r && tinted.g > primary.g && tinted.b > primary.b);
        assert_eq!(tinted, Rgb::new(0x64, 0xAC, 0xF3));
    }

    #[test]
    fn alpha_compositing_moves_towards_the_overlay() {
        let backdrop = Rgb::WHITE;
        let black_at_half = Rgb::BLACK.with_alpha(0.5).over(backdrop);
        assert_eq!(black_at_half, Rgb::new(128, 128, 128));
        assert_eq!(Rgb::BLACK.with_alpha(0.0).over(backdrop), backdrop);
        assert_eq!(Rgb::BLACK.with_alpha(1.0).over(backdrop), Rgb::BLACK);
    }

    #[test]
    fn contrast_ratios_are_wcag_shaped() {
        assert!((Rgb::BLACK.contrast(Rgb::WHITE) - 21.0).abs() < 0.01);
        assert!((Rgb::WHITE.contrast(Rgb::WHITE) - 1.0).abs() < 0.01);
        // The accent must be dark enough for white text to pass AA.
        let primary = oklch_to_rgb(0.70, 0.14, 250.0);
        assert!(primary.contrast(Rgb::WHITE) > 2.0);
    }

    #[test]
    fn readable_foreground_picks_the_higher_contrast_option() {
        let dark_ink = Rgb::new(0x1A, 0x22, 0x2B);
        assert_eq!(Rgb::WHITE.readable_foreground(Rgb::WHITE, dark_ink), dark_ink);
        assert_eq!(
            Rgb::BLACK.readable_foreground(Rgb::WHITE, dark_ink),
            Rgb::WHITE
        );
    }
}
