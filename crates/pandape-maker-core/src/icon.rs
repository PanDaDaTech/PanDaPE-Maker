//! Painting the icon a prepared volume and a built image carry at their root.
//!
//! Every volume PanDa PE writes gets an `Autorun.ico` at its root — the picture
//! Explorer shows beside the drive — and it is the brand mark in the accent the
//! user picked, so it has to be painted while the job runs rather than shipped
//! as one fixed file.
//!
//! ## Why the geometry is written out a second time
//!
//! The front end draws the mark as an inline SVG (`pandape-maker-gui/src/icons.rs`) and
//! that stays the single description the *screen* uses. This module cannot share
//! it: `pandape-maker-core` has no dependencies and no rasteriser, and adding one would
//! put `resvg` on the engine's list. So the same shapes are restated here in the
//! arithmetic a rasteriser can evaluate — circles, a rectangle, ellipses, a
//! polygon and one stroked polyline. The numbers are copied from that SVG
//! verbatim, with its `translate(.8 1.2)` already folded in, and
//! [`tests::the_two_halves_of_the_face_are_mirror_images`] guards the ones that
//! are easy to mistype.
//!
//! ## Light mode, always
//!
//! The icon lands on a drive that will be plugged into machines running whatever
//! theme they like, and a file cannot repaint itself when the desktop changes —
//! so it is baked in the light appearance, which is the one the tile was drawn
//! against. [`IconTint::for_hue`] is the only place that decides this, and
//! [`tests::the_icon_is_the_light_appearance_of_the_hue`] pins it.

use crate::color::Rgb;
use crate::model::ThemeMode;
use crate::tokens::{Tokens, DEFAULT_HUE};

/// The file name both a prepared volume and an image root carry.
pub const AUTORUN: &str = "Autorun.ico";

// --- the tint ---------------------------------------------------------------

/// The two colours the mark is painted with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconTint {
    /// The rounded square the mark sits on.
    pub tile: Rgb,
    /// The mark itself: ears, face and the dots of the eyes.
    pub ink: Rgb,
}

impl IconTint {
    /// The light appearance of `hue`, which is what gets baked in.
    pub fn for_hue(hue: f32) -> Self {
        let tokens = Tokens::with_hue(ThemeMode::Light, hue);
        Self {
            tile: tokens.primary,
            ink: tokens.on_primary(),
        }
    }
}

impl Default for IconTint {
    /// The accent the product ships with, in its light appearance.
    fn default() -> Self {
        Self::for_hue(DEFAULT_HUE)
    }
}

// --- geometry ---------------------------------------------------------------

/// The grid the mark is described on, in the units the SVG uses.
const SIDE: f32 = 24.0;

/// The mark's own bounding box on the grid, straight off the SVG: the ears are
/// the widest thing in the drawing (`6.68 ± 2.7` and `18.92 ± 2.7` once the
/// SVG's `translate(.8 1.2)` is folded in) and the face the tallest (`4.98` to
/// `20.85`). Nothing but the mark may be measured against it — it is what the
/// scale is applied about.
const MARK_BOX: (f32, f32, f32, f32) = (3.98, 4.98, 21.62, 20.85);

/// Where the mark's box is pinned on the tile: half a unit right of the grid's
/// centre, which is why the mark cannot simply be drawn where the SVG draws it.
const MARK_CENTRE: (f32, f32) = (
    (MARK_BOX.0 + MARK_BOX.2) / 2.0,
    (MARK_BOX.1 + MARK_BOX.3) / 2.0,
);

/// How much of the tile the mark's icon box takes up.
///
/// The design fixes the brand lock-up as a `26px` tile holding a `17px` icon
/// (§2.12, 用法 A), and the icon box here is the same `24`-unit grid the SVG is
/// plotted on — so the box is drawn at `17/26` of the tile, which is exactly
/// this number. The mark's own box is smaller again than its icon box (the SVG
/// leaves a border), so the ears end up spanning `48%` of the tile: the same
/// generous margin the mockup shows, and what keeps them off the rounded
/// corners at 16px.
const MARK_SCALE: f32 = 17.0 / 26.0;

/// The tile's corner radius, as `8px` on the design's `26px` tile.
const TILE_RADIUS: f32 = 8.0 / 26.0 * SIDE;

/// A point on the grid.
type Point = (f32, f32);

/// The nose: a rounded triangle, taken as its six corners. The arcs that round
/// it bulge by less than a tenth of a unit, which is under a pixel even at
/// 256px, so the polygon is the cartoon and not an approximation of it.
const NOSE: &[Point] = &[
    (12.12, 14.22),
    (13.48, 14.22),
    (13.584, 14.448),
    (12.996, 15.132),
    (12.604, 15.132),
    (12.016, 14.448),
];

/// The mouth: the `w` of the SVG's stroked polyline, round caps and joins.
const MOUTH: &[Point] = &[
    (10.55, 16.85),
    (11.50, 17.70),
    (12.80, 16.60),
    (14.10, 17.70),
    (15.05, 16.85),
];

/// Which colour slot a shape paints.
#[derive(Clone, Copy)]
enum Slot {
    /// Painted in the accent's foreground — the mark's own colour.
    Ink,
    /// Painted in the tile's colour, which is how the SVG "cuts out" the eye
    /// patches, the nose and the mouth. Painting a hole rather than using an
    /// even-odd fill is what lets the *stroked* mouth be a hole too.
    Tile,
}

/// One shape of the mark.
#[derive(Clone, Copy)]
enum Shape {
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
    },
    /// The straight middle of the face, which is what turns the two circles
    /// below it into the stadium the SVG draws with one path.
    Rect {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    },
    /// An ellipse turned by `degrees` about its own centre — both the patches
    /// and the pupils are tilted so their tops lean towards the middle of the
    /// face.
    Ellipse {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        degrees: f32,
    },
    Polygon(&'static [Point]),
    /// A stroked polyline: every segment becomes a capsule, and the round caps
    /// are what the distance-to-segment test already gives at the ends.
    Stroked {
        points: &'static [Point],
        width: f32,
    },
}

/// The mark, in the order the SVG paints it.
///
/// The order matters: the patches are holes in the face, the pupils are then
/// drawn back on top of them, and the nose and mouth are holes again. A shape
/// reached later therefore wins.
const MARKS: [(Slot, Shape); 11] = [
    // Ears.
    (
        Slot::Ink,
        Shape::Circle {
            cx: 6.68,
            cy: 7.68,
            r: 2.7,
        },
    ),
    (
        Slot::Ink,
        Shape::Circle {
            cx: 18.92,
            cy: 7.68,
            r: 2.7,
        },
    ),
    // Face: a rectangle with a circle at each end.
    (
        Slot::Ink,
        Shape::Rect {
            x0: 11.35,
            y0: 6.45,
            x1: 14.15,
            y1: 20.85,
        },
    ),
    (
        Slot::Ink,
        Shape::Circle {
            cx: 14.15,
            cy: 13.65,
            r: 7.2,
        },
    ),
    (
        Slot::Ink,
        Shape::Circle {
            cx: 11.35,
            cy: 13.65,
            r: 7.2,
        },
    ),
    // Eye patches, cut out of the face.
    (
        Slot::Tile,
        Shape::Ellipse {
            cx: 9.26,
            cy: 12.67,
            rx: 2.05,
            ry: 2.25,
            degrees: 16.0,
        },
    ),
    (
        Slot::Tile,
        Shape::Ellipse {
            cx: 16.34,
            cy: 12.67,
            rx: 2.05,
            ry: 2.25,
            degrees: -16.0,
        },
    ),
    // Pupils, back on top of the patches.
    (
        Slot::Ink,
        Shape::Ellipse {
            cx: 10.17,
            cy: 12.65,
            rx: 0.66,
            ry: 0.92,
            degrees: 16.0,
        },
    ),
    (
        Slot::Ink,
        Shape::Ellipse {
            cx: 15.43,
            cy: 12.65,
            rx: 0.66,
            ry: 0.92,
            degrees: -16.0,
        },
    ),
    (Slot::Tile, Shape::Polygon(NOSE)),
    (
        Slot::Tile,
        Shape::Stroked {
            points: MOUTH,
            width: 0.6,
        },
    ),
];

impl Shape {
    /// Whether `(x, y)` — a point on the grid — is inside this shape.
    fn contains(&self, x: f32, y: f32) -> bool {
        match *self {
            Shape::Circle { cx, cy, r } => {
                let dx = x - cx;
                let dy = y - cy;
                dx * dx + dy * dy <= r * r
            }
            Shape::Rect { x0, y0, x1, y1 } => x >= x0 && x <= x1 && y >= y0 && y <= y1,
            Shape::Ellipse {
                cx,
                cy,
                rx,
                ry,
                degrees,
            } => {
                // The inverse of the SVG's rotation: bring the point back into
                // the ellipse's own frame and test it as an axis-aligned one.
                let (sin, cos) = degrees.to_radians().sin_cos();
                let dx = x - cx;
                let dy = y - cy;
                let u = dx * cos + dy * sin;
                let v = -dx * sin + dy * cos;
                (u / rx) * (u / rx) + (v / ry) * (v / ry) <= 1.0
            }
            Shape::Polygon(points) => {
                // Even-odd crossing count, which is all a hexagon needs.
                let mut inside = false;
                let mut j = points.len() - 1;
                for i in 0..points.len() {
                    let (xi, yi) = points[i];
                    let (xj, yj) = points[j];
                    if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                        inside = !inside;
                    }
                    j = i;
                }
                inside
            }
            Shape::Stroked { points, width } => {
                let reach = width * 0.5;
                points
                    .windows(2)
                    .any(|segment| distance_to_segment(x, y, segment[0], segment[1]) <= reach)
            }
        }
    }
}

/// Distance from `(x, y)` to the segment `a`–`b`, caps included.
fn distance_to_segment(x: f32, y: f32, a: Point, b: Point) -> f32 {
    let (ax, ay) = a;
    let (bx, by) = b;
    let dx = bx - ax;
    let dy = by - ay;
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let px = ax + dx * t;
    let py = ay + dy * t;
    ((x - px) * (x - px) + (y - py) * (y - py)).sqrt()
}

// --- painting ---------------------------------------------------------------

/// How many samples each pixel takes along each axis.
///
/// The drawing is all curves and one 0.6-unit stroke; at 16px a single sample
/// per pixel turns the mouth into a dotted line, so coverage is measured rather
/// than guessed.
const SUBSAMPLES: u32 = 4;

/// The sizes Windows asks an application icon for, smallest first.
///
/// 256 is what Explorer's extra-large view and the Alt-Tab switcher want, and
/// 16 is the tree view; the rest are the steps in between that the shell picks
/// from when it scales. Every one is drawn, not scaled from another, because a
/// scaled 16 is mush.
const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// The icon for `tint`, as a complete `.ico` file.
pub fn ico(tint: IconTint) -> Vec<u8> {
    let images: Vec<Vec<u8>> = SIZES.iter().map(|&size| paint(size, tint)).collect();

    let mut out: Vec<u8> = Vec::new();
    // ICONDIR.
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());

    // The directory, so the shell can find each size without reading them all.
    let mut offset = 6 + 16 * SIZES.len();
    for (size, pixels) in SIZES.iter().zip(&images) {
        let length = image_length(*size, pixels.len());
        // A 256px image is written as 0, which is the only value the byte has.
        let dimension = if *size >= 256 { 0 } else { *size as u8 };
        out.push(dimension);
        out.push(dimension);
        out.push(0); // palette entries, none for a true-colour image
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(length as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += length;
    }

    for (size, pixels) in SIZES.iter().zip(&images) {
        let mask = mask_length(*size);

        // BITMAPINFOHEADER. The height is doubled because the bitmap is stored
        // as the colour image followed by its 1-bit transparency mask.
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(*size as i32).to_le_bytes());
        out.extend_from_slice(&((*size * 2) as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        out.extend_from_slice(&((pixels.len() + mask) as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 16]); // resolution and palette count

        // The colour image, bottom row first, which is the other way up from
        // the order it was painted in.
        let stride = (*size * 4) as usize;
        for row in (0..*size as usize).rev() {
            out.extend_from_slice(&pixels[row * stride..(row + 1) * stride]);
        }

        // The mask: every pixel is opaque because the alpha channel says so, so
        // it stays zero. It cannot be omitted — the format is old enough that
        // some readers still walk into it.
        out.extend(std::iter::repeat(0u8).take(mask));
    }

    out
}

/// The bytes one directory entry covers: its header, its pixels, its mask.
fn image_length(size: u32, painted: usize) -> usize {
    40 + painted + mask_length(size)
}

/// The size of a 1-bit mask, whose rows are padded to four bytes.
///
/// One bit per pixel, each row rounded up to a whole `u32` — the whole of the
/// format's rule for the channel that alpha-capable readers ignore.
fn mask_length(size: u32) -> usize {
    size.div_ceil(32) as usize * 4 * size as usize
}

/// One image, as 32-bit BGRA rows running top to bottom.
fn paint(size: u32, tint: IconTint) -> Vec<u8> {
    let units = SIDE / size as f32;
    let total = (SUBSAMPLES * SUBSAMPLES) as f32;

    let mut out = vec![0u8; (size * size * 4) as usize];

    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);

            for sy in 0..SUBSAMPLES {
                for sx in 0..SUBSAMPLES {
                    let x = (px as f32 + (sx as f32 + 0.5) / SUBSAMPLES as f32) * units;
                    let y = (py as f32 + (sy as f32 + 0.5) / SUBSAMPLES as f32) * units;
                    if let Some(colour) = colour_at(x, y, tint) {
                        r += colour.r as f32;
                        g += colour.g as f32;
                        b += colour.b as f32;
                        a += 1.0;
                    }
                }
            }

            let at = ((py * size + px) * 4) as usize;
            if a > 0.0 {
                // Un-premultiplied, so a half-covered edge pixel keeps the
                // colour it is blending and only loses opacity.
                let channel = |sum: f32| (sum / a).round().clamp(0.0, 255.0) as u8;
                out[at] = channel(b);
                out[at + 1] = channel(g);
                out[at + 2] = channel(r);
                out[at + 3] = (a / total * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    out
}

/// The colour `(x, y)` lands on, or `None` above the tile.
fn colour_at(x: f32, y: f32, tint: IconTint) -> Option<Rgb> {
    if !inside_tile(x, y) {
        return None;
    }

    // The mark's own grid, which is where its coordinates live.
    let (mx, my) = (
        (x - SIDE / 2.0) / MARK_SCALE + MARK_CENTRE.0,
        (y - SIDE / 2.0) / MARK_SCALE + MARK_CENTRE.1,
    );

    let mut colour = tint.tile;
    for (slot, shape) in MARKS {
        if shape.contains(mx, my) {
            colour = match slot {
                Slot::Ink => tint.ink,
                Slot::Tile => tint.tile,
            };
        }
    }
    Some(colour)
}

/// Whether `(x, y)` is inside the rounded square, corners included.
///
/// The tile is the whole image — a `26px` tile in a `26px` box is what the
/// design draws — so the only thing that ever removes coverage is the corner
/// arc. The straight edges sample to full opacity, which is why the mark can be
/// flush with the canvas without the shell seeing a hairline of transparency
/// down its sides.
fn inside_tile(x: f32, y: f32) -> bool {
    if !(0.0..=SIDE).contains(&x) || !(0.0..=SIDE).contains(&y) {
        return false;
    }

    // The nearest point of the rectangle the arcs are centred on: on a straight
    // edge this is the point itself, and in a corner it is the arc's centre.
    let cx = x.clamp(TILE_RADIUS, SIDE - TILE_RADIUS);
    let cy = y.clamp(TILE_RADIUS, SIDE - TILE_RADIUS);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= TILE_RADIUS * TILE_RADIUS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colour of one pixel of a painted image, top-left origin.
    fn pixel(pixels: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * size + x) * 4) as usize;
        [
            pixels[at + 2],
            pixels[at + 1],
            pixels[at],
            pixels[at + 3],
        ]
    }

    /// Whether two grid coordinates are reflections about the middle of the
    /// face. The values are copied from an SVG, so they are compared with a
    /// tolerance rather than exactly.
    fn mirrored(left: f32, right: f32) -> bool {
        ((left + right) / 2.0 - MARK_CENTRE.0).abs() < 0.01
    }

    #[test]
    fn the_icon_is_the_light_appearance_of_the_hue() {
        // The purple the product ships with on a white mark, in the light
        // palette the design describes. The dark palette is a lighter purple
        // under a translucent black mark, and neither may leak into a file that
        // ends up on someone else's machine.
        let tint = IconTint::for_hue(DEFAULT_HUE);
        assert_eq!(tint.tile, Rgb::from_hex("#AC89E8").unwrap());
        assert_eq!(tint.ink, Rgb::WHITE);
        assert_eq!(tint, IconTint::default());

        let dark = Tokens::with_hue(ThemeMode::Dark, DEFAULT_HUE);
        assert_ne!(tint.tile, dark.primary);
        assert_ne!(tint.ink, dark.on_primary());

        // And a different accent really is a different icon.
        assert_ne!(IconTint::for_hue(210.0), tint);
    }

    #[test]
    fn the_two_halves_of_the_face_are_mirror_images() {
        // Every pair of marks is reflected about the middle of the face, so a
        // coordinate typed with one digit wrong shows up here rather than as a
        // lopsided panda nobody looks at twice.
        assert!(mirrored(6.68, 18.92), "the ears");
        assert!(mirrored(9.26, 16.34), "the eye patches");
        assert!(mirrored(10.17, 15.43), "the pupils");
        assert!(mirrored(NOSE[0].0, NOSE[1].0), "the top of the nose");
        assert!(mirrored(MOUTH[0].0, MOUTH[4].0), "the ends of the mouth");

        // The patches and the pupils are the only tilted shapes, in opposite
        // directions; everything else is upright.
        let tilted: Vec<f32> = MARKS
            .iter()
            .filter_map(|(_, shape)| match shape {
                Shape::Ellipse { degrees, .. } => Some(*degrees),
                _ => None,
            })
            .collect();
        assert_eq!(tilted, vec![16.0, -16.0, 16.0, -16.0]);

        // The mouth is a `w`, so its middle point is the one that dips back up.
        assert!(MOUTH[2].1 < MOUTH[1].1 && MOUTH[1].1 == MOUTH[3].1);
    }

    #[test]
    fn the_mark_sits_on_the_middle_of_the_tile() {
        let ink = IconTint {
            tile: Rgb::new(0, 0, 0),
            ink: Rgb::new(255, 255, 255),
        };
        let size = 256;
        let pixels = paint(size, ink);

        // The bounding box of everything painted in the foreground colour is
        // the mark's own box, and it has to be centred: the drawing is not
        // symmetric about the grid, so this fails if the mark is drawn where
        // the SVG draws it.
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (size, 0, size, 0);
        for y in 0..size {
            for x in 0..size {
                if pixel(&pixels, size, x, y) == [255, 255, 255, 255] {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(max_x > min_x && max_y > min_y, "nothing was painted");

        let middle_x = (min_x + max_x) as f32 / 2.0;
        let middle_y = (min_y + max_y) as f32 / 2.0;
        let centre = (size as f32 - 1.0) / 2.0;
        assert!(
            (middle_x - centre).abs() <= 2.0 && (middle_y - centre).abs() <= 2.0,
            "the mark is off-centre at ({middle_x}, {middle_y}) against {centre}"
        );

        // …and the box is the shape the SVG describes: the ears are wider than
        // the face is tall, so the mark is wider than it is tall.
        let width = (max_x - min_x) as f32;
        let height = (max_y - min_y) as f32;
        assert!(
            width > height * 1.05 && width < height * 1.25,
            "unexpected mark box {width}×{height}"
        );
    }

    #[test]
    fn the_mark_is_painted_at_the_size_the_design_asks_for() {
        // The lock-up is a `26px` tile around a `17px` icon (§2.12, 用法 A) and
        // the mark's own box is `17.64` of the icon box's `24` units, so the
        // ears come out spanning 48% of the tile.
        //
        // This is measured off the painted pixels rather than recomputed from
        // the constants, because it is the only check that sees both of them at
        // once: a box that has drifted from the shapes, or a scale that never
        // reached the rasteriser, fails here and nowhere else.
        let ink = IconTint {
            tile: Rgb::new(0, 0, 0),
            ink: Rgb::new(255, 255, 255),
        };
        let size = 512;
        let pixels = paint(size, ink);

        let (mut min_x, mut max_x, mut min_y, mut max_y) = (size, 0, size, 0);
        for y in 0..size {
            for x in 0..size {
                if pixel(&pixels, size, x, y) == [255, 255, 255, 255] {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(max_x > min_x && max_y > min_y, "nothing was painted");

        // Measured in the grid's own units, so the tolerance is the same at any
        // size. A pixel whose sixteen samples are all mark is exactly the mark's
        // colour, so the box can grow by one sample — an eighth of a unit — past
        // the geometry, which is what the slack covers.
        let units = size as f32 / SIDE;
        let measured = (
            (max_x - min_x + 1) as f32 / units,
            (max_y - min_y + 1) as f32 / units,
        );
        let wanted = (
            (MARK_BOX.2 - MARK_BOX.0) * MARK_SCALE,
            (MARK_BOX.3 - MARK_BOX.1) * MARK_SCALE,
        );
        for (got, want, which) in [
            (measured.0, wanted.0, "wide"),
            (measured.1, wanted.1, "tall"),
        ] {
            assert!(
                (got - want).abs() < 0.15,
                "the mark is {got:.2} units {which}, the design asks for {want:.2}"
            );
        }

        // The share of the tile that comes out of it, which is the number the
        // design actually states.
        let share = measured.0 / SIDE;
        assert!(
            (share - 17.64 / 24.0 * 17.0 / 26.0).abs() < 0.01,
            "the ears span {:.0}% of the tile",
            share * 100.0
        );
    }

    #[test]
    fn the_face_is_drawn_in_the_foreground_colour_and_the_tile_behind_it() {
        let tint = IconTint::for_hue(DEFAULT_HUE);
        let size = 256;
        let pixels = paint(size, tint);
        let scale = size as f32 / SIDE;

        // The middle of the face — a little above centre, clear of the mouth —
        // is the mark itself…
        let face = pixel(&pixels, size, (12.0 * scale) as u32, (11.0 * scale) as u32);
        assert_eq!(face[..3], [tint.ink.r, tint.ink.g, tint.ink.b]);
        assert_eq!(face[3], 255);

        // …the flat left edge of the tile is the accent…
        let edge = pixel(&pixels, size, (1.5 * scale) as u32, (12.0 * scale) as u32);
        assert_eq!(edge[..3], [tint.tile.r, tint.tile.g, tint.tile.b]);
        assert_eq!(edge[3], 255);

        // …and the rounded corner is nothing at all.
        for (x, y) in [(0, 0), (size - 1, 0), (0, size - 1), (size - 1, size - 1)] {
            assert_eq!(
                pixel(&pixels, size, x, y)[3],
                0,
                "the corner ({x}, {y}) was painted"
            );
        }
    }

    #[test]
    fn every_size_is_painted_large_enough_to_hold_the_mark() {
        for size in SIZES {
            let pixels = paint(size, IconTint::default());
            let painted = pixels.chunks(4).filter(|pixel| pixel[3] > 0).count();
            let share = painted as f32 / (size * size) as f32;
            // The tile fills the image, so only the four corner arcs are lost —
            // about a twelfth. Anything far below that means the shapes missed
            // it, which is what a wrong scale looks like.
            assert!(
                share > 0.85,
                "the {size}px tile only covers {:.0}% of the image",
                share * 100.0
            );
        }
    }

    #[test]
    fn the_ico_container_lists_one_image_per_size() {
        let bytes = ico(IconTint::default());

        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 1, "type 1 = icon");
        let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        assert_eq!(count, SIZES.len());

        for (index, size) in SIZES.iter().enumerate() {
            let entry = 6 + index * 16;
            let dimension = bytes[entry];
            let expected = if *size >= 256 { 0 } else { *size as u8 };
            assert_eq!(dimension, expected, "entry {index} width");
            assert_eq!(bytes[entry + 1], expected, "entry {index} height");
            assert_eq!(u16::from_le_bytes([bytes[entry + 4], bytes[entry + 5]]), 1);
            assert_eq!(
                u16::from_le_bytes([bytes[entry + 6], bytes[entry + 7]]),
                32,
                "32 bits per pixel"
            );

            let length =
                u32::from_le_bytes([bytes[entry + 8], bytes[entry + 9], bytes[entry + 10], bytes[entry + 11]])
                    as usize;
            let offset =
                u32::from_le_bytes([bytes[entry + 12], bytes[entry + 13], bytes[entry + 14], bytes[entry + 15]])
                    as usize;
            assert!(offset + length <= bytes.len(), "entry {index} runs off the end");

            // The bitmap the entry points at has to be the size it claims.
            assert_eq!(u32::from_le_bytes([
                bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]
            ]), 40, "BITMAPINFOHEADER");
            assert_eq!(
                i32::from_le_bytes([
                    bytes[offset + 4],
                    bytes[offset + 5],
                    bytes[offset + 6],
                    bytes[offset + 7]
                ]),
                *size as i32
            );
            assert_eq!(
                i32::from_le_bytes([
                    bytes[offset + 8],
                    bytes[offset + 9],
                    bytes[offset + 10],
                    bytes[offset + 11]
                ]),
                (*size * 2) as i32,
                "the mask doubles the stored height"
            );
            assert_eq!(
                length,
                image_length(*size, (*size * *size * 4) as usize),
                "entry {index} length"
            );
        }
    }

    #[test]
    fn the_pixels_in_the_container_are_bottom_up() {
        // A bitmap starts at its bottom row, so the first row in the file is
        // the last row that was painted. Get this wrong and the shell shows an
        // upside-down panda.
        let tint = IconTint::for_hue(DEFAULT_HUE);
        let bytes = ico(tint);

        let size = SIZES[SIZES.len() - 1];
        let entry = 6 + (SIZES.len() - 1) * 16;
        let offset =
            u32::from_le_bytes([bytes[entry + 12], bytes[entry + 13], bytes[entry + 14], bytes[entry + 15]])
                as usize
                + 40;
        let stride = (size * 4) as usize;

        let painted = paint(size, tint);
        assert_eq!(
            &bytes[offset..offset + stride],
            &painted[(size as usize - 1) * stride..],
            "the file's first row must be the painting's last"
        );

        // The corners it lands on are the transparent ones, which the mask
        // alone does not say: the alpha channel is what makes them transparent.
        assert_eq!(bytes[offset + 3], 0, "the bottom-left corner");
    }
}
