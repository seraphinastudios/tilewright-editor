// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What a terrain edit would do to the tiles terrain transitions derive:
//! a what-if [`TerrainSource`] (the committed plane with the edit's planned
//! cells applied), World's own resolver run over it, and the result
//! compared with the committed resolution. Nothing here writes, and World
//! is used only through its public resolver (World FORMAT.md, section 13).

use crate::{
    PreparedPreview, PreviewCatalog, PreviewError, ReadyResources, SelectionKey, failure,
    prepare::{rank, texture},
};
use std::collections::{BTreeMap, BTreeSet};
use tilewright_render_world::{WorldObject, WorldView};
use tilewright_scene::{Layer, Quad, SemanticId};
use tilewright_source::{CHUNK_SIZE, Grid, Plane, TerrainSource, Transitions, World};

/// A tile of an edit's area: its row, its column and its index in its
/// chunk, so a set of them is in row-major order.
type AreaTile = (i64, i64, usize);

/// A place in a scene's draw order: `(depth, painter order)`.
type Slot = (i16, u32);

/// Tiles along a chunk's side, and in a chunk.
const SIDE: i64 = CHUNK_SIZE as i64;
const CELLS: usize = (CHUNK_SIZE as usize) * (CHUNK_SIZE as usize);

/// The chunk holding plane tile `[x, y]` and the tile's row-major index in
/// it.
fn locate([x, y]: [i64; 2]) -> ((i64, i64), usize) {
    let (cx, cy) = (x.div_euclid(SIDE), y.div_euclid(SIDE));
    // Both remainders are below the chunk side.
    let index = usize::try_from(y.rem_euclid(SIDE) * SIDE + x.rem_euclid(SIDE)).unwrap_or(0);
    ((cx, cy), index)
}

fn inside(bounds: [i64; 4], [x, y]: [i64; 2]) -> bool {
    // `validate_bounds` keeps both sums in range for a prepared view.
    x >= bounds[0]
        && y >= bounds[1]
        && bounds[0].checked_add(bounds[2]).is_some_and(|end| x < end)
        && bounds[1].checked_add(bounds[3]).is_some_and(|end| y < end)
}

/// An empty ground grid.
fn empty_grid() -> Grid {
    Grid {
        palette: Vec::new(),
        cells: vec![0; CELLS],
    }
}

/// Set row-major cell `index` of `grid` to `value`, adding the value to the
/// palette when the grid does not list it yet.
fn set_cell(grid: &mut Grid, index: usize, value: Option<&str>) {
    if grid.cells.len() < CELLS {
        grid.cells.resize(CELLS, 0);
    }
    let cell = match value {
        None => 0,
        Some(value) => {
            let at = grid
                .palette
                .iter()
                .position(|entry| entry == value)
                .unwrap_or_else(|| {
                    grid.palette.push(value.to_owned());
                    grid.palette.len() - 1
                });
            // A chunk has fewer distinct values than u16 holds.
            u16::try_from(at + 1).unwrap_or(u16::MAX)
        }
    };
    grid.cells[index] = cell;
}

/// The committed plane with one ground grid's planned cells applied: what
/// the plane would be after the edit, for World's resolver. Only the
/// chunks the edit touches are copied; every other chunk is read from the
/// plane. A planned value in a chunk that does not exist creates it, as a
/// paint does; the empty value never does, as an erase never does
/// (decisions/0014-erase.md), and the planner leaves such cells out.
pub struct WhatIf<'a> {
    plane: &'a Plane,
    layer: i32,
    chunks: BTreeMap<(i64, i64), Vec<Grid>>,
}

impl<'a> WhatIf<'a> {
    /// `plane`'s layer `layer` with each of `cells` on ground grid `ground`
    /// (of `ground_layers`) set to `value`.
    #[must_use]
    pub fn new(
        plane: &'a Plane,
        layer: i32,
        ground_layers: usize,
        ground: usize,
        value: Option<&str>,
        cells: &[[i64; 2]],
    ) -> Self {
        let mut chunks: BTreeMap<(i64, i64), Vec<Grid>> = BTreeMap::new();
        for &cell in cells {
            let ((cx, cy), index) = locate(cell);
            let grids = match chunks.entry((cx, cy)) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    match (plane.chunks.get(&(layer, cx, cy)), value) {
                        (Some(chunk), _) => entry.insert(chunk.ground.clone()),
                        (None, Some(_)) => entry.insert(Vec::new()),
                        (None, None) => continue,
                    }
                }
            };
            while grids.len() < ground_layers.max(ground + 1) {
                grids.push(empty_grid());
            }
            set_cell(&mut grids[ground], index, value);
        }
        Self {
            plane,
            layer,
            chunks,
        }
    }

    /// The chunks the edit touches, by `(cx, cy)`.
    pub fn edited(&self) -> impl Iterator<Item = (i64, i64)> + '_ {
        self.chunks.keys().copied()
    }
}

impl TerrainSource for WhatIf<'_> {
    fn chunk_ground(&self, layer: i32, cx: i64, cy: i64) -> Option<&[Grid]> {
        if layer == self.layer
            && let Some(grids) = self.chunks.get(&(cx, cy))
        {
            return Some(grids);
        }
        self.plane.chunk_ground(layer, cx, cy)
    }
}

/// A source that reads one chunk's own ground from `ground` and every
/// other chunk from `inner`: the what-if plane with that chunk's hand
/// overrides taken out, to learn what the rules alone would draw there.
struct Stripped<'a> {
    inner: &'a WhatIf<'a>,
    at: (i32, i64, i64),
    ground: Vec<Grid>,
}

impl TerrainSource for Stripped<'_> {
    fn chunk_ground(&self, layer: i32, cx: i64, cy: i64) -> Option<&[Grid]> {
        if (layer, cx, cy) == self.at {
            Some(&self.ground)
        } else {
            self.inner.chunk_ground(layer, cx, cy)
        }
    }
}

/// A terrain edit, as its planner gives it: the plane, layer and ground
/// grid it writes, the value (`None` erases) and the cells it changes.
#[derive(Clone, Copy, Debug)]
pub struct TerrainEdit<'a> {
    pub plane: &'a str,
    pub layer: i32,
    pub grid: &'a str,
    pub value: Option<&'a str>,
    pub cells: &'a [[i64; 2]],
}

/// A derived tile the edit changes: on ground grid `grid` at plane tile
/// `[x, y]`, the tile World resolves now and after the edit (`None` for
/// no tile).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DerivedChange {
    pub grid: String,
    pub at: [i64; 2],
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A hand override in the edit's area: a tile stored on a grid
/// transitions draw into (`grid`, at `[x, y]`), which wins over the rules
/// there, where the rules alone would draw `rule` after the edit (`None`
/// for nothing). It is stale: a repaint or an erase does not remove it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaleOverride {
    pub grid: String,
    pub at: [i64; 2],
    pub stored: String,
    pub rule: Option<String>,
}

/// What an edit of the transitions' terrain layer does to the derived
/// tiles inside a view. Both lists are in row-major tile order, then
/// ground-layer order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TransitionPreview {
    /// The derived tiles inside the view whose resolved tile changes.
    pub changes: Vec<DerivedChange>,
    /// The hand overrides inside the view and the edit's area that differ
    /// from what the rules would draw after the edit.
    pub overrides: Vec<StaleOverride>,
}

impl TransitionPreview {
    /// The tiles with at least one changed derived tile.
    #[must_use]
    pub fn changed_tiles(&self) -> BTreeSet<[i64; 2]> {
        self.changes.iter().map(|change| change.at).collect()
    }
}

/// The tiles within one tile of any of `cells` inside the view `bounds`,
/// by chunk: the only tiles an edit of `cells` can change.
fn edit_area(cells: &[[i64; 2]], bounds: [i64; 4]) -> BTreeMap<(i64, i64), BTreeSet<AreaTile>> {
    let mut area: BTreeMap<(i64, i64), BTreeSet<AreaTile>> = BTreeMap::new();
    for &[x, y] in cells {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (Some(nx), Some(ny)) = (x.checked_add(dx), y.checked_add(dy)) else {
                    continue;
                };
                if !inside(bounds, [nx, ny]) {
                    continue;
                }
                let (chunk, index) = locate([nx, ny]);
                // Row-major order within the chunk: row, column, index.
                area.entry(chunk).or_default().insert((ny, nx, index));
            }
        }
    }
    area
}

/// What `edit` would do to the derived tiles inside the view `bounds` of
/// `world`, from World's resolver run over the what-if plane
/// ([`WhatIf`]) and over the committed plane. `None` when the profile has
/// no transitions, the edit's grid is not their terrain layer, or the
/// plane does not exist.
///
/// A tile's resolved tiles depend only on the terrain of the tile and its
/// eight neighbours and on its own stored tiles, so only tiles within one
/// tile of a planned cell can change: the edit's area. Only the chunks
/// holding the area's tiles inside the view are resolved, each once on
/// each plane (and once more, with its overrides taken out, when the area
/// holds an override in it); tiles outside the view are neither resolved
/// nor reported.
#[must_use]
pub fn transition_preview(
    world: &World,
    bounds: [i64; 4],
    edit: &TerrainEdit<'_>,
) -> Option<TransitionPreview> {
    let profile = world.profile();
    let transitions: &Transitions = profile.transitions.as_deref()?;
    let terrain = transitions.terrain_layer();
    if profile.ground_layers.get(terrain).map(String::as_str) != Some(edit.grid) {
        return None;
    }
    let plane = world.planes().get(edit.plane)?;
    let ground_layers = profile.ground_layers.len();
    let what_if = WhatIf::new(
        plane,
        edit.layer,
        ground_layers,
        terrain,
        edit.value,
        edit.cells,
    );
    let area = edit_area(edit.cells, bounds);
    // The ground layers transitions draw into: only they hold derived
    // tiles, and only a tile stored there can override a rule. A tile on
    // any other ground layer (a hand-placed decoration) is left alone.
    let outputs: BTreeSet<usize> = transitions
        .transitions()
        .iter()
        .map(tilewright_source::transitions::Transition::layer)
        .filter(|&g| g != terrain && g < ground_layers)
        .collect();
    let mut changes = Vec::new();
    let mut overrides = Vec::new();
    for (&(cx, cy), tiles) in &area {
        let before = transitions.resolve_chunk(plane, edit.layer, cx, cy);
        let after = transitions.resolve_chunk(&what_if, edit.layer, cx, cy);
        for &(y, x, index) in tiles {
            for &g in &outputs {
                let (old, new) = (before.value(g, index), after.value(g, index));
                if old != new {
                    changes.push(DerivedChange {
                        grid: profile.ground_layers[g].clone(),
                        at: [x, y],
                        before: old.map(str::to_owned),
                        after: new.map(str::to_owned),
                    });
                }
            }
        }
        // Hand overrides: tiles stored on the output grids. The edit leaves
        // them as they are, so the what-if chunk holds the committed ones.
        let Some(own) = what_if.chunk_ground(edit.layer, cx, cy) else {
            continue;
        };
        let stored = |g: usize, index: usize| own.get(g).and_then(|grid| grid.value(index));
        if !tiles
            .iter()
            .any(|&(_, _, index)| outputs.iter().any(|&g| stored(g, index).is_some()))
        {
            continue;
        }
        let stripped = Stripped {
            inner: &what_if,
            at: (edit.layer, cx, cy),
            ground: own
                .iter()
                .enumerate()
                .map(|(g, grid)| {
                    if g == terrain {
                        grid.clone()
                    } else {
                        empty_grid()
                    }
                })
                .collect(),
        };
        let rules = transitions.resolve_chunk(&stripped, edit.layer, cx, cy);
        for &(y, x, index) in tiles {
            for &g in &outputs {
                let Some(value) = stored(g, index) else {
                    continue;
                };
                let rule = rules.value(g, index);
                if rule != Some(value) {
                    overrides.push(StaleOverride {
                        grid: profile.ground_layers[g].clone(),
                        at: [x, y],
                        stored: value.to_owned(),
                        rule: rule.map(str::to_owned),
                    });
                }
            }
        }
    }
    // Row-major over the whole view, then ground-layer order, whichever
    // chunk a tile is in.
    let ground = |grid: &str| profile.ground_layers.iter().position(|g| g == grid);
    changes.sort_by_key(|change| (change.at[1], change.at[0], ground(&change.grid)));
    overrides.sort_by_key(|stale| (stale.at[1], stale.at[0], ground(&stale.grid)));
    Some(TransitionPreview { changes, overrides })
}

impl PreparedPreview {
    /// Ghosts of the derived tiles `ghosts` would draw: for each
    /// `(grid, [x, y], proto)`, the prototype's own art compiled by the
    /// shared renderer with this frame's camera, height field and stretch
    /// on the grid's render layer (so a tile that has no quad in this
    /// frame yet gets its projected shape too), unpickable, in `tint`.
    ///
    /// Each ghost takes its place in the World's draw order the way
    /// [`PreparedPreview::cell_slots`] places a cell: the World's terrain,
    /// then the ghosts, then the World's placed objects are compiled
    /// together with the shared renderer, and each ghost quad draws directly
    /// after the last World quad drawn before it (equal order keys keep list
    /// order, so after the tile it replaces), and before anything the World
    /// draws later: whatever the renderer would draw over the real tile,
    /// such as a lifted nearer tile, a higher ground layer or an object,
    /// covers it. A ghost before every World quad draws first. Nothing is
    /// projected or ordered here.
    ///
    /// The ghosts' art is held by this preview's resources until the next
    /// call, which first lets it go.
    ///
    /// Refused when a prototype has no loaded art, a grid is not a ground
    /// layer, or the ghosts cannot be compiled within the scene limits; the
    /// caller then marks the tiles instead.
    pub fn ghost_quads(
        &self,
        world: &World,
        catalog: &PreviewCatalog,
        cache: &ReadyResources,
        ghosts: &[(&str, [i64; 2], &str)],
        tint: [f32; 4],
    ) -> Result<Vec<Quad>, PreviewError> {
        // Only the current plan's ghosts hold art: an earlier plan's, or a
        // plan refused below, holds none.
        self.art
            .pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        if ghosts.is_empty() {
            return Ok(Vec::new());
        }
        let profile = world.profile();
        let ground_rank = |grid: &str| -> Result<u16, PreviewError> {
            if !profile.ground_layers.iter().any(|name| name == grid) {
                return Err(failure(format!("ghost grid {grid} is not a ground layer")));
            }
            rank(world, grid)
        };
        let inputs = &self.slot_inputs;
        let offset = inputs
            .world_view
            .objects
            .iter()
            .map(|object| object.semantic_id.0)
            .max()
            .unwrap_or(0);
        let (ground, placed) = inputs.world_view.objects.split_at(inputs.terrain);
        let mut objects = ground.to_vec();
        let mut pinned = Vec::new();
        for (index, &(grid, at, proto)) in ghosts.iter().enumerate() {
            let (texture, anchor, art) = texture(catalog, cache, &self.art, proto, true)?;
            pinned.push((texture, art));
            let id = u32::try_from(index + 1)
                .ok()
                .and_then(|index| offset.checked_add(index))
                .ok_or_else(|| failure("ghost identity overflow"))?;
            objects.push(WorldObject::new(
                SemanticId(id),
                inputs.turn.tile(at)?,
                ground_rank(grid)?,
                anchor,
                texture,
            ));
        }
        objects.extend_from_slice(placed);
        let view = WorldView {
            objects,
            ..inputs.cell_view.clone()
        };
        let doubled = tilewright_scene::SceneLimits {
            maximum_quads: inputs.limits.maximum_quads.saturating_mul(2),
            maximum_raster_samples: inputs.limits.maximum_raster_samples.saturating_mul(2),
            ..inputs.limits
        };
        let combined = tilewright_render_world::compile(&view, doubled)
            .map_err(|error| failure(error.to_string()))?;
        // A World quad is the same (identity, part) in both scenes.
        let in_world: BTreeMap<(SemanticId, u16), Slot> = self
            .scene
            .quads()
            .iter()
            .map(|quad| {
                (
                    (quad.semantic_id, quad.part),
                    (quad.depth, quad.painter_order),
                )
            })
            .collect();
        // Scene quads are stored in draw order.
        let mut last: Option<Slot> = None;
        let mut quads = Vec::new();
        for quad in combined.quads() {
            if quad.semantic_id.0 > offset {
                let (depth, painter_order) = last.unwrap_or((quad.depth.saturating_sub(1), 0));
                quads.push(Quad {
                    color: tint,
                    grayscale: 0.0,
                    glow: None,
                    pickable: false,
                    layer: Layer::World,
                    depth,
                    painter_order,
                    ..*quad
                });
            } else if let Some(slot) = in_world.get(&(quad.semantic_id, quad.part)) {
                last = Some(*slot);
            }
        }
        if quads.len() > inputs.limits.maximum_quads {
            return Err(failure("ghost quads exceed the scene limits"));
        }
        // This preview's resources now hold the ghosts' art, so a frame that
        // draws them never loses it to unloading.
        let mut pins = self
            .art
            .pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // The current plan's ghosts only: an earlier plan's art is let go.
        *pins = pinned
            .into_iter()
            .map(|(texture, art)| (texture.id.0, (texture, art)))
            .collect();
        Ok(quads)
    }

    /// Unpickable copies of this frame's World quads of the derived tiles
    /// `tiles` (`(grid, [x, y])`), in `tint`, each in its own quad's place
    /// in the draw order, so it draws directly over the tile it copies: the
    /// tiles an edit takes away.
    #[must_use]
    pub fn tile_copies(&self, tiles: &BTreeSet<(String, [i64; 2])>, tint: [f32; 4]) -> Vec<Quad> {
        if tiles.is_empty() {
            return Vec::new();
        }
        self.scene
            .quads()
            .iter()
            .filter(|quad| {
                matches!(
                    self.picks.get(&quad.semantic_id),
                    Some(SelectionKey::Cell { grid, x, y, .. })
                        if tiles.contains(&(grid.clone(), [*x, *y]))
                )
            })
            .map(|quad| Quad {
                color: tint,
                grayscale: 0.0,
                glow: None,
                pickable: false,
                layer: Layer::World,
                ..*quad
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_handles_negative_tiles() {
        assert_eq!(locate([-1, -1]), ((-1, -1), CELLS - 1));
        assert_eq!(locate([32, 0]), ((1, 0), 0));
        assert_eq!(locate([5, 2]), ((0, 0), 2 * 32 + 5));
    }

    #[test]
    fn set_cell_reuses_and_extends_the_palette() {
        let mut grid = empty_grid();
        set_cell(&mut grid, 3, Some("sand"));
        set_cell(&mut grid, 4, Some("sand"));
        set_cell(&mut grid, 5, Some("grass"));
        assert_eq!(grid.palette, ["sand", "grass"]);
        assert_eq!(&grid.cells[3..6], &[1, 1, 2]);
        set_cell(&mut grid, 3, None);
        assert_eq!(grid.value(3), None);
    }
}
