//! The animation vocabulary: the curves, and the rectangles they drive.
//!
//! This lives in the core rather than beside the widget code for one reason, and
//! it is not tidiness. The front end cannot be compiled on a machine without
//! MSVC's linker — `pandape-maker-gui`'s only compiler is CI — so arithmetic that lives
//! there is arithmetic that gets exactly one chance per build to be right. The
//! geometry below already cost a build: the head box scaled its height on
//! `fold²` while its padding stayed pinned at 10px, so for the first two thirds
//! of the gesture it had less room inside it than its own inset, and the tile it
//! was supposed to hold could not be drawn until the last frame. Every number
//! here is testable on any host, so it is tested on every `cargo test` rather
//! than on every push.
//!
//! The 灵动通知's journey is the only animation with a *destination* — the box at
//! the head of the rail — so the two ends have to agree to the pixel. The ends
//! being rectangles rather than approximate is what [`head_box_height`] and
//! [`pill_body_height`] assert, and it is why they are functions returning
//! numbers rather than literals at the call sites.

use crate::tokens::metrics;

/// How many pixels short of its row the head box may be and still draw it.
///
/// iced clips nothing, so a tile drawn in a box that cannot hold it is drawn on
/// the card below. This is the whole of the allowance, and it is spent at an
/// opacity of nearly nothing — see [`box_fill`] and its test.
pub const BOX_GRACE: f32 = 6.0;

/// A straight line between two numbers, for the animations that are not fades.
///
/// `amount` is clamped rather than trusted: it comes from an easing that closes
/// the last half per cent in one step, so it arrives at 0.995 as often as at
/// 1.0, and an interpolation read past its end is how a row ends up a pixel
/// taller than the design.
pub fn lerp(from: f32, to: f32, amount: f32) -> f32 {
    from + (to - from) * amount.clamp(0.0, 1.0)
}

/// The rail's width in each of its two shapes.
///
/// Two widths and no third. `折叠后文本` used to offer a rail 18px wider that kept
/// a two-character caption under each tile; it was removed, so the folded rail
/// is the icon-only one and this is a two-way choice.
pub fn rail_width(folded: bool) -> f32 {
    if folded {
        metrics::SIDEBAR_FOLDED
    } else {
        metrics::SIDEBAR_WIDTH
    }
}

// --- the head box -----------------------------------------------------------

/// The head box's height, in pixels, once it is fully open.
///
/// Its row plus its own inset above and below — and the number that matters is
/// the *outer* one, because it is matched against the pill's own outer height by
/// [`pill_body_height`]. See [`metrics::ISLAND_BOX_ROW`].
pub fn head_box_height() -> f32 {
    metrics::ISLAND_BOX_ROW + 2.0 * metrics::ISLAND_BOX_INSET
}

/// The pill's height, in pixels, at every point of the gesture.
///
/// Fixed rather than a function of anything, and that is the whole of the fix
/// for 「收缩动画做得太差了」: the pill used to be sized by its contents, so as it
/// narrowed the sentence re-wrapped — one line at 360px, two at 240, three when
/// it had landed — and the surface grew *taller* as it shrank sideways. Held at
/// [`metrics::ISLAND_BODY`] plus the box's own inset, it is the same rectangle
/// from the first frame to the last, and it is the same rectangle as the box it
/// lands on.
pub fn pill_body_height() -> f32 {
    metrics::ISLAND_BODY + 2.0 * metrics::ISLAND_BOX_INSET
}

/// How far the head box has opened, and how much of its colour it has.
///
/// Squared, so the box spends the first half of the gesture looking like it is
/// not moving and the second half arriving — which is what makes it meet the
/// pill, whose own surface is on the exact complement of this curve. The two add
/// up to one at every point, so the hand-over really is a crossfade.
pub fn box_rise(fold: f32) -> f32 {
    (fold * fold).clamp(0.0, 1.0)
}

/// How much room the head box has for its row, at this point of the gesture.
///
/// The box's inset scales with its height — see [`head_box_padding`] — so what
/// is inside it is simply the row times how far the gesture has come. Scaling
/// the inset is not a detail: with a *fixed* 10px inset the box would spend the
/// first two thirds of the animation with less room inside it than its own
/// padding, and the row would have to be held back to the final frame.
pub fn box_room(fold: f32) -> f32 {
    box_rise(fold) * metrics::ISLAND_BOX_ROW
}

/// The head box's own vertical inset at this point of the gesture.
///
/// The complement of [`box_room`] inside [`head_box_height`]: box height minus
/// two of these is the room, at every point, exactly. The two are written as
/// separate functions rather than one deriving from the other so that the
/// relationship can be asserted rather than assumed — it is the assertion that
/// would have caught the original geometry, where the height scaled and the
/// inset did not.
pub fn head_box_padding(fold: f32) -> f32 {
    box_rise(fold) * metrics::ISLAND_BOX_INSET
}

/// The head box's outer height and its own inset, at this point of the gesture.
///
/// Deliberately one value rather than two functions. The original geometry had
/// them as two independent numbers at the call site — a height on `fold²` and a
/// constant 10px inset — and they got out of step, which is not a thing a caller
/// can be trusted not to do again. Here the height *is* the room plus two insets,
/// so asking for either one brings the other, and `head_box` is the only shape
/// the widget can obtain them in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadBox {
    /// The box's outer height, which is what the pill's `height` is matched to.
    pub height: f32,
    /// Its own vertical inset, top and bottom alike.
    pub inset: f32,
}

impl HeadBox {
    /// What is left inside for the row, which is what [`box_fill`] reads.
    pub fn room(&self) -> f32 {
        self.height - 2.0 * self.inset
    }
}

pub fn head_box(fold: f32) -> HeadBox {
    let inset = head_box_padding(fold);
    HeadBox {
        height: box_room(fold) + 2.0 * inset,
        inset,
    }
}

/// How much of the head box's *contents* may be shown.
///
/// Zero until the box is within [`BOX_GRACE`] of holding its own row, then a
/// fade over the last few pixels of its growth. The same curve runs backwards
/// when an offer is taken up, so the box empties before it closes rather than
/// closing around a glyph.
///
/// It has to be this late in the gesture, and that is a property of iced rather
/// than a choice: there is no clipping and no transform, so a fixed 30px tile
/// cannot be drawn growing — it can only be drawn, or not. Holding it back until
/// there is room is what keeps it off the card underneath.
pub fn box_fill(fold: f32) -> f32 {
    ((box_room(fold) + BOX_GRACE - metrics::NAV_ICON_TILE) / BOX_GRACE).clamp(0.0, 1.0)
}

// --- the pill ---------------------------------------------------------------

/// The pill's side padding when it is unfolded, over the content column.
///
/// Not a token, because it belongs to no settled layout: it is the one place the
/// pill reads as a floating card rather than as a row of the rail. It exists as
/// a name so that [`pill`]'s two ends can be read off one line.
pub const PILL_SIDE_UNFOLDED: f32 = 18.0;

/// How much of the *card* is left, as a function of the fold.
///
/// Squared, so the last third of the gesture is spent on a surface that is
/// already nearly gone, and the box coming up behind it — on [`box_rise`], the
/// exact complement — has the frame to itself by the time the two are the same
/// rectangle.
pub fn surface_fade(fold: f32) -> f32 {
    (1.0 - fold * fold).clamp(0.0, 1.0)
}

/// How much of the *contents* is left — the sentence, the action, the close.
///
/// Below [`surface_fade`] everywhere except at the two ends, which is what makes
/// the pill look emptied rather than squeezed: at the half-way point the writing
/// is down to 66% of its colour while the card still has 75% of its, and the
/// sentence is a third gone before the card has given up half its width.
///
/// The exponent is 0.6 rather than 1.0 because a linear fade ties the two
/// together, and the whole complaint was that they must not be tied: a sentence
/// still legible inside a box that is visibly closing is a sentence being
/// wrung out.
pub fn contents_fade(fold: f32) -> f32 {
    (1.0 - fold.clamp(0.0, 1.0).powf(0.6)).clamp(0.0, 1.0)
}

/// The window x the rail's own cards start at.
///
/// The rail is not at the window's edge. The workspace is a row of `[rail, page]`
/// with a left inset of its own, and this is that inset — [`metrics::BODY_PADDING`]
/// again, which is why the pill's landed end and the rail's left edge are the same
/// number written in two places.
pub fn rail_origin() -> f32 {
    metrics::BODY_PADDING
}

/// The window x the content column starts at.
///
/// The rail's own offset, then the rail, then the row's gap — in that order,
/// because the rail starts at [`rail_origin`] rather than at zero. Every term is
/// load-bearing: drop the first and the pill sits in the row's inset, which is
/// where it sat for as long as this number was written `rail + BODY_GAP`.
pub fn body_origin(rail: f32) -> f32 {
    rail_origin() + rail + metrics::BODY_GAP
}

/// Where the pill is, and how wide, as a function of the fold.
///
/// Both ends are the edges of things the layout already has: unfolded the pill's
/// left edge is the content column's, folded it is the rail's. The width ends on
/// the rail's own, so the last frame of the pill and the first of the box are the
/// same rectangle — which is what `the_pill_lands_on_the_box_it_was_aimed_at`
/// asserts.
///
/// **`left` is a position, not a nudge, and that is worth stating** because it was
/// written as one and read as the other. The widget that consumes this puts the
/// pill in a full-width container and pads it; the placement is that padding, and
/// it only *is* the placement while the container aligns its contents to the left.
/// `align_x(Center)` — which is what the container did, and what `center_x(..)` is
/// short for — turns the padding into the edge of a centring window instead, and
/// the pill then lands where nothing is: measured on a real window, 426.9px from
/// the window's left edge where this function asked for 202. The end of the
/// gesture has to be the box, so the container's alignment is part of this
/// contract rather than a styling detail.
///
/// `rail` is the *current* rail width rather than the target, so folding the rail
/// and raising a notice in the same breath cannot put the pill through the rail on
/// its way out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pill {
    /// Left inset, from the window's own left edge.
    pub left: f32,
    /// Top inset, from the window's own top edge.
    pub top: f32,
    /// The pill's width.
    pub width: f32,
    /// Its side padding, which closes up as it narrows.
    pub side: f32,
}

impl Pill {
    pub fn height(&self) -> f32 {
        pill_body_height()
    }
}

pub fn pill(fold: f32, rail: f32) -> Pill {
    let fold = fold.clamp(0.0, 1.0);
    Pill {
        left: lerp(body_origin(rail), rail_origin(), fold),
        top: metrics::TITLEBAR_HEIGHT + metrics::ISLAND_TOP * (1.0 - fold),
        width: lerp(metrics::ISLAND_WIDTH, rail, fold),
        // Left at 18 the contents would be laid out in a negative width on the
        // last frames and iced would clamp them to nothing — invisible, but the
        // kind of invisible that means the layout has been asked for something
        // impossible, and it makes the pill's last frame a different shape from
        // the box's first.
        side: lerp(PILL_SIDE_UNFOLDED, metrics::ISLAND_BOX_INSET, fold),
    }
}

// --- tests ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// A sweep fine enough that no two numbers below can hide between samples.
    fn sweep() -> impl Iterator<Item = f32> {
        (0..=1000).map(|step| step as f32 / 1000.0)
    }

    /// The box and the pill have to be the same rectangle at the hand-over, or
    /// the notice visibly jumps as it lands.
    #[test]
    fn the_pill_and_the_box_are_the_same_height() {
        assert_eq!(head_box_height(), pill_body_height());
        assert_eq!(
            head_box_height(),
            metrics::ISLAND_BODY + 2.0 * metrics::ISLAND_BOX_INSET
        );
    }

    /// The box's height, its inset and its room have to stay in step at every
    /// point of the gesture.
    ///
    /// This is the assertion the original geometry would have failed. It scaled
    /// the height on `fold²` and left the padding at 10px, so the room inside was
    /// `rise × 52 − 20` — negative until `rise ≈ 0.38`, meaning the box had less
    /// space inside it than its own inset and its contents could not be laid out
    /// at all.
    #[test]
    fn the_box_always_has_exactly_the_room_it_claims() {
        for fold in sweep() {
            let box_ = head_box(fold);
            // The pair, as the widget receives it. Nothing is derived here that
            // the widget would have to derive for itself.
            let room = box_.height - 2.0 * box_.inset;
            assert!(
                (room - box_room(fold)).abs() < 1.0e-4,
                "at fold {fold} the box's inside is {room}px, not the {}px it claims",
                box_room(fold)
            );
            assert!(
                room >= 0.0,
                "at fold {fold} the box has {room}px inside its own inset"
            );
            // And the accessor agrees with the arithmetic, so a caller using
            // `room()` is not reading a different number from the one tested.
            assert!((box_.room() - room).abs() < 1.0e-6);
        }

        // Fully open, the pair is the settled design and its inner room really is
        // the row the box is for.
        let open = head_box(1.0);
        assert_eq!(open.height, head_box_height());
        assert_eq!(open.inset, metrics::ISLAND_BOX_INSET);
        assert_eq!(open.room(), metrics::ISLAND_BOX_ROW);

        // And fully closed it is nothing at all, not a 20px inset around zero.
        let shut = head_box(0.0);
        assert_eq!(shut.height, 0.0);
        assert_eq!(shut.inset, 0.0);
    }

    /// iced clips nothing, so a tile may only be drawn once the box can hold it.
    #[test]
    fn the_head_box_never_shows_a_row_it_cannot_hold() {
        for fold in sweep() {
            if box_fill(fold) <= 0.0 {
                continue;
            }
            // The room as the widget lays it out, not as the curve describes it:
            // that is the number the tile is measured against in the frames.
            let room = head_box(fold).room();
            assert!(
                room + BOX_GRACE >= metrics::NAV_ICON_TILE,
                "at fold {fold} the box shows its {}px row inside {room}px",
                metrics::NAV_ICON_TILE
            );
        }
    }

    /// And it stays held back long enough to be a fade rather than a pop: fully
    /// hidden four fifths of the way in, fully shown at the end.
    #[test]
    fn the_boxs_contents_arrive_late_and_leave_early() {
        assert_eq!(box_fill(0.0), 0.0);
        assert_eq!(box_fill(0.8), 0.0);
        assert!(box_fill(0.9) > 0.0 && box_fill(0.9) < 1.0);
        assert_eq!(box_fill(1.0), 1.0);

        // Monotonic, so a fold that is being animated forwards cannot make the
        // contents flicker back out.
        let mut previous = 0.0;
        for fold in sweep() {
            let fill = box_fill(fold);
            assert!(fill >= previous, "box_fill dipped at fold {fold}");
            previous = fill;
        }
    }

    /// The box may never be wider than its own row's home, and it may never be
    /// smaller than the tile it is supposed to hold once it has finished.
    #[test]
    fn the_box_is_bigger_than_the_tile_it_carries() {
        assert!(metrics::ISLAND_BOX_ROW > metrics::NAV_ICON_TILE);
        assert!(head_box_height() > metrics::ISLAND_BOX_ROW);
    }

    /// The two halves of the hand-over are complements, so the pill's surface and
    /// the box's arrive at the same rectangle at the same moment being driven by
    /// one number.
    #[test]
    fn the_pill_empties_before_it_narrows() {
        // Strongly below the surface's curve in the middle, where the complaint
        // was — a sentence still legible in a visibly closing box.
        assert!(contents_fade(0.5) < surface_fade(0.5));

        for fold in sweep() {
            assert!(
                contents_fade(fold) <= surface_fade(fold) + 1.0e-6,
                "at fold {fold} the writing outlives the card"
            );
            // And the two shapes are exact complements, so at no point is the
            // notice being drawn twice or not at all.
            assert!(
                (surface_fade(fold) + box_rise(fold) - 1.0).abs() < 1.0e-6,
                "at fold {fold} the pill and the box do not add up to one shape"
            );
        }

        // Both ends, stated separately: fully present at the start of the fold
        // and fully gone at the end, in both of the things that fade.
        assert_eq!(surface_fade(0.0), 1.0);
        assert_eq!(surface_fade(1.0), 0.0);
        assert_eq!(contents_fade(1.0), 0.0);
        assert!(contents_fade(0.0) > 0.99);
    }

    /// Whatever the fold, the pill has to end up on the rail's head box.
    #[test]
    fn the_pill_lands_on_the_box_it_was_aimed_at() {
        for folded in [false, true] {
            let rail = rail_width(folded);
            let landed = pill(1.0, rail);
            assert_eq!(landed.width, rail);
            assert_eq!(landed.left, rail_origin());
            assert_eq!(landed.side, metrics::ISLAND_BOX_INSET);
            assert_eq!(
                landed.height(),
                head_box_height(),
                "the pill lands on a box of a different height"
            );
        }
    }

    /// The two horizontal ends are the content column's left edge and the rail's,
    /// and neither is a number of its own.
    ///
    /// The pill's placement used to be written as `rail + BODY_GAP` for the
    /// unfolded end, which is the content column's edge as measured *from the
    /// rail* — one row inset short of the window's own origin. On a real window
    /// that put the pill 12px left of the column it was supposed to sit over, and
    /// the mistake was invisible because the pill was being centred anyway.
    #[test]
    fn the_pill_travels_from_the_columns_edge_to_the_rails() {
        for folded in [false, true] {
            let rail = rail_width(folded);

            let unfolded = pill(0.0, rail);
            assert_eq!(unfolded.left, body_origin(rail));
            // Its left edge is the column's, and it is inside the column with the
            // whole of its width to spare — otherwise it would hang off the page.
            assert_eq!(unfolded.left, rail_origin() + rail + metrics::BODY_GAP);

            let landed = pill(1.0, rail);
            assert_eq!(landed.left, rail_origin());
            // And it travels leftwards, because the rail is left of the page.
            assert!(landed.left < unfolded.left);
        }

        // The rail's offset and the content column's are the same padding, which
        // is why one subtraction is a whole edge rather than a coincidence.
        assert_eq!(rail_origin(), metrics::BODY_PADDING);
        assert!(body_origin(metrics::SIDEBAR_WIDTH) > metrics::SIDEBAR_WIDTH);
    }

    /// And while it flies it stays inside the window, and never has a negative
    /// width to lay its contents out in.
    #[test]
    fn the_pill_stays_on_screen_the_whole_way_over() {
        for folded in [false, true] {
            let rail = rail_width(folded);
            for fold in sweep() {
                let flying = pill(fold, rail);
                assert!(flying.width > 0.0, "at fold {fold} the pill has no width");
                assert!(flying.side >= 0.0);
                assert!(
                    flying.left + flying.width <= metrics::WINDOW_W,
                    "at fold {fold} the pill runs off the right edge"
                );
                assert!(flying.top >= 0.0 && flying.top + flying.height() <= metrics::WINDOW_H);
            }
        }
    }

    /// Both ends, whichever way the gesture is running, and no reversing in the
    /// middle: a pill that changed direction half way would read as a stumble.
    #[test]
    fn the_journey_is_a_straight_line_between_two_rectangles() {
        let rail = rail_width(true);
        let start = pill(0.0, rail);
        assert_eq!(start.width, metrics::ISLAND_WIDTH);
        assert_eq!(start.left, body_origin(rail));
        assert_eq!(start.side, PILL_SIDE_UNFOLDED);
        assert_eq!(start.top, metrics::TITLEBAR_HEIGHT + metrics::ISLAND_TOP);

        let mut previous = start;
        for fold in sweep() {
            let now = pill(fold, rail);
            assert!(
                now.left <= previous.left + 1.0e-6,
                "at fold {fold} the pill moved back to the right"
            );
            assert!(
                now.width <= previous.width + 1.0e-6,
                "at fold {fold} the pill grew again"
            );
            assert!(
                now.side <= previous.side + 1.0e-6,
                "at fold {fold} the pill's padding opened up again"
            );
            assert!(
                now.top <= previous.top + 1.0e-6,
                "at fold {fold} the pill dropped back down the page"
            );
            previous = now;
        }

        // And the folded rail is the one it measures against, not the wide one: a
        // pill reading the wide rail's width while the rail was folding would
        // overshoot by 124px and be drawn through the rail's own cards on the way
        // in.
        assert!(rail_width(true) < rail_width(false));
    }
}
