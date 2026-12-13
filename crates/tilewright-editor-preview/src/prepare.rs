// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{
    Placement, PreparedPreview, PreviewCatalog, PreviewDiagnostic, PreviewError, PreviewLimits,
    ReadyResources, SelectionKey, ViewSpec, failure, hash,
    loader::{MemoryResources, PreparedResources},
    placeholder::Placeholders,
    reach::{self, Art},
    validate_bounds,
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{Anchor, HeightField, TextureRef, WorldObject, WorldView};
use tilewright_scene::{Digest256, SemanticId};
use tilewright_source::{CHUNK_SIZE, World};

// Preserve source insertion order independently of sorted semantic-ID allocation.
type SceneObjects = BTreeMap<SelectionKey, (usize, WorldObject)>;

fn global(chunk: i64, local: u16) -> Result<i64, PreviewError> {
    chunk
        .checked_mul(i64::from(CHUNK_SIZE))
        .and_then(|v| v.checked_add(i64::from(local)))
        .ok_or_else(|| failure("chunk coordinate overflow"))
}
/// The first and last chunk coordinates under `bounds`, which
/// [`validate_bounds`] has checked.
fn chunk_span(bounds: [i64; 4]) -> ([i64; 2], [i64; 2]) {
    let side = i64::from(CHUNK_SIZE);
    (
        [bounds[0].div_euclid(side), bounds[1].div_euclid(side)],
        [
            (bounds[0] + bounds[2] - 1).div_euclid(side),
            (bounds[1] + bounds[3] - 1).div_euclid(side),
        ],
    )
}
fn inside(bounds: [i64; 4], x: i64, y: i64) -> bool {
    x >= bounds[0] && y >= bounds[1] && x < bounds[0] + bounds[2] && y < bounds[1] + bounds[3]
}
pub(crate) fn rank(world: &World, name: &str) -> Result<u16, PreviewError> {
    world
        .profile()
        .render_layer_index(name)
        .and_then(|n| u16::try_from(n).ok())
        .ok_or_else(|| failure(format!("unsupported render layer: {name}")))
}
/// The ready art of mapped `proto`, with its loaded art (from the view's
/// own when it draws it, else as loaded now), for ghosts: refused when the
/// art is unmapped, not loaded or broken.
pub(crate) fn texture(
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    prepared: &PreparedResources,
    proto: &str,
    ground: bool,
) -> Result<(TextureRef, Anchor, crate::loader::Art), PreviewError> {
    let (texture, anchor, _) = mapped(catalog, cache, proto, ground)?
        .ok_or_else(|| failure(format!("unmapped rendered prototype: {proto}")))?;
    let art = match prepared.drawn.get(&texture.id.0) {
        Some((_, art)) => art.clone(),
        None => cache
            .art_of([&texture.id.0])
            .0
            .remove(&texture.id.0)
            .ok_or_else(|| failure(format!("art of {proto} is not loaded or is broken")))?,
    };
    Ok((texture, anchor, art))
}
/// The ready art of `proto` under `catalog`, with its anchor and
/// placement, `None` when the catalog does not map it.
fn mapped(
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    proto: &str,
    ground: bool,
) -> Result<Option<(TextureRef, Anchor, Placement)>, PreviewError> {
    let Some(entry) = catalog.prototypes.get(proto) else {
        return Ok(None);
    };
    let (name, anchor) = (&entry.resource, &entry.anchor);
    if ground && *anchor != Anchor::Ground {
        return Err(failure(format!(
            "terrain prototype {proto} requires ground anchor"
        )));
    }
    let texture = cache
        .textures
        .get(name)
        .copied()
        .ok_or_else(|| failure("missing ready resource"))?;
    Ok(Some((texture, *anchor, entry.placement)))
}
/// Where each cell of the cell scene falls in the World scene's draw order,
/// as the shared renderer orders it. The World's terrain objects, then the
/// cell reference objects, then the World's placed objects are compiled
/// together into one scene that is only read, never drawn. A cell has the
/// order key of its tile's ground, so it sorts after that tile's terrain
/// (equal keys keep list order) and before any placed object with an equal
/// key, such as an object on the grid's own ground render layer; objects on
/// that tile are therefore always drawn after the cell, as after the
/// terrain. A cell's slot is the `(depth, painter order)` of the last drawn
/// World quad before it, or `None` when no World quad comes before it, so
/// empty cells get a real slot too. Nothing is projected or ordered here;
/// the renderer's own compile does both. `None` when the combined scene
/// cannot be compiled within twice the scene limits.
pub(crate) fn cell_slots(
    world: &tilewright_scene::SceneBundle,
    inputs: &SlotInputs,
) -> Option<crate::CellSlots> {
    let SlotInputs {
        world_objects,
        terrain,
        cell_view,
        limits,
    } = inputs;
    let offset = world_objects
        .iter()
        .map(|object| object.semantic_id.0)
        .max()
        .unwrap_or(0);
    let (ground, placed) = world_objects.split_at(*terrain);
    let mut objects = ground.to_vec();
    for cell in &cell_view.objects {
        objects.push(WorldObject {
            semantic_id: SemanticId(offset.checked_add(cell.semantic_id.0)?),
            ..cell.clone()
        });
    }
    objects.extend_from_slice(placed);
    let combined = WorldView {
        objects,
        ..cell_view.clone()
    };
    let doubled = tilewright_scene::SceneLimits {
        maximum_quads: limits.maximum_quads.saturating_mul(2),
        maximum_raster_samples: limits.maximum_raster_samples.saturating_mul(2),
        ..*limits
    };
    let ordered = tilewright_render_world::compile(&combined, doubled).ok()?;
    // A World quad is the same (identity, part) in both scenes.
    let in_world: BTreeMap<(SemanticId, u16), (i16, u32)> = world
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
    let mut last = None;
    let mut slots = BTreeMap::new();
    for quad in ordered.quads() {
        if quad.semantic_id.0 > offset {
            slots
                .entry(SemanticId(quad.semantic_id.0 - offset))
                .or_insert(last);
        } else if let Some(slot) = in_world.get(&(quad.semantic_id, quad.part)) {
            last = Some(*slot);
        }
    }
    Some(slots)
}

/// How many leading `objects` are terrain. Terrain is inserted before
/// placed objects, so `identified` lists it first; the cell slots rely on
/// that split, so it is checked rather than assumed.
fn terrain_prefix(
    objects: &[WorldObject],
    picks: &BTreeMap<SemanticId, SelectionKey>,
) -> Result<usize, PreviewError> {
    let is_terrain = |object: &WorldObject| {
        matches!(
            picks.get(&object.semantic_id),
            Some(SelectionKey::Cell { .. })
        )
    };
    let terrain = objects
        .iter()
        .take_while(|object| is_terrain(object))
        .count();
    if objects[terrain..].iter().any(is_terrain) {
        return Err(failure("terrain objects must precede placed objects"));
    }
    Ok(terrain)
}

/// What [`cell_slots`] needs, kept with a prepared scene until an overlay
/// first asks for the slots.
pub(crate) struct SlotInputs {
    /// The World scene's objects: `terrain` terrain objects, then the placed
    /// objects.
    pub(crate) world_objects: Vec<WorldObject>,
    pub(crate) terrain: usize,
    pub(crate) cell_view: WorldView,
    pub(crate) limits: tilewright_scene::SceneLimits,
}

fn identified(
    objects: SceneObjects,
) -> Result<(Vec<WorldObject>, BTreeMap<SemanticId, SelectionKey>), PreviewError> {
    let mut ordered = Vec::with_capacity(objects.len());
    let mut picks = BTreeMap::new();
    for (index, (key, (sequence, mut object))) in objects.into_iter().enumerate() {
        let id = SemanticId(
            u32::try_from(index)
                .ok()
                .and_then(|v| v.checked_add(1))
                .ok_or_else(|| failure("semantic identity overflow"))?,
        );
        object.semantic_id = id;
        picks.insert(id, key);
        ordered.push((sequence, object));
    }
    ordered.sort_by_key(|(sequence, _)| *sequence);
    Ok((
        ordered.into_iter().map(|(_, object)| object).collect(),
        picks,
    ))
}
fn insert(
    objects: &mut SceneObjects,
    key: SelectionKey,
    object: WorldObject,
    limits: PreviewLimits,
) -> Result<(), PreviewError> {
    let sequence = objects.len();
    if sequence >= limits.maximum_objects || objects.insert(key, (sequence, object)).is_some() {
        return Err(failure("duplicate semantic key or object budget exceeded"));
    }
    Ok(())
}

/// Pure adaptation. No source reads or rendering callbacks occur here.
/// Refused when art the view draws is not loaded: callers with a source
/// root use [`crate::loader::prepare_view`], which loads it first. (A
/// catalog whose art fits the art budget is loaded whole at load.)
pub fn prepare(
    world: &World,
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    view: &ViewSpec,
    limits: PreviewLimits,
) -> Result<PreparedPreview, PreviewError> {
    let prepared = prepare_with(world, catalog, cache, view, limits)?;
    if let Some(id) = prepared.unloaded.first() {
        return Err(failure(format!(
            "art the view draws is not loaded ({}); use loader::prepare_view",
            cache.entries[id].path
        )));
    }
    Ok(prepared)
}

/// [`prepare`], also when art the view draws is not loaded: that art is
/// then in `unloaded`, and the prepared preview cannot draw it.
/// Checks `view` against the catalog, cache and world before preparing
/// it, and gives the renderer's ground rank count: the rank after the
/// last ground layer.
fn checked_view(
    world: &World,
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    view: &ViewSpec,
    limits: PreviewLimits,
) -> Result<u16, PreviewError> {
    validate_bounds(view.bounds, limits)?;
    if view.frame_revision == 0
        || cache.catalog_revision != catalog.revision()
        || catalog.profile() != (&world.profile().id, &world.profile().version)
        || view.camera.projection != crate::catalog::projection(world)
    {
        return Err(failure("preview profile, cache or generation mismatch"));
    }
    if view.plane != catalog.plane || view.layer != catalog.layer {
        return Err(failure("view plane/layer outside catalog scope"));
    }
    let profile = world.profile();
    let plane = world
        .planes()
        .get(&view.plane)
        .ok_or_else(|| failure("unknown plane"))?;
    if plane.chunks.len() > limits.maximum_chunks {
        return Err(failure("plane chunk budget exceeded"));
    }
    // The renderer's ground pass (top-down) holds the ranks below its
    // count, so it is the rank after the last ground layer. Render layers
    // the profile orders before a ground layer, such as a system layer
    // first (World FORMAT section 5), draw in that pass too, below the
    // ground ranked after them, as the render-layer order says.
    let mut ground_ranks = 0u16;
    for name in &profile.ground_layers {
        let next = rank(world, name)?
            .checked_add(1)
            .ok_or_else(|| failure("ground layer overflow"))?;
        ground_ranks = ground_ranks.max(next);
    }
    Ok(ground_ranks)
}

pub(crate) fn prepare_with(
    world: &World,
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    view: &ViewSpec,
    limits: PreviewLimits,
) -> Result<PreparedPreview, PreviewError> {
    let ground_ranks = checked_view(world, catalog, cache, view, limits)?;
    // The art known broken now; the art drawn is taken below, by Arc.
    let broken = cache.broken();
    let adapter = Adapter {
        world,
        catalog,
        cache,
        view,
        limits,
        broken: &broken,
    };
    let heights = adapter.heights()?;
    let mut objects = BTreeMap::new();
    let mut placeholders = Placeholders::new(
        view.camera.projection,
        catalog.resource_count(),
        limits.maximum_resource_bytes,
    );
    adapter.terrain(&mut objects, &mut placeholders)?;
    let placed = adapter.objects(&mut objects, &mut placeholders)?;
    let (objects, picks) = identified(objects)?;
    let terrain = terrain_prefix(&objects, &picks)?;
    let world_view_objects = objects.clone();
    let world_view = WorldView {
        revision: view.frame_revision,
        clock_millis: 0,
        camera: view.camera,
        clear_color: [0.04, 0.05, 0.07, 1.0],
        heights,
        stretch: crate::bend::preview_stretch(),
        ground_layer_ranks: ground_ranks,
        objects,
    };
    let scene = tilewright_render_world::compile(&world_view, limits.scene)
        .map_err(|e| failure(e.to_string()))?;
    let (cells, mut memory) = adapter.reference()?;
    placeholders.serve_from(&mut memory);
    let (objects, cell_picks) = identified(cells)?;
    let cell_view = WorldView {
        objects,
        ..world_view
    };
    let cell_scene = tilewright_render_world::compile(&cell_view, limits.scene)
        .map_err(|e| failure(e.to_string()))?;
    let diagnostics = diagnostics(&placeholders, placed, catalog.sets_footprints());
    // The art this view draws, held by the prepared view: only that art, so
    // the loaded art and what views hold stay near the budget.
    let used = std::mem::take(&mut placeholders.used);
    let (drawn, unloaded) = cache.held(&used);
    let resources = Arc::new(PreparedResources {
        own: memory,
        drawn,
        pins: std::sync::Mutex::default(),
    });
    Ok(PreparedPreview {
        scene,
        cell_scene,
        cell_slots: std::sync::OnceLock::new(),
        slot_inputs: SlotInputs {
            world_objects: world_view_objects,
            terrain,
            cell_view,
            limits: limits.scene,
        },
        unloaded,
        used,
        art: resources.clone(),
        resources,
        picks,
        cell_picks,
        source_revision: world.source_digest(),
        catalog_revision: catalog.revision(),
        frame_revision: view.frame_revision,
        diagnostics,
        project_art_resources: catalog.project_art_resources(),
    })
}

/// What preparing the placed objects found for the notes.
#[derive(Clone, Copy, Debug, Default)]
struct Placed {
    /// Placed objects that hold inventory.
    inventory: usize,
    /// Placed ground objects whose nonzero `z` was not drawn.
    ground_z: usize,
}

/// The preview's notes, and its findings about placeholder art. The note
/// on neutral effects names one-tile footprints only while no catalog
/// entry sets a footprint.
fn diagnostics(
    placeholders: &Placeholders,
    placed: Placed,
    footprints: bool,
) -> Vec<PreviewDiagnostic> {
    let message = if footprints {
        "Preview v1 uses neutral effects; profile fields are retained without inferred rendering behavior."
    } else {
        "Preview v1 uses neutral effects and one-tile footprints; profile fields are retained without inferred rendering behavior."
    };
    let mut diagnostics = vec![PreviewDiagnostic {
        code: "preview.effects-neutral",
        message: message.into(),
    }];
    diagnostics.extend(placeholders.findings());
    if placed.ground_z > 0 {
        let message = if placed.ground_z == 1 {
            "1 placed ground object has a nonzero z; the preview draws ground art on its tile and ignores z.".to_owned()
        } else {
            format!(
                "{} placed ground objects have a nonzero z; the preview draws ground art on its tile and ignores z.",
                placed.ground_z
            )
        };
        diagnostics.push(PreviewDiagnostic {
            code: "preview.ground-z-ignored",
            message,
        });
    }
    if placed.inventory > 0 {
        diagnostics.push(PreviewDiagnostic {
            code: "preview.inventory-retained",
            message: format!(
                "{} placed objects retain inventory; inventory is not a placed sprite.",
                placed.inventory
            ),
        });
    }
    diagnostics
}

struct Adapter<'a> {
    world: &'a World,
    catalog: &'a PreviewCatalog,
    cache: &'a ReadyResources,
    view: &'a ViewSpec,
    limits: PreviewLimits,
    /// Broken catalog art, by resource identity: why.
    broken: &'a BTreeMap<u64, String>,
}
impl Adapter<'_> {
    fn heights(&self) -> Result<HeightField, PreviewError> {
        let view = self.view;
        let profile = self.world.profile();
        let plane = &self.world.planes()[&view.plane];
        let base = i64::from(view.layer)
            .checked_mul(i64::from(profile.layer_height.unwrap_or(0)))
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| failure("stacked layer height outside renderer range"))?;
        // Include neighbour heights so the shared compiler computes boundary corners
        // from the same field as interior cells, rather than flattening view edges.
        let origin = [
            view.bounds[0]
                .checked_sub(1)
                .ok_or_else(|| failure("height origin overflow"))?,
            view.bounds[1]
                .checked_sub(1)
                .ok_or_else(|| failure("height origin overflow"))?,
        ];
        let width = u32::try_from(
            view.bounds[2]
                .checked_add(2)
                .ok_or_else(|| failure("height width overflow"))?,
        )
        .map_err(|_| failure("height width overflow"))?;
        let height = u32::try_from(
            view.bounds[3]
                .checked_add(2)
                .ok_or_else(|| failure("height height overflow"))?,
        )
        .map_err(|_| failure("height height overflow"))?;
        let height_count = usize::try_from(u64::from(width) * u64::from(height))
            .map_err(|_| failure("height budget overflow"))?;
        if height_count > tilewright_render_world::MAXIMUM_HEIGHT_FIELD_CELLS {
            return Err(failure("height budget exceeded"));
        }
        let mut heights = Vec::with_capacity(height_count);
        for row in 0..height {
            for column in 0..width {
                let x = origin[0]
                    .checked_add(i64::from(column))
                    .ok_or_else(|| failure("height coordinate overflow"))?;
                let y = origin[1]
                    .checked_add(i64::from(row))
                    .ok_or_else(|| failure("height coordinate overflow"))?;
                let index = usize::try_from(y.rem_euclid(32) * 32 + x.rem_euclid(32))
                    .map_err(|_| failure("height index overflow"))?;
                let h = plane
                    .chunks
                    .get(&(view.layer, x.div_euclid(32), y.div_euclid(32)))
                    .and_then(|chunk| chunk.heights.get(index))
                    .copied()
                    .unwrap_or(0);
                heights.push(Some(
                    base.checked_add(h)
                        .ok_or_else(|| failure("stacked terrain height overflow"))?,
                ));
            }
        }
        Ok(HeightField {
            origin,
            width,
            height,
            heights,
        })
    }
    /// The art of `proto`, or placeholder art when the catalog does not
    /// map it.
    fn art(
        &self,
        proto: &str,
        ground: bool,
        placeholders: &mut Placeholders,
    ) -> Result<(TextureRef, Anchor), PreviewError> {
        match mapped(self.catalog, self.cache, proto, ground)? {
            Some((texture, anchor, _)) => {
                if let Some(why) = self.broken.get(&texture.id.0) {
                    let path = &self.cache.entries[&texture.id.0].path;
                    placeholders.stand_in_broken(path, why, anchor, ground)
                } else {
                    placeholders.used.insert(texture.id.0);
                    Ok((texture, anchor))
                }
            }
            None => placeholders.stand_in(proto, ground),
        }
    }
    /// How a placed object of `proto` is drawn, without drawing it: its
    /// anchor, its footprint and its art's rectangle, and the renderer's
    /// offset and scale. Placeholder art (unmapped or broken) keeps the
    /// neutral offset and scale; broken art keeps its entry's footprint.
    fn placed_art(&self, proto: &str) -> Result<(Art, [f32; 2], [f32; 2]), PreviewError> {
        let projection = self.view.camera.projection;
        let neutral = ([0.0, 0.0], [1.0, 1.0]);
        let (anchor, size, placement, (offset, scale)) =
            match mapped(self.catalog, self.cache, proto, false)? {
                Some((texture, anchor, placement)) => {
                    if self.broken.contains_key(&texture.id.0) {
                        let only = Placement {
                            footprint: placement.footprint,
                            ..Placement::default()
                        };
                        (
                            anchor,
                            crate::placeholder::size(projection, anchor),
                            only,
                            neutral,
                        )
                    } else {
                        let size = (texture.width, texture.height);
                        let drawn = placement.offset_and_scale(texture.width, texture.height);
                        (anchor, size, placement, drawn)
                    }
                }
                None => (
                    Anchor::Standing,
                    crate::placeholder::size(projection, Anchor::Standing),
                    Placement::default(),
                    neutral,
                ),
            };
        let footprint = placement.tiles();
        let art = match anchor {
            Anchor::Ground => Art::ground(projection, footprint, size),
            Anchor::Standing => Art::new(anchor, footprint, size, offset, scale),
        };
        Ok((art, offset, scale))
    }
    /// How far beyond the view the scan for placed objects reaches: as far
    /// as the largest footprint and the tallest and widest art of the
    /// catalog, and the standing placeholder art, can reach (see
    /// [`reach::margin`]).
    fn scan_margin(&self) -> [i64; 4] {
        let projection = self.view.camera.projection;
        let mut arts = vec![Art::new(
            Anchor::Standing,
            [1, 1],
            crate::placeholder::size(projection, Anchor::Standing),
            [0.0, 0.0],
            [1.0, 1.0],
        )];
        for entry in self.catalog.prototypes.values() {
            let Some(spec) = self.catalog.resources.get(&entry.resource) else {
                continue;
            };
            let footprint = entry.placement.tiles();
            arts.push(match entry.anchor {
                Anchor::Ground => Art::ground(projection, footprint, (spec.width, spec.height)),
                Anchor::Standing => {
                    let (offset, scale) = entry.placement.offset_and_scale(spec.width, spec.height);
                    Art::new(
                        Anchor::Standing,
                        footprint,
                        (spec.width, spec.height),
                        offset,
                        scale,
                    )
                }
            });
            // Broken art draws as placeholder art with the entry's footprint.
            arts.push(Art::new(
                Anchor::Standing,
                footprint,
                crate::placeholder::size(projection, Anchor::Standing),
                [0.0, 0.0],
                [1.0, 1.0],
            ));
        }
        reach::margin(projection, arts.iter())
    }
    fn objects(
        &self,
        objects: &mut SceneObjects,
        placeholders: &mut Placeholders,
    ) -> Result<Placed, PreviewError> {
        let Self {
            world,
            view,
            limits,
            ..
        } = *self;
        let plane = &world.planes()[&view.plane];
        let projection = view.camera.projection;
        let ppu = f64::from(crate::bend::preview_stretch().pixels_per_unit);
        let base = i64::from(view.layer)
            .checked_mul(i64::from(world.profile().layer_height.unwrap_or(0)))
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| failure("stacked layer height outside renderer range"))?;
        // The height field covers the view and one tile around it.
        let field = [
            view.bounds[0] - 1,
            view.bounds[1] - 1,
            view.bounds[2] + 2,
            view.bounds[3] + 2,
        ];
        let mut placed = Placed::default();
        let mut drawn = 0usize;
        // Objects whose art can reach the view: the chunks under the view
        // and as far around it as the catalog's art and footprints reach
        // (ADR 0021), looked up by their key rather than found by a scan of
        // the plane, in the plane's key order (column, then row), so
        // objects are inserted in the order a scan gave.
        let scan = reach::grown(view.bounds, self.scan_margin());
        let (first, last) = chunk_span(scan);
        let under = (first[0]..=last[0])
            .flat_map(|cx| (first[1]..=last[1]).map(move |cy| (cx, cy)))
            .filter_map(|(cx, cy)| {
                plane
                    .chunks
                    .get(&(view.layer, cx, cy))
                    .map(|chunk| (cx, cy, chunk))
            });
        for (cx, cy, chunk) in under {
            // Validate the whole chunk's checked coordinate interval, including negatives.
            global(cx, 0)?;
            global(cy, 0)?;
            global(cx, 31)?;
            global(cy, 31)?;
            for object in &chunk.objects {
                let at = object
                    .at
                    .ok_or_else(|| failure("top-level object missing position"))?;
                let x = global(cx, at[0])?;
                let y = global(cy, at[1])?;
                if !inside(scan, x, y) {
                    continue;
                }
                let (art, offset, scale) = self.placed_art(&object.proto)?;
                let index = usize::from(at[1]) * usize::from(CHUNK_SIZE) + usize::from(at[0]);
                let height = chunk.heights.get(index).copied().unwrap_or(0);
                let lift = (f64::from(height) + f64::from(object.z)) * ppu;
                if !reach::reaches(projection, [x, y], &art, lift, view.bounds) {
                    continue;
                }
                drawn = drawn
                    .checked_add(1)
                    .filter(|n| *n <= limits.maximum_objects)
                    .ok_or_else(|| failure("placed object budget exceeded"))?;
                let uid = object.uid.clone().ok_or_else(|| {
                    failure(format!(
                        "UID-less placed object {} at {x},{y} is unsupported",
                        object.proto
                    ))
                })?;
                let layer = object.layer.as_deref().ok_or_else(|| {
                    failure(format!("object {uid} missing render-layer assignment"))
                })?;
                let (texture, anchor) = self.art(&object.proto, false, placeholders)?;
                let mut rendered =
                    WorldObject::new(SemanticId(1), [x, y], rank(world, layer)?, anchor, texture);
                rendered.sub_layer = object.sub_layer;
                rendered.footprint = art.footprint;
                if anchor == Anchor::Ground {
                    // The renderer draws ground on its tile: it refuses a
                    // ground object with an offset, a scale or a `z`.
                    if object.z != 0 {
                        placed.ground_z += 1;
                    }
                } else {
                    rendered.offset_px = offset;
                    rendered.scale = scale;
                    rendered.z = object.z;
                    // Outside the height field the renderer counts the
                    // tile as height 0, so its height goes into `z`.
                    if !inside(field, x, y) {
                        rendered.z = base
                            .checked_add(height)
                            .and_then(|h| h.checked_add(object.z))
                            .ok_or_else(|| failure("stacked object height overflow"))?;
                    }
                }
                if !object.inventory.is_empty() {
                    placed.inventory += 1;
                }
                insert(objects, SelectionKey::Object { uid }, rendered, limits)?;
            }
        }
        Ok(placed)
    }
    fn terrain(
        &self,
        objects: &mut SceneObjects,
        placeholders: &mut Placeholders,
    ) -> Result<(), PreviewError> {
        let Self {
            world,
            view,
            limits,
            ..
        } = *self;
        let profile = world.profile();
        let plane = world
            .planes()
            .get(&view.plane)
            .ok_or_else(|| failure("unknown plane"))?;
        // Resolve each bounded chunk once using the released transition resolver,
        // including absent chunks where neighbouring terrain can derive edge tiles.
        let (first, last) = chunk_span(view.bounds);
        for cy in first[1]..=last[1] {
            for cx in first[0]..=last[0] {
                global(cx, 0)?;
                global(cy, 0)?;
                global(cx, 31)?;
                global(cy, 31)?;
                let chunk = plane.chunks.get(&(view.layer, cx, cy));
                let resolved = profile
                    .transitions
                    .as_ref()
                    .map(|t| t.resolve_chunk(plane, view.layer, cx, cy));
                for (ground, grid) in profile.ground_layers.iter().enumerate() {
                    let layer_rank = rank(world, grid)?;
                    for local_y in 0..CHUNK_SIZE {
                        for local_x in 0..CHUNK_SIZE {
                            let x = global(cx, local_x)?;
                            let y = global(cy, local_y)?;
                            if !inside(view.bounds, x, y) {
                                continue;
                            }
                            let index = usize::from(local_y) * usize::from(CHUNK_SIZE)
                                + usize::from(local_x);
                            let proto = match &resolved {
                                Some(r) => r.value(ground, index),
                                None => chunk
                                    .and_then(|c| c.ground.get(ground))
                                    .and_then(|g| g.value(index)),
                            };
                            if let Some(proto) = proto {
                                let (texture, anchor) = self.art(proto, true, placeholders)?;
                                let rendered = WorldObject::new(
                                    SemanticId(1),
                                    [x, y],
                                    layer_rank,
                                    anchor,
                                    texture,
                                );
                                insert(
                                    objects,
                                    SelectionKey::Cell {
                                        plane: view.plane.clone(),
                                        layer: view.layer,
                                        grid: grid.clone(),
                                        x,
                                        y,
                                    },
                                    rendered,
                                    limits,
                                )?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn reference(&self) -> Result<(SceneObjects, MemoryResources), PreviewError> {
        let Self {
            world,
            view,
            limits,
            ..
        } = *self;
        let profile = world.profile();
        let mut cells = BTreeMap::new();
        let mut memory = BTreeMap::new();
        if let Some(grid) = &view.grid {
            if !profile.ground_layers.contains(grid) {
                return Err(failure("unknown cell-picking grid"));
            }
            let (width, height) = match view.camera.projection {
                tilewright_render_world::Projection::Isometric {
                    tile_width,
                    tile_height,
                } => (tile_width, tile_height),
                tilewright_render_world::Projection::TopDown { tile_size } => {
                    (tile_size, tile_size)
                }
            };
            let payload = u64::from(width)
                .checked_mul(u64::from(height))
                .and_then(|n| n.checked_mul(4))
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| {
                    n.checked_add(12)
                        .is_some_and(|v| v <= limits.maximum_resource_bytes)
                })
                .ok_or_else(|| failure("reference resource budget exceeded"))?;
            let mut bytes = Vec::with_capacity(payload + 12);
            bytes.extend_from_slice(b"ATX1");
            bytes.extend_from_slice(&width.to_le_bytes());
            bytes.extend_from_slice(&height.to_le_bytes()); // Authored reference art is an opaque square or diamond. Projection,
            // stretching and raster coverage still belong entirely to the renderer.
            for row in 0..height {
                for column in 0..width {
                    let opaque = match view.camera.projection {
                        tilewright_render_world::Projection::TopDown { .. } => true,
                        tilewright_render_world::Projection::Isometric { .. } => {
                            let dx = (i64::from(column) * 2 + 1 - i64::from(width)).unsigned_abs();
                            let dy = (i64::from(row) * 2 + 1 - i64::from(height)).unsigned_abs();
                            dx * u64::from(height) + dy * u64::from(width)
                                <= u64::from(width) * u64::from(height)
                        }
                    };
                    bytes.extend_from_slice(&[255, 255, 255, if opaque { 255 } else { 0 }]);
                }
            }
            let reference = TextureRef {
                id: crate::CELL_REFERENCE_RESOURCE,
                revision: 1,
                digest: Digest256(hash(&bytes)),
                width,
                height,
            };
            memory.insert(reference.id.0, (reference, bytes));
            for y in view.bounds[1]..view.bounds[1] + view.bounds[3] {
                for x in view.bounds[0]..view.bounds[0] + view.bounds[2] {
                    insert(
                        &mut cells,
                        SelectionKey::Cell {
                            plane: view.plane.clone(),
                            layer: view.layer,
                            grid: grid.clone(),
                            x,
                            y,
                        },
                        WorldObject::new(
                            SemanticId(1),
                            [x, y],
                            rank(world, grid)?,
                            Anchor::Ground,
                            reference,
                        ),
                        limits,
                    )?;
                }
            }
        }
        Ok((cells, MemoryResources(memory)))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn chunk_arithmetic_refuses_overflow_and_handles_negative_boundary() {
        assert_eq!(super::global(-1, 31).unwrap(), -1);
        assert_eq!(super::global(-1, 0).unwrap(), -32);
        assert!(super::global(i64::MAX, 0).is_err());
        assert!(super::global(i64::MIN, 31).is_err());
    }
}
