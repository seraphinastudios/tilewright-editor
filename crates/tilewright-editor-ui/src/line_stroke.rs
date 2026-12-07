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
//! press, and its bottom at the tile just across the line on its low side
//! ([`across`]) once the line has a direction. A tile without a map
//! chunk, or with a height outside the granted range, gives no sample and
//! the gesture is refused in words, as is a cliff whose low side is not
//! lower than its top.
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
    /// A cliff with its top shelf at `top`, sampled at the press, its
    /// low side being `drop`; its bottom is sampled just across the line
    /// ([`across`]) once the line has a direction.
    Cliff { top: i32, drop: Side },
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
    /// The height the release samples now from `world`, the committed
    /// World: a ramp's `to_height`, at the far end, or a cliff's `bottom`,
    /// at the tile just across the line from the pressed tile on its low
    /// side ([`across`]).
    ///
    /// # Errors
    /// In words: the gesture is still on the pressed tile; the sampled
    /// tile has no chunk or a height outside the range ([`sample`]); a
    /// cliff's low side is not lower than its top.
    pub fn far_height(&self, world: &World, catalog: &PreviewCatalog) -> Result<i32, String> {
        if self.is_point() {
            return Err(self.point_refusal().into());
        }
        match self.shape {
            LineShape::Ramp { .. } => sample(
                world,
                catalog,
                &self.plane,
                self.layer,
                self.to,
                Sample::RampEnd,
            ),
            LineShape::Cliff { top, drop } => {
                let at = across(self.from, self.to, drop).ok_or_else(|| {
                    "Cliff needs ground just across the line on its low side: there is no tile there."
                        .to_owned()
                })?;
                let bottom = sample(
                    world,
                    catalog,
                    &self.plane,
                    self.layer,
                    at,
                    Sample::CliffLow,
                )?;
                if bottom >= top {
                    let [x, y] = at;
                    return Err(format!(
                        "The low side is not lower than the top edge: tile ({x}, {y}), just across the line, stands at {bottom} and the top at {top}. Lower it first, or use Flatten."
                    ));
                }
                Ok(bottom)
            }
        }
    }
    /// The action the release records in `world`: the ramp with its end
    /// height, or the cliff with its bottom, sampled now
    /// ([`Self::far_height`]).
    ///
    /// # Errors
    /// The sample refused, in words.
    pub fn action(&self, world: &World, catalog: &PreviewCatalog) -> Result<Action, String> {
        let far = self.far_height(world, catalog)?;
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
                to_height: far,
                check_walkable,
                expected: self.expected,
            },
            LineShape::Cliff { top, drop } => Action::CliffHeights {
                plane: self.plane.clone(),
                layer: self.layer,
                from: self.from,
                to: self.to,
                radius: self.radius,
                drop,
                top,
                bottom: far,
                expected: self.expected,
            },
        })
    }
}

/// The tile just across a cliff's line from its pressed tile `from`, on
/// the low side `drop`, for the line from `from` toward `to` (frozen for
/// the desktop's Cliff tool; `decisions/0017-cliff.md`, amendment): of
/// the four side neighbours of `from`, those strictly on the `drop` side
/// by [`crate::cliff::low`]'s sign of `cross(to − from, n − from)`; of
/// those, the one farthest from the line (the largest `|cross|`); and of
/// a tie, which only a 45° line has, the one farther along the line
/// toward `to` (the larger `(n − from)·(to − from)`). The two tied
/// neighbours of a 45° line always differ there, so the rule picks
/// exactly one tile for every line. `None` when `from` is `to` (no line)
/// or any neighbour of `from` would leave the `i64` range (no such tile
/// can hold ground).
#[must_use]
pub fn across(from: [i64; 2], to: [i64; 2], drop: Side) -> Option<[i64; 2]> {
    let dx = i128::from(to[0]) - i128::from(from[0]);
    let dy = i128::from(to[1]) - i128::from(from[1]);
    if dx == 0 && dy == 0 {
        return None;
    }
    let mut candidates = Vec::with_capacity(4);
    for [nx, ny] in [[0_i64, -1], [1, 0], [0, 1], [-1, 0]] {
        let tile = [from[0].checked_add(nx)?, from[1].checked_add(ny)?];
        let cross = dx * i128::from(ny) - dy * i128::from(nx);
        let low = match drop {
            Side::Left => cross < 0,
            Side::Right => cross > 0,
        };
        let along = dx * i128::from(nx) + dy * i128::from(ny);
        if low {
            candidates.push((cross.abs(), along, tile));
        }
    }
    candidates
        .into_iter()
        .max_by_key(|&(distance, along, _)| (distance, along))
        .map(|(_, _, tile)| tile)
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
    /// A cliff's bottom, just across the line ([`across`]).
    CliffLow,
    /// A point of a road drawn with a road style that has heights, at its
    /// click ([`crate::road`]).
    RoadPoint,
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
        Sample::CliffLow => ("Cliff", "ground just across the line", ""),
        Sample::RoadPoint => ("Road", "a point", "click"),
    };
    let height = world
        .planes()
        .get(plane)
        .and_then(|found| crate::heights::cell_height(found, layer, x, y))
        .ok_or_else(|| {
            if what == Sample::CliffLow {
                format!(
                    "Cliff needs ground just across the line on its low side: tile ({x}, {y}) has no map chunk."
                )
            } else {
                format!("{tool} needs {tile} with ground: tile ({x}, {y}) has no map chunk.")
            }
        })?;
    if what == Sample::CliffLow && !grant.contains(height) {
        return Err(format!(
            "Cliff refused: tile ({x}, {y}), just across the line on its low side, has height {height}, outside the granted range {} to {}; draw the cliff where the low side is inside it.",
            grant.min, grant.max
        ));
    }
    if !grant.contains(height) {
        return Err(format!(
            "{tool} refused: tile ({x}, {y}) has height {height}, outside the granted range {} to {}; {verb} on a tile inside it.",
            grant.min, grant.max
        ));
    }
    Ok(height)
}
