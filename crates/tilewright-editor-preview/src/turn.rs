// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! View rotation (ADR 0022): the plane turned by quarter turns before the
//! shared renderer projects it. The renderer's isometric lattice is the
//! same after a quarter turn of the plane, so turning tile coordinates,
//! footprints, the height field and the camera's centre turns the view
//! about the vertical axis with no renderer change; projection, order and
//! picking stay the renderer's.
//!
//! One quarter turn takes plane tile `[x, y]` to `[-y, x]`: `+x` goes to
//! `+y`, which both projections draw a quarter turn clockwise from `+x`,
//! so the World turns clockwise on screen (the stamp R rule, ADR 0010).
//! A tile `[x, y]` covers the plane square `[x, x + 1) × [y, y + 1)`, so a
//! plane point `[u, v]` goes to `[1 - v, u]`, and a tile centre to the
//! centre of the turned tile.

use crate::{PreviewError, failure};

/// Quarter turns clockwise, 0 to 3.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Turn(u8);

impl Turn {
    /// The view as before.
    pub const NONE: Self = Self(0);
    /// `quarter_turns` clockwise, refused past 3.
    ///
    /// # Errors
    /// When `quarter_turns` is more than 3.
    pub fn new(quarter_turns: u8) -> Result<Self, PreviewError> {
        if quarter_turns > 3 {
            return Err(failure("view rotation must be 0 to 3 quarter turns"));
        }
        Ok(Self(quarter_turns))
    }
    pub const fn quarter_turns(self) -> u8 {
        self.0
    }
    /// The turn back.
    #[must_use]
    pub const fn inverse(self) -> Self {
        Self((4 - self.0) % 4)
    }
    /// Plane tile `tile` turned.
    ///
    /// # Errors
    /// When a coordinate cannot be negated.
    pub fn tile(self, [mut x, mut y]: [i64; 2]) -> Result<[i64; 2], PreviewError> {
        for _ in 0..self.0 {
            let turned = y
                .checked_neg()
                .ok_or_else(|| failure("turned tile coordinate overflow"))?;
            (x, y) = (turned, x);
        }
        Ok([x, y])
    }
    /// A plane offset or step `[dx, dy]` turned.
    #[must_use]
    pub fn vector(self, [mut dx, mut dy]: [f64; 2]) -> [f64; 2] {
        for _ in 0..self.0 {
            (dx, dy) = (-dy, dx);
        }
        [dx, dy]
    }
    /// Plane point `point` (as a camera centre) turned.
    #[must_use]
    pub fn point(self, [mut u, mut v]: [f64; 2]) -> [f64; 2] {
        for _ in 0..self.0 {
            (u, v) = (1.0 - v, u);
        }
        [u, v]
    }
    /// The head tile (minimum corner) and footprint of the tiles a
    /// `footprint` at head tile `head` covers, turned.
    ///
    /// # Errors
    /// When a coordinate overflows.
    pub fn footprint(
        self,
        head: [i64; 2],
        footprint: [u16; 2],
    ) -> Result<([i64; 2], [u16; 2]), PreviewError> {
        let far = [
            head[0]
                .checked_add(i64::from(footprint[0]) - 1)
                .ok_or_else(|| failure("turned footprint overflow"))?,
            head[1]
                .checked_add(i64::from(footprint[1]) - 1)
                .ok_or_else(|| failure("turned footprint overflow"))?,
        ];
        let (a, b) = (self.tile(head)?, self.tile(far)?);
        let sides = if self.0 % 2 == 1 {
            [footprint[1], footprint[0]]
        } else {
            footprint
        };
        Ok(([a[0].min(b[0]), a[1].min(b[1])], sides))
    }
    /// Tile rectangle `[x, y, width, height]` turned. Width and height are
    /// positive and the rectangle's ends fit `i64` ([`crate::validate_bounds`]
    /// or a grown view).
    ///
    /// # Errors
    /// When a coordinate overflows.
    pub fn rect(self, [x, y, width, height]: [i64; 4]) -> Result<[i64; 4], PreviewError> {
        let far = [
            x.checked_add(width - 1)
                .ok_or_else(|| failure("turned bounds overflow"))?,
            y.checked_add(height - 1)
                .ok_or_else(|| failure("turned bounds overflow"))?,
        ];
        let (a, b) = (self.tile([x, y])?, self.tile(far)?);
        let (width, height) = if self.0 % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        };
        Ok([a[0].min(b[0]), a[1].min(b[1]), width, height])
    }
}

/// The plane step a pan of `screen` (in the view's own tile axes, as the
/// WASD keys give it unturned) makes in a view turned `rotation` quarter
/// turns: the step that the turned view draws as `screen` would be drawn
/// unturned.
#[must_use]
pub fn turned_pan(rotation: u8, screen: [f64; 2]) -> [f64; 2] {
    Turn(rotation % 4).inverse().vector(screen)
}

#[cfg(test)]
mod tests {
    use super::Turn;

    #[test]
    fn a_quarter_turn_is_clockwise_and_four_are_none() {
        let one = Turn::new(1).unwrap();
        assert_eq!(one.tile([3, 1]).unwrap(), [-1, 3]);
        let mut tile = [5, -7];
        for _ in 0..4 {
            tile = one.tile(tile).unwrap();
        }
        assert_eq!(tile, [5, -7]);
        for turns in 0..4 {
            let turn = Turn::new(turns).unwrap();
            assert_eq!(
                turn.inverse().tile(turn.tile([9, -2]).unwrap()).unwrap(),
                [9, -2]
            );
        }
        assert!(Turn::new(4).is_err());
        assert!(one.tile([0, i64::MIN]).is_err());
    }

    #[test]
    #[allow(clippy::float_cmp)]
    fn points_follow_their_tiles() {
        for turns in 0..4 {
            let turn = Turn::new(turns).unwrap();
            for tile in [[0, 0], [3, -2], [-5, 7]] {
                #[allow(clippy::cast_precision_loss)]
                let centre = [tile[0] as f64 + 0.5, tile[1] as f64 + 0.5];
                let turned = turn.tile(tile).unwrap();
                #[allow(clippy::cast_precision_loss)]
                let expected = [turned[0] as f64 + 0.5, turned[1] as f64 + 0.5];
                assert_eq!(turn.point(centre), expected);
            }
        }
    }

    #[test]
    fn footprints_and_rectangles_cover_the_turned_tiles() {
        for turns in 0..4 {
            let turn = Turn::new(turns).unwrap();
            let (head, sides) = turn.footprint([2, 5], [3, 2]).unwrap();
            let rect = turn.rect([2, 5, 3, 2]).unwrap();
            assert_eq!(
                rect,
                [head[0], head[1], i64::from(sides[0]), i64::from(sides[1])]
            );
            let mut expected: Vec<[i64; 2]> = (2..5)
                .flat_map(|x| (5..7).map(move |y| [x, y]))
                .map(|tile| turn.tile(tile).unwrap())
                .collect();
            expected.sort_unstable();
            let mut covered: Vec<[i64; 2]> = (rect[0]..rect[0] + rect[2])
                .flat_map(|x| (rect[1]..rect[1] + rect[3]).map(move |y| [x, y]))
                .collect();
            covered.sort_unstable();
            assert_eq!(covered, expected);
        }
    }
}
