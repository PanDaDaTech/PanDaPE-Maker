//! Every icon in the interface, drawn as a vector path at run time.
//!
//! A canvas program rather than an SVG sprite, for two reasons:
//!
//! * **Colour.** The accent hue is a user setting, so an icon has to follow it.
//!   The tiny-skia backend can flatten an SVG to a single colour, but `Svg`
//!   never exposes that filter, and `fill="currentColor"` is not resolved.
//! * **Alignment.** All glyphs share one 24-unit grid, so a 15px icon next to a
//!   15px icon always has the same optical weight and the same stroke width —
//!   which is what keeps an action bar from looking ragged.
//!
//! Glyphs are addressed by what they mean, not by what they look like.

use std::f32::consts::TAU;

use iced::mouse;
use iced::widget::canvas::path::Arc;
use iced::widget::canvas::{
    self, Frame, Geometry, LineCap, LineJoin, Path, Stroke, Style,
};
use iced::{Color, Element, Length, Point, Radians, Rectangle, Renderer, Theme, Vector};

/// What an icon stands for.
///
/// The set is drawn as a vocabulary, so a few entries — `ChevronDown`,
/// `Search`, `Retry` and `Clock` — are ready before the screens that will use
/// them. Each is hand-plotted on the 24-unit grid, which is the reason they are
/// kept rather than deleted and re-derived when a page finally needs one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Glyph {
    /// The brand mark.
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
    ChevronDown,

    // actions
    ArrowUp,
    Play,
    Rewind,
    Swap,
    Folder,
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

    // outcomes
    Check,
    Warn,
    Clock,
    External,
}

/// One glyph, ready to be laid out.
#[derive(Debug, Clone, Copy)]
pub struct Icon {
    glyph: Glyph,
    color: Color,
    accent: Color,
    weight: f32,
}

/// An icon in a single colour, for a 24-unit grid.
pub fn icon<'a, Message: 'a>(
    glyph: Glyph,
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    build(glyph, size, color, color, 1.9)
}

/// An icon whose detail is painted in a second colour — the brand mark, and the
/// two-tone glyphs in the completion and failure panels.
pub fn icon_two_tone<'a, Message: 'a>(
    glyph: Glyph,
    size: f32,
    color: Color,
    accent: Color,
) -> Element<'a, Message> {
    build(glyph, size, color, accent, 1.9)
}

fn build<'a, Message: 'a>(
    glyph: Glyph,
    size: f32,
    color: Color,
    accent: Color,
    weight: f32,
) -> Element<'a, Message> {
    canvas::Canvas::new(Icon {
        glyph,
        color,
        accent,
        weight,
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .into()
}

/// The brand mark as a plain pixel size, for the two places that draw it: the
/// title bar and the About page.
pub fn brand<'a, Message: 'a>(
    size: f32,
    color: Color,
    accent: Color,
) -> Element<'a, Message> {
    icon_two_tone(Glyph::Panda, size, color, accent)
}

impl<Message> canvas::Program<Message> for Icon {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());

        let side = bounds.width.min(bounds.height).max(1.0);
        let unit = side / 24.0;
        let origin = Point::new(
            (bounds.width - side) / 2.0,
            (bounds.height - side) / 2.0,
        );
        let p = |x: f32, y: f32| Point::new(origin.x + x * unit, origin.y + y * unit);

        let pen = Stroke {
            style: Style::Solid(self.color),
            width: self.weight * unit,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let fine = Stroke {
            width: self.weight * 0.8 * unit,
            ..pen
        };

        // An arc traversed from `from` to `to` radians, clockwise on screen.
        let arc = |radius: f32, from: f32, to: f32| {
            Path::new(|b| {
                b.arc(Arc {
                    center: p(12.0, 12.0),
                    radius: radius * unit,
                    start_angle: Radians(from),
                    end_angle: Radians(to),
                });
            })
        };

        match self.glyph {
            Glyph::Panda => {
                // Ears first so the head covers their inner halves.
                frame.fill(&Path::circle(p(6.8, 6.8), 3.1 * unit), self.color);
                frame.fill(&Path::circle(p(17.2, 6.8), 3.1 * unit), self.color);
                frame.fill(&Path::circle(p(12.0, 13.2), 7.3 * unit), self.color);
                frame.fill(&Path::circle(p(9.3, 11.3), 1.6 * unit), self.accent);
                frame.fill(&Path::circle(p(14.7, 11.3), 1.6 * unit), self.accent);
                frame.fill(&Path::circle(p(12.0, 15.2), 1.15 * unit), self.accent);
            }

            Glyph::Home => {
                let path = Path::new(|b| {
                    b.move_to(p(3.6, 10.4));
                    b.line_to(p(12.0, 3.8));
                    b.line_to(p(20.4, 10.4));

                    b.move_to(p(5.9, 9.4));
                    b.line_to(p(5.9, 19.8));
                    b.line_to(p(18.1, 19.8));
                    b.line_to(p(18.1, 9.4));

                    b.move_to(p(9.8, 19.8));
                    b.line_to(p(9.8, 14.0));
                    b.line_to(p(14.2, 14.0));
                    b.line_to(p(14.2, 19.8));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Usb => {
                let path = Path::new(|b| {
                    // Connector
                    b.move_to(p(9.4, 8.6));
                    b.line_to(p(9.4, 5.2));
                    b.line_to(p(14.6, 5.2));
                    b.line_to(p(14.6, 8.6));
                    // Body
                    b.move_to(p(7.0, 8.6));
                    b.line_to(p(17.0, 8.6));
                    b.line_to(p(17.0, 20.0));
                    b.line_to(p(7.0, 20.0));
                    b.close();
                    // Contact strip
                    b.move_to(p(10.3, 12.6));
                    b.line_to(p(13.7, 12.6));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Disc => {
                let path = Path::new(|b| {
                    b.circle(p(12.0, 12.0), 8.3 * unit);
                    b.circle(p(12.0, 12.0), 2.5 * unit);
                });
                frame.stroke(&path, pen);
                frame.stroke(&arc(5.7, -0.75, 1.35), fine);
            }

            Glyph::Drive => {
                let path = Path::new(|b| {
                    b.move_to(p(4.4, 6.2));
                    b.line_to(p(19.6, 6.2));
                    b.line_to(p(19.6, 17.8));
                    b.line_to(p(4.4, 17.8));
                    b.close();
                    b.move_to(p(4.4, 12.0));
                    b.line_to(p(19.6, 12.0));
                });
                frame.stroke(&path, pen);
                frame.fill(&Path::circle(p(16.8, 14.9), 1.0 * unit), self.color);
            }

            Glyph::Gear => {
                let path = Path::new(|b| {
                    b.circle(p(12.0, 12.0), 6.2 * unit);
                    for index in 0..8 {
                        let angle = index as f32 * TAU / 8.0;
                        let (sin, cos) = angle.sin_cos();
                        b.move_to(p(12.0 + cos * 7.9, 12.0 + sin * 7.9));
                        b.line_to(p(12.0 + cos * 10.4, 12.0 + sin * 10.4));
                    }
                });
                frame.stroke(&path, pen);
            }

            Glyph::Info => {
                frame.stroke(&Path::circle(p(12.0, 12.0), 8.3 * unit), pen);
                frame.stroke(
                    &Path::line(p(12.0, 11.0), p(12.0, 16.8)),
                    pen,
                );
                frame.fill(&Path::circle(p(12.0, 7.9), 1.2 * unit), self.color);
            }

            Glyph::Minimize => {
                frame.stroke(&Path::line(p(7.2, 12.0), p(16.8, 12.0)), pen);
            }

            Glyph::Close => {
                let path = Path::new(|b| {
                    b.move_to(p(7.6, 7.6));
                    b.line_to(p(16.4, 16.4));
                    b.move_to(p(16.4, 7.6));
                    b.line_to(p(7.6, 16.4));
                });
                frame.stroke(&path, pen);
            }

            Glyph::ChevronDown => {
                let path = Path::new(|b| {
                    b.move_to(p(7.6, 10.2));
                    b.line_to(p(12.0, 14.6));
                    b.line_to(p(16.4, 10.2));
                });
                frame.stroke(&path, pen);
            }

            Glyph::ArrowUp => {
                let path = Path::new(|b| {
                    b.circle(p(12.0, 12.0), 8.3 * unit);
                    b.move_to(p(12.0, 17.0));
                    b.line_to(p(12.0, 7.8));
                    b.move_to(p(8.7, 11.1));
                    b.line_to(p(12.0, 7.8));
                    b.line_to(p(15.3, 11.1));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Play => {
                let path = Path::new(|b| {
                    b.move_to(p(8.4, 5.6));
                    b.line_to(p(18.8, 12.0));
                    b.line_to(p(8.4, 18.4));
                    b.close();
                });
                frame.fill(&path, self.color);
            }

            Glyph::Rewind => {
                frame.stroke(&arc(6.9, -1.05, 3.85), pen);
                // Head at the open end, turning into the gap.
                arrow_head(&mut frame, p(6.8, 7.9), 3.85 - std::f32::consts::FRAC_PI_2, unit, self.color);
            }

            Glyph::Swap => {
                let path = Path::new(|b| {
                    b.move_to(p(4.6, 8.6));
                    b.line_to(p(17.4, 8.6));
                    b.move_to(p(13.8, 5.2));
                    b.line_to(p(17.6, 8.6));
                    b.line_to(p(13.8, 12.0));

                    b.move_to(p(19.4, 15.4));
                    b.line_to(p(6.6, 15.4));
                    b.move_to(p(10.2, 12.0));
                    b.line_to(p(6.4, 15.4));
                    b.line_to(p(10.2, 18.8));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Folder => {
                let path = Path::new(|b| {
                    b.move_to(p(4.4, 19.2));
                    b.line_to(p(4.4, 6.8));
                    b.line_to(p(9.0, 6.8));
                    b.line_to(p(10.9, 9.6));
                    b.line_to(p(19.6, 9.6));
                    b.line_to(p(19.6, 19.2));
                    b.close();
                });
                frame.stroke(&path, pen);
            }

            Glyph::Power => {
                frame.stroke(&arc(6.8, -1.28, 4.42), pen);
                frame.stroke(&Path::line(p(12.0, 3.6), p(12.0, 10.4)), pen);
            }

            Glyph::Trash => {
                let path = Path::new(|b| {
                    b.move_to(p(5.2, 7.2));
                    b.line_to(p(18.8, 7.2));

                    b.move_to(p(9.6, 7.2));
                    b.line_to(p(9.6, 4.8));
                    b.line_to(p(14.4, 4.8));
                    b.line_to(p(14.4, 7.2));

                    b.move_to(p(7.0, 7.2));
                    b.line_to(p(8.0, 19.6));
                    b.line_to(p(16.0, 19.6));
                    b.line_to(p(17.0, 7.2));

                    b.move_to(p(10.4, 10.6));
                    b.line_to(p(10.9, 16.4));
                    b.move_to(p(13.6, 10.6));
                    b.line_to(p(13.1, 16.4));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Install => {
                let path = Path::new(|b| {
                    b.move_to(p(12.0, 4.6));
                    b.line_to(p(12.0, 15.0));
                    b.move_to(p(7.6, 10.8));
                    b.line_to(p(12.0, 15.4));
                    b.line_to(p(16.4, 10.8));

                    b.move_to(p(5.2, 18.9));
                    b.line_to(p(18.8, 18.9));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Export => {
                let path = Path::new(|b| {
                    b.move_to(p(5.2, 13.2));
                    b.line_to(p(5.2, 19.0));
                    b.line_to(p(18.8, 19.0));
                    b.line_to(p(18.8, 13.2));

                    b.move_to(p(12.0, 15.2));
                    b.line_to(p(12.0, 5.0));
                    b.move_to(p(8.4, 8.6));
                    b.line_to(p(12.0, 5.0));
                    b.line_to(p(15.6, 8.6));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Copy => {
                let path = Path::new(|b| {
                    b.move_to(p(9.0, 8.4));
                    b.line_to(p(9.0, 4.8));
                    b.line_to(p(19.2, 4.8));
                    b.line_to(p(19.2, 15.0));
                    b.line_to(p(15.6, 15.0));

                    b.move_to(p(4.8, 9.0));
                    b.line_to(p(15.0, 9.0));
                    b.line_to(p(15.0, 19.2));
                    b.line_to(p(4.8, 19.2));
                    b.close();
                });
                frame.stroke(&path, pen);
            }

            Glyph::Back => {
                let path = Path::new(|b| {
                    b.move_to(p(15.0, 5.4));
                    b.line_to(p(8.2, 12.0));
                    b.line_to(p(15.0, 18.6));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Forward => {
                let path = Path::new(|b| {
                    b.move_to(p(9.0, 5.4));
                    b.line_to(p(15.8, 12.0));
                    b.line_to(p(9.0, 18.6));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Shield => {
                let path = Path::new(|b| {
                    b.move_to(p(12.0, 4.2));
                    b.line_to(p(19.2, 7.2));
                    b.line_to(p(19.2, 12.4));
                    b.bezier_curve_to(p(19.2, 16.6), p(15.8, 19.0), p(12.0, 20.2));
                    b.bezier_curve_to(p(8.2, 19.0), p(4.8, 16.6), p(4.8, 12.4));
                    b.line_to(p(4.8, 7.2));
                    b.close();
                });
                frame.stroke(&path, pen);
            }

            Glyph::Search => {
                frame.stroke(&Path::circle(p(10.8, 10.8), 6.4 * unit), pen);
                frame.stroke(
                    &Path::line(p(15.6, 15.6), p(20.0, 20.0)),
                    pen,
                );
            }

            Glyph::Retry => {
                frame.stroke(&arc(6.9, 0.5, 5.6), pen);
                arrow_head(
                    &mut frame,
                    p(17.4, 7.7),
                    5.6 + std::f32::consts::FRAC_PI_2,
                    unit,
                    self.color,
                );
            }

            Glyph::Check => {
                let path = Path::new(|b| {
                    b.move_to(p(5.4, 12.6));
                    b.line_to(p(10.2, 17.4));
                    b.line_to(p(18.6, 7.4));
                });
                frame.stroke(&path, pen);
            }

            Glyph::Warn => {
                let path = Path::new(|b| {
                    b.move_to(p(12.0, 3.8));
                    b.line_to(p(21.4, 20.0));
                    b.line_to(p(2.6, 20.0));
                    b.close();
                    b.move_to(p(12.0, 9.6));
                    b.line_to(p(12.0, 14.6));
                });
                frame.stroke(&path, pen);
                frame.fill(&Path::circle(p(12.0, 17.4), 1.05 * unit), self.color);
            }

            Glyph::Clock => {
                frame.stroke(&Path::circle(p(12.0, 12.0), 8.3 * unit), pen);
                let path = Path::new(|b| {
                    b.move_to(p(12.0, 7.2));
                    b.line_to(p(12.0, 12.4));
                    b.line_to(p(16.0, 14.6));
                });
                frame.stroke(&path, pen);
            }

            Glyph::External => {
                let path = Path::new(|b| {
                    b.move_to(p(13.4, 5.2));
                    b.line_to(p(18.8, 5.2));
                    b.line_to(p(18.8, 10.6));
                    b.move_to(p(18.8, 5.2));
                    b.line_to(p(11.6, 12.4));

                    b.move_to(p(16.0, 13.8));
                    b.line_to(p(16.0, 18.8));
                    b.line_to(p(5.2, 18.8));
                    b.line_to(p(5.2, 8.0));
                    b.line_to(p(10.2, 8.0));
                });
                frame.stroke(&path, pen);
            }
        }

        vec![frame.into_geometry()]
    }
}

/// A solid triangular head, used by the circular arrows.
///
/// `direction` is the angle the arrow points along, in radians; the point is
/// built from the tip backwards so it always lands on the end of its arc.
fn arrow_head(frame: &mut Frame, tip: Point, direction: f32, unit: f32, color: Color) {
    let (sin, cos) = direction.sin_cos();
    let forward = Vector::new(cos, sin);
    let side = Vector::new(-sin, cos);
    let back = 3.2 * unit;
    let half = 2.0 * unit;

    let base = Point::new(tip.x - forward.x * back, tip.y - forward.y * back);
    let left = Point::new(base.x + side.x * half, base.y + side.y * half);
    let right = Point::new(base.x - side.x * half, base.y - side.y * half);

    let path = Path::new(|b| {
        b.move_to(tip);
        b.line_to(left);
        b.line_to(right);
        b.close();
    });
    frame.fill(&path, color);
}
