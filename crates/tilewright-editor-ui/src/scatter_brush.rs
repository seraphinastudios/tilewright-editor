// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Place mode's object scatter brush: one press-drag-release over the map,
//! which leaves this module as a single [`Action::ScatterObjects`]
//! (`decisions/0026-scatter-objects.md`). Local input only, like
//! [`crate::area_erase`]: it collects the covered cells with the footprint,
//! view clipping and cell cap of a brush stroke, and the session plans,
//! refuses and prepares the scatter.
use crate::brush::{Brush, Covered};
use crate::{Action, tools::ToolError};
use tilewright_editor_preview::ObjectScatter;

/// One object scatter gesture from press to release.
#[derive(Clone, Debug)]
pub struct ScatterBrush {
    plane: String,
    layer: i32,
    /// What it scatters and the seed, both fixed at the press.
    scatter: ObjectScatter,
    seed: u32,
    /// The committed World revision the press was made against.
    expected: [u8; 32],
    /// The frame whose exact cell mask supplies the samples.
    generation: u64,
    covered: Covered,
}

impl ScatterBrush {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin(
        plane: String,
        layer: i32,
        (scatter, seed): (ObjectScatter, u32),
        brush: Brush,
        expected: [u8; 32],
        generation: u64,
        bounds: [i64; 4],
    ) -> Self {
        Self {
            plane,
            layer,
            scatter,
            seed,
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
    /// The settings its action records.
    pub fn scatter(&self) -> &ObjectScatter {
        &self.scatter
    }
    pub fn seed(&self) -> u32 {
        self.seed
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
    /// The one action the release records.
    pub(crate) fn into_action(self) -> Result<Action, ToolError> {
        if self.is_empty() {
            return Err(ToolError("The scatter covered no editable cell"));
        }
        Ok(Action::ScatterObjects {
            plane: self.plane,
            layer: self.layer,
            cells: self.covered.into_cells(),
            scatter: self.scatter,
            seed: self.seed,
            expected: self.expected,
        })
    }
}
