// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Place mode's area eraser: one press-drag-release with the brush over the
//! map, which leaves this module as a single [`Action::RemoveObjects`]
//! (`decisions/0018-remove-objects.md`). Local input only, like
//! [`crate::brush`]: it collects the covered cells with the same footprint,
//! view clipping and cell cap as a brush stroke, and the session plans,
//! refuses and prepares the removal.
use crate::brush::{Brush, Covered};
use crate::{Action, tools::ToolError};

/// One area erase gesture from press to release.
#[derive(Clone, Debug)]
pub struct AreaErase {
    plane: String,
    layer: i32,
    /// The prototypes it removes, fixed at the press: `None` for every
    /// granted prototype, or the granted prototypes the palette filter
    /// kept, distinct and in increasing order.
    protos: Option<Vec<String>>,
    /// The committed World revision the press was made against.
    expected: [u8; 32],
    /// The frame whose exact cell mask supplies the samples.
    generation: u64,
    covered: Covered,
}

impl AreaErase {
    pub(crate) fn begin(
        plane: String,
        layer: i32,
        protos: Option<Vec<String>>,
        brush: Brush,
        expected: [u8; 32],
        generation: u64,
        bounds: [i64; 4],
    ) -> Self {
        Self {
            plane,
            layer,
            protos,
            expected,
            generation,
            covered: Covered::new(brush, bounds),
        }
    }
    /// Stamp the brush at `cell` and along the line from the previous
    /// sample, as a brush stroke does. Returns how many cells it added.
    pub(crate) fn stamp(&mut self, cell: [i64; 2]) -> usize {
        self.covered.stamp(cell)
    }
    pub fn plane(&self) -> &str {
        &self.plane
    }
    pub fn layer(&self) -> i32 {
        self.layer
    }
    /// The prototype filter its action records (`None`: every granted
    /// prototype).
    pub fn protos(&self) -> Option<&[String]> {
        self.protos.as_deref()
    }
    pub fn brush(&self) -> Brush {
        self.covered.brush()
    }
    pub fn expected(&self) -> [u8; 32] {
        self.expected
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    /// Covered cells in `[x, y]` order: the action's `cells`.
    pub fn cells(&self) -> impl ExactSizeIterator<Item = [i64; 2]> + '_ {
        self.covered.cells()
    }
    pub fn len(&self) -> usize {
        self.covered.len()
    }
    pub fn is_empty(&self) -> bool {
        self.covered.len() == 0
    }
    /// Whether a stamp was dropped because the gesture reached the cell cap.
    pub fn capped(&self) -> bool {
        self.covered.capped()
    }
    /// Cap the gesture as a stamp past the cell cap would: later samples
    /// add nothing. For tests of what a capped gesture shows: a view the
    /// desktop draws holds at most as many tiles as the cap, so a drag in
    /// it cannot reach the cap by itself.
    #[doc(hidden)]
    pub fn cap(&mut self) {
        self.covered.cap();
    }
    /// The one action the release records.
    pub(crate) fn into_action(self) -> Result<Action, ToolError> {
        if self.is_empty() {
            return Err(ToolError("The area erase covered no editable cell"));
        }
        Ok(Action::RemoveObjects {
            plane: self.plane,
            layer: self.layer,
            cells: self.covered.into_cells(),
            protos: self.protos,
            skip_layers: None,
            expected: self.expected,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::AreaErase;
    use crate::Action;
    use crate::brush::{Brush, BrushShape, MAXIMUM_STROKE_CELLS};

    fn erase(radius: u16, bounds: [i64; 4]) -> AreaErase {
        AreaErase::begin(
            "main".into(),
            0,
            Some(vec!["bush".into()]),
            Brush {
                shape: BrushShape::Square,
                radius,
            },
            [7; 32],
            3,
            bounds,
        )
    }

    #[test]
    fn it_covers_what_a_brush_stroke_covers_and_records_one_removal() {
        let mut erase = erase(1, [0, 0, 8, 6]);
        // The 3x3 square around (0, 0), clipped to the view, then the line
        // to (2, 0) joined.
        assert_eq!(erase.stamp([0, 0]), 4);
        assert_eq!(erase.stamp([2, 0]), 4);
        assert_eq!(erase.len(), 8);
        let Ok(Action::RemoveObjects {
            plane,
            layer,
            cells,
            protos,
            expected,
            ..
        }) = erase.into_action()
        else {
            panic!("not one removal");
        };
        assert_eq!((plane.as_str(), layer, expected), ("main", 0, [7; 32]));
        assert_eq!(protos, Some(vec!["bush".to_owned()]));
        assert_eq!(
            cells,
            vec![
                [0, 0],
                [0, 1],
                [1, 0],
                [1, 1],
                [2, 0],
                [2, 1],
                [3, 0],
                [3, 1]
            ]
        );
    }

    #[test]
    fn it_stops_whole_at_the_cell_cap_and_refuses_no_cells() {
        let mut capped = erase(0, [0, 0, 10_000, 10]);
        let last = i64::try_from(MAXIMUM_STROKE_CELLS).unwrap();
        capped.stamp([0, 0]);
        assert_eq!(capped.stamp([last, 0]), 0);
        assert!(capped.capped());
        assert_eq!(capped.len(), 1);
        // A press off the view covers nothing, and the release says so.
        let mut outside = erase(0, [0, 0, 8, 6]);
        assert_eq!(outside.stamp([20, 20]), 0);
        assert!(outside.is_empty());
        assert!(outside.into_action().is_err());
    }
}
