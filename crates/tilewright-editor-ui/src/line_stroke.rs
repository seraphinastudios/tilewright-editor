// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Sculpt mode's Ramp and Cliff gestures: press on one tile, drag, and
//! release on another. Unlike a brush stroke, which collects every cell the
//! pointer passes, the gesture keeps only its two ends; the engine draws
//! the corridor of the brush radius between them
//! ([`crate::ramp`], [`crate::cliff`]). Local input only: the release
//! becomes one [`Action::RampHeights`] or [`Action::CliffHeights`], which
//! the session dispatches like every edit (`docs/OFFLINE-PROTOTYPE.md`,
//! "Sculpt mode").
//!
//! The heights are sampled from the committed World, as Flatten samples
//! its target ([`crate::sculpt::flatten_target`]): a Ramp's start height
//! at the press and its end height at the release; a Cliff's top at the
//! press, with its bottom the top less the sculpt step. A tile without a
//! map chunk, or with a height outside the granted range, gives no sample
//! and the gesture is refused in words.
use tilewright_editor_preview::PreviewCatalog;
use tilewright_source::World;

use crate::Action;
use crate::cliff::Side;

/// What a gesture's release records besides its two ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineShape {
    /// A ramp from `from_height`, sampled at the press, to the height
    /// sampled at the release; `check_walkable` is the Keep walkable
    /// toggle at the press (the action's `check_walkable`).
    Ramp {
        from_height: i32,
        check_walkable: bool,
    },
    /// A cliff with shelves at `top`, sampled at the press, and `bottom`,
    /// the low side being `drop`.
    Cliff { top: i32, bottom: i32, drop: Side },
}

/// One Ramp or Cliff gesture from press to release: where it started and
/// where the pointer is now, on one ground grid's exact cell mask.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LineStroke {
    plane: String,
    layer: i32,
    grid: String,
    shape: LineShape,
    from: [i64; 2],
    to: [i64; 2],
    radius: u16,
    /// The committed World revision the author inspected at the press.
    expected: [u8; 32],
    /// The frame whose exact cell mask supplies this gesture's samples.
    generation: u64,
}

impl LineStroke {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin(
        plane: String,
        layer: i32,
        grid: String,
        shape: LineShape,
        at: [i64; 2],
        radius: u16,
        expected: [u8; 32],
        generation: u64,
    ) -> Self {
        Self {
            plane,
            layer,
            grid,
            shape,
            from: at,
            to: at,
            radius,
            expected,
            generation,
        }
    }
    /// Move the gesture's far end to `cell`.
    pub(crate) fn reach(&mut self, cell: [i64; 2]) {
        self.to = cell;
    }
    pub fn plane(&self) -> &str {
        &self.plane
    }
    pub fn layer(&self) -> i32 {
        self.layer
    }
    /// The ground grid whose cell mask supplies the samples.
    pub fn grid(&self) -> &str {
        &self.grid
    }
    pub fn shape(&self) -> LineShape {
        self.shape
    }
    /// The pressed tile.
    pub fn from(&self) -> [i64; 2] {
        self.from
    }
    /// The tile the pointer is on now, or was on last over the map.
    pub fn to(&self) -> [i64; 2] {
        self.to
    }
    /// The brush radius at the press: the corridor's.
    pub fn radius(&self) -> u16 {
        self.radius
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    /// The committed World revision the gesture was begun against.
    pub fn expected(&self) -> [u8; 32] {
        self.expected
    }
    /// Whether the far end is still the pressed tile.
    pub fn is_point(&self) -> bool {
        self.from == self.to
    }
    /// Why a release on the pressed tile records nothing: a ramp and a
    /// cliff each need two different tiles.
    pub fn point_refusal(&self) -> &'static str {
        match self.shape {
            LineShape::Ramp { .. } => {
                "A ramp needs two tiles: press where it starts and release where it ends; nothing was prepared."
            }
            LineShape::Cliff { .. } => {
                "A cliff needs two tiles: press on one end of its top edge and release on the other; nothing was prepared."
            }
        }
    }
    /// The action the release records in `world`: the ramp, its end
    /// height sampled now, or the cliff.
    ///
    /// # Errors
    /// A ramp's end sample refused, in words.
    pub fn action(&self, world: &World, catalog: &PreviewCatalog) -> Result<Action, String> {
        Ok(match self.shape {
            LineShape::Ramp {
                from_height,
                check_walkable,
            } => Action::RampHeights {
                plane: self.plane.clone(),
                layer: self.layer,
                from: self.from,
                to: self.to,
                radius: self.radius,
                from_height,
                to_height: sample(
                    world,
                    catalog,
                    &self.plane,
                    self.layer,
                    self.to,
                    Sample::RampEnd,
                )?,
                check_walkable,
                expected: self.expected,
            },
            LineShape::Cliff { top, bottom, drop } => Action::CliffHeights {
                plane: self.plane.clone(),
                layer: self.layer,
                from: self.from,
                to: self.to,
                radius: self.radius,
                drop,
                top,
                bottom,
                expected: self.expected,
            },
        })
    }
}

/// The other side: what I switches a cliff's low side to.
#[must_use]
pub const fn other_side(side: Side) -> Side {
    match side {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    }
}

/// Which height a gesture samples, for the words of a refusal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sample {
    /// A ramp's start, at the press.
    RampStart,
    /// A ramp's end, at the release.
    RampEnd,
    /// A cliff's top, at the press.
    CliffTop,
}

/// The committed height of plane tile `[x, y]` of `layer` in `world`, for
/// the gesture end `what`. Refused, with words for the person, without
/// `editing.heights`, on a tile whose chunk does not exist (there is no
/// height to sample), and on a tile whose height is outside the granted
/// range: the edit would be refused, and clamping it into the range would
/// record a height nobody pointed at. Flatten refuses its start tile the
/// same way ([`crate::sculpt::flatten_target`]).
///
/// # Errors
/// The refusal's words.
pub fn sample(
    world: &World,
    catalog: &PreviewCatalog,
    plane: &str,
    layer: i32,
    [x, y]: [i64; 2],
    what: Sample,
) -> Result<i32, String> {
    let grant = crate::sculpt::granted(catalog).map_err(|error| error.message().to_owned())?;
    let (tool, tile, verb) = match what {
        Sample::RampStart => ("Ramp", "a starting tile", "start"),
        Sample::RampEnd => ("Ramp", "an end tile", "end"),
        Sample::CliffTop => ("Cliff", "a starting tile", "start"),
    };
    let height = world
        .planes()
        .get(plane)
        .and_then(|found| crate::heights::cell_height(found, layer, x, y))
        .ok_or_else(|| {
            format!("{tool} needs {tile} with ground: tile ({x}, {y}) has no map chunk.")
        })?;
    if !grant.contains(height) {
        return Err(format!(
            "{tool} refused: tile ({x}, {y}) has height {height}, outside the granted range {} to {}; {verb} on a tile inside it.",
            grant.min, grant.max
        ));
    }
    Ok(height)
}
