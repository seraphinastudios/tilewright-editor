// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{
    Placement, PreparedPreview, PreviewCatalog, PreviewDiagnostic, PreviewError, PreviewLimits,
    ReadyResources, SelectionKey, ViewSpec, failure, hash,
    loader::{MemoryResources, PreparedResources},
    placeholder::Placeholders,
    reach::{self, Art},
    turn::Turn,
    validate_bounds,
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{
    Anchor, Animation, HeightField, Projection, TextureRef, WorldObject, WorldView,
};
use tilewright_scene::{Digest256, SemanticId};
use tilewright_source::{CHUNK_SIZE, World};

/// The texture `WorldObject::new` is given before its animation is set:
/// never drawn.
const PLACEHOLDER_TEXTURE: TextureRef = TextureRef {
    id: tilewright_scene::ResourceId(1),
    revision: 1,
    digest: Digest256([1; 32]),
    width: 1,
    height: 1,
};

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
/// The rank the renderer is given for render layer `name`: the ground
/// layers first, then the other render layers, each in the profile's
/// render-layer order. The renderer draws every rank below the number of
/// ground layers in its top-down ground pass, so only ground layers are
/// there whatever order the profile gives (ADR 0021); a profile whose
/// ground layers come first keeps its own ranks.
pub(crate) fn rank(world: &World, name: &str) -> Result<u16, PreviewError> {
    let profile = world.profile();
    let index = profile
        .render_layer_index(name)
        .ok_or_else(|| failure(format!("unsupported render layer: {name}")))?;
    let ground = |layer: &str| profile.ground_layers.iter().any(|g| g == layer);
    let is_ground = ground(name);
    let before = profile
        .render_layers
        .iter()
        .take(index)
        .filter(|layer| ground(layer) == is_ground)
        .count();
    let grounds = profile
        .render_layers
        .iter()
        .filter(|layer| ground(layer))
        .count();
    let rank = if is_ground { before } else { grounds + before };
    u16::try_from(rank).map_err(|_| failure(format!("unsupported render layer: {name}")))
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
/// The ready still art of `proto` under `catalog`, its entry's own
/// `resource` (an animated entry's still, ADR 0023), with its anchor and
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
    if ground && entry.anchor != Anchor::Ground {
        return Err(failure(format!(
            "terrain prototype {proto} requires ground anchor"
        )));
    }
    let texture = cache
        .textures
        .get(&entry.resource)
        .copied()
        .ok_or_else(|| failure("missing ready resource"))?;
    Ok(Some((texture, entry.anchor, entry.placement)))
}

/// What an object draws: one resource, or an animation (ADR 0023).
#[derive(Clone, Copy)]
enum Look<'a> {
    Still(&'a str),
    Animated(&'a crate::CatalogAnimation),
}
impl Look<'_> {
    /// The renderer's animation of this look with the cache's textures, at
    /// phase 0.
    fn frames(self, cache: &ReadyResources) -> Result<Animation, PreviewError> {
        let missing = || failure("missing ready resource");
        match self {
            Look::Still(name) => Ok(Animation::still(
                cache.textures.get(name).copied().ok_or_else(missing)?,
            )),
            Look::Animated(animation) => {
                animation.with_textures(&cache.textures).ok_or_else(missing)
            }
        }
    }
    /// [`Self::frames`] with the phase of the object keyed `key`.
    fn animation(self, cache: &ReadyResources, key: &[u8]) -> Result<Animation, PreviewError> {
        let mut built = self.frames(cache)?;
        if let Look::Animated(animation) = self {
            built.phase_millis = animation.phase_in(key, built.period_millis());
        }
        Ok(built)
    }
}

/// A placed object as the view shows it: with the variant it has where it
/// stands, and the view's turn.
#[derive(Clone, Copy)]
struct Seen<'a> {
    object: &'a tilewright_source::Object,
    variant: Option<&'a tilewright_source::ObjectVariant>,
    turn: Turn,
}
impl<'a> Seen<'a> {
    /// The object's string value of field `field`: its own, or else its
    /// variant's.
    fn text(self, field: &str) -> Option<&'a str> {
        let of = |fields: &'a [(String, tilewright_source::FieldValue)]| {
            fields.iter().find(|(name, _)| name == field)
        };
        match of(&self.object.fields).or_else(|| of(&self.variant?.fields))? {
            (_, tilewright_source::FieldValue::String(value)) => Some(value),
            _ => None,
        }
    }
}

/// The look of `proto` under `catalog`: for placed `object` when given, a
/// prototype with a `facing` member draws with the art of the object's
/// facing as the view shows it (ADR 0022), and one with a `variants` member
/// with the art of the object's variant (ADR 0025), a resource or an
/// animation; otherwise the entry's `animation` when it has one (ADR 0023),
/// else its own `resource`. The flag says whether a prototype with either
/// member fell back to its entry's own art: the object has no string value
/// in the facing field, or the value or variant shown has no art.
fn mapped_as<'a>(
    catalog: &'a PreviewCatalog,
    proto: &str,
    ground: bool,
    object: Option<Seen<'_>>,
) -> Result<Option<(Look<'a>, Anchor, Placement, bool)>, PreviewError> {
    let Some(entry) = catalog.prototypes.get(proto) else {
        return Ok(None);
    };
    let anchor = &entry.anchor;
    if ground && *anchor != Anchor::Ground {
        return Err(failure(format!(
            "terrain prototype {proto} requires ground anchor"
        )));
    }
    let own = entry
        .animation
        .as_ref()
        .map_or(Look::Still(&entry.resource), Look::Animated);
    // The key of the art to draw, and the maps it is looked up in: an entry
    // has at most one of the two members.
    let keyed = object.and_then(|seen| match (&entry.facing, &entry.variants) {
        (Some(facing), _) => Some((
            seen.text(&facing.field)
                .map(|value| facing.shown(value, seen.turn.quarter_turns())),
            &facing.resources,
            &facing.animations,
        )),
        (None, Some(art)) => Some((
            seen.variant.map(|variant| variant.id.as_str()),
            &art.resources,
            &art.animations,
        )),
        (None, None) => None,
    });
    let (look, defaulted) = match keyed {
        Some((key, resources, animations)) => match (
            key.and_then(|key| resources.get(key)),
            key.and_then(|key| animations.get(key)),
        ) {
            (Some(resource), _) => (Look::Still(resource), false),
            (None, Some(animation)) => (Look::Animated(animation), false),
            (None, None) => (own, true),
        },
        None => (own, false),
    };
    Ok(Some((look, *anchor, entry.placement, defaulted)))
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
        world_view,
        terrain,
        cell_view,
        limits,
        turn: _,
    } = inputs;
    let world_objects = &world_view.objects;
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
    /// The World scene's view, at the clock it was last compiled at: its
    /// objects are `terrain` terrain objects, then the placed objects.
    pub(crate) world_view: WorldView,
    pub(crate) terrain: usize,
    pub(crate) cell_view: WorldView,
    pub(crate) limits: tilewright_scene::SceneLimits,
    /// The view's turn: ghosts' tiles are turned with it.
    pub(crate) turn: Turn,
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
/// it, and gives the renderer's ground rank count, the number of ground
/// layers.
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
    Turn::new(view.rotation)?;
    if view.rotation != 0 && !matches!(view.camera.projection, Projection::Isometric { .. }) {
        return Err(failure("only an isometric view can be turned"));
    }
    let profile = world.profile();
    if view
        .hidden_layers
        .iter()
        .any(|name| profile.render_layer_index(name).is_none())
    {
        return Err(failure("hidden layer is not a render layer of the profile"));
    }
    let plane = world
        .planes()
        .get(&view.plane)
        .ok_or_else(|| failure("unknown plane"))?;
    if plane.chunks.len() > limits.maximum_chunks {
        return Err(failure("plane chunk budget exceeded"));
    }
    // The renderer's top-down ground pass holds the ranks below the number
    // of ground layers, which [`rank`] gives the ground layers.
    let ground_ranks =
        u16::try_from(profile.ground_layers.len()).map_err(|_| failure("ground layer overflow"))?;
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
    let turn = Turn::new(view.rotation)?;
    let adapter = Adapter {
        world,
        catalog,
        cache,
        view,
        limits,
        broken: &broken,
        turn,
        frames: std::cell::RefCell::default(),
    };
    let heights = turned_heights(adapter.heights()?, turn)?;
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
    let mut camera = view.camera;
    camera.center = turn.point(camera.center);
    let world_view = WorldView {
        revision: view.frame_revision,
        clock_millis: view.clock_millis,
        camera,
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
    // The World view's own fields, without its objects.
    let cell_view = WorldView {
        revision: world_view.revision,
        clock_millis: world_view.clock_millis,
        camera: world_view.camera,
        clear_color: world_view.clear_color,
        heights: world_view.heights.clone(),
        stretch: world_view.stretch,
        ground_layer_ranks: world_view.ground_layer_ranks,
        objects,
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
        placed: std::sync::Mutex::default(),
    });
    Ok(PreparedPreview {
        scene,
        cell_scene,
        cell_slots: std::sync::OnceLock::new(),
        scene_epoch: 0,
        slot_inputs: SlotInputs {
            world_view,
            terrain,
            cell_view,
            limits: limits.scene,
            turn,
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

/// `field` turned with the view: the turned rectangle, each tile holding
/// the height of the plane tile it was.
fn turned_heights(field: HeightField, turn: Turn) -> Result<HeightField, PreviewError> {
    if turn == Turn::NONE || field.width == 0 || field.height == 0 {
        return Ok(field);
    }
    let rect = turn.rect([
        field.origin[0],
        field.origin[1],
        i64::from(field.width),
        i64::from(field.height),
    ])?;
    let back = turn.inverse();
    let width = u32::try_from(rect[2]).map_err(|_| failure("height width overflow"))?;
    let height = u32::try_from(rect[3]).map_err(|_| failure("height height overflow"))?;
    let mut heights = Vec::with_capacity(field.heights.len());
    for row in 0..rect[3] {
        for column in 0..rect[2] {
            let [x, y] = back.tile([rect[0] + column, rect[1] + row])?;
            let index = usize::try_from(
                (y - field.origin[1]) * i64::from(field.width) + (x - field.origin[0]),
            )
            .map_err(|_| failure("height index overflow"))?;
            heights.push(field.heights[index]);
        }
    }
    Ok(HeightField {
        origin: [rect[0], rect[1]],
        width,
        height,
        heights,
    })
}

/// A placed object's tile height, the layer's stacking base, and whether
/// its tile is in the view's height field.
#[derive(Clone, Copy, Debug)]
struct Lifted {
    height: i32,
    base: i32,
    /// The height of the plane tile under the head tile the renderer is
    /// given, when that tile is in the view's height field: the renderer
    /// lifts standing art by that tile's height. In a turned view it is
    /// another corner of the footprint than the object's own head tile
    /// (ADR 0022); unturned it is the head tile itself.
    under: Option<i32>,
}

/// What preparing the placed objects found for the notes.
#[derive(Clone, Copy, Debug, Default)]
struct Placed {
    /// Placed objects that hold inventory.
    inventory: usize,
    /// Placed ground objects whose nonzero `z` was not drawn.
    ground_z: usize,
    /// Placed objects of a prototype with a `facing` member drawn with its
    /// entry's own art: no facing value, or none with art (ADR 0022).
    facing_default: usize,
    /// Placed objects of a prototype with a `variants` member drawn with
    /// its entry's own art: their variant has none (ADR 0025).
    variant_default: usize,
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
    if placed.facing_default > 0 {
        let message = if placed.facing_default == 1 {
            "1 placed object has no art for its facing as shown; the preview draws its prototype's default art.".to_owned()
        } else {
            format!(
                "{} placed objects have no art for their facing as shown; the preview draws their prototype's default art.",
                placed.facing_default
            )
        };
        diagnostics.push(PreviewDiagnostic {
            code: "preview.facing-default",
            message,
        });
    }
    if placed.variant_default > 0 {
        let message = if placed.variant_default == 1 {
            "1 placed object has no art for its variant; the preview draws its prototype's default art.".to_owned()
        } else {
            format!(
                "{} placed objects have no art for their variant; the preview draws their prototype's default art.",
                placed.variant_default
            )
        };
        diagnostics.push(PreviewDiagnostic {
            code: "preview.variant-default",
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

pub(crate) struct Adapter<'a> {
    pub(crate) world: &'a World,
    pub(crate) catalog: &'a PreviewCatalog,
    pub(crate) cache: &'a ReadyResources,
    pub(crate) view: &'a ViewSpec,
    pub(crate) limits: PreviewLimits,
    /// Broken catalog art, by resource identity: why.
    pub(crate) broken: &'a BTreeMap<u64, String>,
    /// The view's turn (ADR 0022): every tile the renderer is given, the
    /// height field and the camera's centre are turned by it.
    pub(crate) turn: Turn,
    /// The animation frames and distinct textures of the World objects so
    /// far (ADR 0023), refused as soon as they pass the renderer's bounds.
    pub(crate) frames: std::cell::RefCell<Frames>,
}

/// What [`Adapter::count`] has counted.
#[derive(Default)]
pub(crate) struct Frames {
    frames: usize,
    textures: std::collections::HashSet<(u64, u64, [u8; 32])>,
}

/// What helps when a view passes one of the renderer's frame bounds.
const FEWER_FRAMES: &str = "animate fewer objects or with fewer frames, give the catalog a smaller view.bounds, render a smaller region, or hide a render layer";
/// What helps when a view passes the renderer's distinct-texture bound.
const FEWER_TEXTURES: &str = "draw fewer different resources: give the catalog a smaller view.bounds, render a smaller region, or hide a render layer";

impl<'a> Adapter<'a> {
    /// Counts `object`'s animation frames and their textures against the
    /// renderer's bounds for a view: frames at most twice its quad budget,
    /// and at most `MAXIMUM_SCENE_TEXTURES` distinct textures across every
    /// frame, a sheet counting once. Refused as soon as either passes, so
    /// no more frames are built, in the editor's own words.
    fn count(&self, object: &WorldObject) -> Result<(), PreviewError> {
        let mut counted = self.frames.borrow_mut();
        let frames = &object.animation.frames;
        let most = self.limits.scene.maximum_quads.saturating_mul(2);
        counted.frames = counted.frames.saturating_add(frames.len());
        if counted.frames > most {
            return Err(failure(format!(
                "the view's animations list more than {most} frames, the renderer's bound: {FEWER_FRAMES}"
            )));
        }
        for frame in frames {
            let texture = frame.texture;
            counted
                .textures
                .insert((texture.id.0, texture.revision, texture.digest.0));
        }
        let textures = tilewright_scene::MAXIMUM_SCENE_TEXTURES;
        if counted.textures.len() > textures {
            return Err(failure(format!(
                "the view draws more than {textures} different textures, the renderer's bound: {FEWER_TEXTURES}"
            )));
        }
        Ok(())
    }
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
        let [x0, y0, field_width, field_height] = self.field()?;
        let origin = [x0, y0];
        let width = u32::try_from(field_width).map_err(|_| failure("height width overflow"))?;
        let height = u32::try_from(field_height).map_err(|_| failure("height height overflow"))?;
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
    /// The view's height field, `[x, y, width, height]`: the view and one
    /// tile around it, and top-down also as far left and up as the
    /// catalog's largest ground footprint reaches into the view, so a
    /// ground object whose footprint covers the view's first tiles has its
    /// head tile on the field (ADR 0021). Bounded by the 64-tile footprint.
    fn field(&self) -> Result<[i64; 4], PreviewError> {
        let bounds = self.view.bounds;
        let reach = self.ground_reach();
        let low = |start: i64, reach: i64| {
            start
                .checked_sub(1 + reach)
                .ok_or_else(|| failure("height origin overflow"))
        };
        let side = |size: i64, reach: i64| {
            size.checked_add(2 + reach)
                .ok_or_else(|| failure("height field overflow"))
        };
        Ok([
            low(bounds[0], reach[0])?,
            low(bounds[1], reach[1])?,
            side(bounds[2], reach[0])?,
            side(bounds[3], reach[1])?,
        ])
    }
    /// How far left and up the height field reaches past its ring: the
    /// catalog's largest ground footprint less one tile, top-down only
    /// (isometric ground covers one tile).
    fn ground_reach(&self) -> [i64; 2] {
        match self.view.camera.projection {
            Projection::TopDown { .. } => self
                .catalog
                .prototypes
                .values()
                .filter(|entry| entry.anchor == Anchor::Ground)
                .map(|entry| entry.placement.tiles())
                .map(|[w, h]| [i64::from(w) - 1, i64::from(h) - 1])
                .fold([0, 0], |a, b| [a[0].max(b[0]), a[1].max(b[1])]),
            Projection::Isometric { .. } => [0, 0],
        }
    }
    /// The art of `proto` for the object keyed `key` (ADR 0023: its
    /// phase), or placeholder art when the catalog does not map it.
    fn art(
        &self,
        proto: &str,
        ground: bool,
        key: &[u8],
        placeholders: &mut Placeholders,
    ) -> Result<(Animation, Anchor), PreviewError> {
        self.art_as(proto, ground, None, key, placeholders)
            .map(|(animation, anchor, _)| (animation, anchor))
    }
    /// Placed `object` standing on plane tile `tile` of the view's layer.
    fn seen<'o>(&self, object: &'o tilewright_source::Object, tile: [i64; 2]) -> Seen<'o>
    where
        'a: 'o,
    {
        Seen {
            object,
            variant: self.world.object_variant(object, self.view.layer, tile),
            turn: self.turn,
        }
    }
    /// [`Self::art`] for placed `object` when given, with its facing's or
    /// variant's art ([`mapped_as`]) and whether that fell back to the entry's own. Art
    /// with a broken frame draws as broken placeholder art; every frame of
    /// the rest is used, so the view loads it all.
    fn art_as(
        &self,
        proto: &str,
        ground: bool,
        object: Option<Seen<'_>>,
        key: &[u8],
        placeholders: &mut Placeholders,
    ) -> Result<(Animation, Anchor, bool), PreviewError> {
        match mapped_as(self.catalog, proto, ground, object)? {
            Some((look, anchor, _, defaulted)) => {
                let animation = look.animation(self.cache, key)?;
                let broken = animation
                    .frames
                    .iter()
                    .find_map(|frame| self.broken.get_key_value(&frame.texture.id.0));
                if let Some((id, why)) = broken {
                    let path = &self.cache.entries[id].path;
                    placeholders
                        .stand_in_broken(path, why, anchor, ground)
                        .map(|(texture, anchor)| (Animation::still(texture), anchor, defaulted))
                } else {
                    placeholders
                        .used
                        .extend(animation.frames.iter().map(|frame| frame.texture.id.0));
                    Ok((animation, anchor, defaulted))
                }
            }
            None => placeholders
                .stand_in(proto, ground)
                .map(|(texture, anchor)| (Animation::still(texture), anchor, false)),
        }
    }
    /// How a placed object of `proto` is drawn, without drawing it: its
    /// anchor, its footprint and its art's rectangle, and the renderer's
    /// offset and scale. Placeholder art (unmapped or broken) keeps the
    /// neutral offset and scale; broken art keeps its entry's footprint.
    fn placed_art(
        &self,
        object: &tilewright_source::Object,
        tile: [i64; 2],
    ) -> Result<(Art, [f32; 2], [f32; 2]), PreviewError> {
        let proto = object.proto.as_str();
        let projection = self.view.camera.projection;
        let neutral = ([0.0, 0.0], [1.0, 1.0]);
        let (anchor, size, placement, (offset, scale)) =
            match mapped_as(self.catalog, proto, false, Some(self.seen(object, tile)))? {
                Some((look, anchor, placement, _)) => {
                    // Every frame of an animation (ADR 0023): its largest
                    // frame culls, and its first places, since a pivot needs
                    // frames of one size and the default pivot is each frame's
                    // own bottom centre.
                    let animation = look.frames(self.cache)?;
                    let frames = &animation.frames;
                    if frames
                        .iter()
                        .any(|frame| self.broken.contains_key(&frame.texture.id.0))
                    {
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
                        let size = frames
                            .iter()
                            .map(tilewright_render_world::AnimationFrame::size)
                            .fold((1, 1), |a, b| (a.0.max(b.0), a.1.max(b.1)));
                        let (width, height) = frames[0].size();
                        let drawn = placement.offset_and_scale(width, height);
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
    /// as the largest footprint and the tallest and widest standing art of
    /// the catalog, and the standing placeholder art, can reach, raised or
    /// lowered by `lift` pixels, and at least as far as the height field,
    /// where ground objects may lie (see [`reach::margin`]).
    fn scan_margin(&self, lift: f64) -> [i64; 4] {
        let projection = self.view.camera.projection;
        let mut arts = vec![Art::new(
            Anchor::Standing,
            [1, 1],
            crate::placeholder::size(projection, Anchor::Standing),
            [0.0, 0.0],
            [1.0, 1.0],
        )];
        for entry in self.catalog.prototypes.values() {
            // Ground objects are drawn only on the height field's tiles.
            if entry.anchor == Anchor::Ground {
                continue;
            }
            // In a turned view the footprint's sides swap on odd turns.
            let footprint = self
                .turn
                .footprint([0, 0], entry.placement.tiles())
                .map_or(entry.placement.tiles(), |(_, sides)| sides);
            // The entry's own art, each facing's and each variant's.
            let stills = entry
                .stills()
                .filter_map(|resource| self.catalog.resources.get(resource))
                .map(|spec| ((spec.width, spec.height), (spec.width, spec.height)));
            // And every animation's frames (ADR 0023), placed by its first.
            let animated = entry.animations().filter_map(|animation| {
                let mut sizes = animation.sizes(&self.catalog.resources);
                let first = sizes.next()?;
                let largest = sizes.fold(first, |a, b| (a.0.max(b.0), a.1.max(b.1)));
                Some((largest, first))
            });
            for (size, (width, height)) in stills.chain(animated) {
                let (offset, scale) = entry.placement.offset_and_scale(width, height);
                arts.push(Art::new(Anchor::Standing, footprint, size, offset, scale));
            }
            // Broken art draws as placeholder art with the entry's footprint.
            arts.push(Art::new(
                Anchor::Standing,
                footprint,
                crate::placeholder::size(projection, Anchor::Standing),
                [0.0, 0.0],
                [1.0, 1.0],
            ));
        }
        // At least the height field, where ground objects may lie.
        let ground = self.ground_reach();
        let sides = reach::margin(projection, arts.iter(), lift);
        [
            sides[0].max(1 + ground[0]),
            sides[1].max(1 + ground[1]),
            sides[2].max(1),
            sides[3].max(1),
        ]
    }
    /// The largest `|height|` and the largest `|z|` of placed objects of
    /// the view's plane and spatial layer within [`reach::MAXIMUM_REACH_TILES`]
    /// of the view, and in a turned view that plus the largest footprint
    /// side less one tile (the chunks the widest scan could visit, the
    /// turned view's widened chunk lookup included), in height
    /// units, for the scan margin: twice the height (an object at one sign
    /// against view tiles at the other) plus the z. Kept with the loaded art
    /// for the World revision, plane, layer and chunk window it was read
    /// for, so it is read again only when one of them changes.
    fn layer_lift(&self) -> i64 {
        let view = self.view;
        // A turned view looks up chunks further by the largest footprint
        // side less one tile ([`Self::scans`]).
        let corner = if self.turn == Turn::NONE {
            0
        } else {
            self.largest_footprint_side() - 1
        };
        let window = reach::grown(view.bounds, [reach::MAXIMUM_REACH_TILES + corner; 4]);
        let (first, last) = chunk_span(window);
        let key = (
            self.world.source_digest(),
            view.plane.clone(),
            view.layer,
            [first, last],
        );
        if let Some((cached, lift)) = &self.cache.lock().lift
            && *cached == key
        {
            return *lift;
        }
        let mut height = 0i64;
        let mut z = 0i64;
        if let Some(plane) = self.world.planes().get(&view.plane) {
            for cx in first[0]..=last[0] {
                for cy in first[1]..=last[1] {
                    let Some(chunk) = plane.chunks.get(&(view.layer, cx, cy)) else {
                        continue;
                    };
                    for h in &chunk.heights {
                        height = height.max(i64::from(*h).abs());
                    }
                    for object in &chunk.objects {
                        z = z.max(i64::from(object.z).abs());
                    }
                }
            }
        }
        let lift = height.saturating_mul(2).saturating_add(z);
        self.cache.lock().lift = Some((key, lift));
        lift
    }
    /// The turned scan around the turned view bounds `turned_bounds`, and
    /// the plane rectangle whose chunks are looked up for it. An object is
    /// kept when its turned head lies in the turned scan. Its plane head is
    /// another corner of its footprint in a turned view, at most the
    /// largest footprint side less one tile away, so the chunks looked up
    /// reach that much further (ADR 0022).
    fn scans(
        &self,
        turned_bounds: [i64; 4],
        lift: f64,
    ) -> Result<([i64; 4], [i64; 4]), PreviewError> {
        let turned_scan = reach::grown(turned_bounds, self.scan_margin(lift));
        let corner = if self.turn == Turn::NONE {
            0
        } else {
            self.largest_footprint_side() - 1
        };
        let scan = reach::grown(self.turn.inverse().rect(turned_scan)?, [corner; 4]);
        Ok((turned_scan, scan))
    }
    /// The largest footprint side of the catalog's entries, at least 1.
    fn largest_footprint_side(&self) -> i64 {
        self.catalog
            .prototypes
            .values()
            .map(|entry| {
                let [w, h] = entry.placement.tiles();
                i64::from(w.max(h))
            })
            .max()
            .unwrap_or(1)
            .max(1)
    }
    /// The height of plane tile `tile` relative to the layer (0 where no
    /// chunk holds it).
    fn plane_height(&self, [x, y]: [i64; 2]) -> Result<i32, PreviewError> {
        let view = self.view;
        let plane = &self.world.planes()[&view.plane];
        let index = usize::try_from(y.rem_euclid(32) * 32 + x.rem_euclid(32))
            .map_err(|_| failure("height index overflow"))?;
        Ok(plane
            .chunks
            .get(&(view.layer, x.div_euclid(32), y.div_euclid(32)))
            .and_then(|chunk| chunk.heights.get(index))
            .copied()
            .unwrap_or(0))
    }
    /// The lowest and highest height of the view's tiles, in height units
    /// relative to the layer (the stacking base is common to everything).
    fn view_heights(&self) -> [i32; 2] {
        let view = self.view;
        let Some(plane) = self.world.planes().get(&view.plane) else {
            return [0, 0];
        };
        let mut range: Option<[i32; 2]> = None;
        for y in view.bounds[1]..view.bounds[1] + view.bounds[3] {
            for x in view.bounds[0]..view.bounds[0] + view.bounds[2] {
                let index = usize::try_from(y.rem_euclid(32) * 32 + x.rem_euclid(32)).unwrap_or(0);
                let h = plane
                    .chunks
                    .get(&(view.layer, x.div_euclid(32), y.div_euclid(32)))
                    .and_then(|chunk| chunk.heights.get(index))
                    .copied()
                    .unwrap_or(0);
                let r = range.get_or_insert([h, h]);
                *r = [r[0].min(h), r[1].max(h)];
            }
        }
        range.unwrap_or([0, 0])
    }
    /// The renderer's object for placed `object` at `[x, y]`, drawn with
    /// `drawn` (from [`Self::placed_art`]), and its uid.
    fn placed(
        &self,
        object: &tilewright_source::Object,
        [x, y]: [i64; 2],
        lifted: Lifted,
        (art, offset, scale): (Art, [f32; 2], [f32; 2]),
        placeholders: &mut Placeholders,
        placed: &mut Placed,
    ) -> Result<(String, WorldObject), PreviewError> {
        let uid = object.uid.clone().ok_or_else(|| {
            failure(format!(
                "UID-less placed object {} at {x},{y} is unsupported",
                object.proto
            ))
        })?;
        let layer = object
            .layer
            .as_deref()
            .ok_or_else(|| failure(format!("object {uid} missing render-layer assignment")))?;
        let (animation, anchor, defaulted) = self.art_as(
            &object.proto,
            false,
            Some(self.seen(object, [x, y])),
            uid.as_bytes(),
            placeholders,
        )?;
        if defaulted {
            if self.catalog.variant_art(&object.proto).is_some() {
                placed.variant_default += 1;
            } else {
                placed.facing_default += 1;
            }
        }
        // The renderer is given the turned head tile and footprint.
        let (head, footprint) = self.turn.footprint([x, y], art.footprint)?;
        let mut rendered = WorldObject {
            animation,
            ..WorldObject::new(
                SemanticId(1),
                head,
                rank(self.world, layer)?,
                anchor,
                PLACEHOLDER_TEXTURE,
            )
        };
        rendered.sub_layer = object.sub_layer;
        rendered.footprint = footprint;
        if anchor == Anchor::Ground {
            // The renderer draws ground on its tile: it refuses a
            // ground object with an offset, a scale or a `z`.
            if object.z != 0 {
                placed.ground_z += 1;
            }
        } else {
            rendered.offset_px = offset;
            rendered.scale = scale;
            // The renderer lifts the art by the height of the tile under
            // the head it is given; the object stands at its own head
            // tile's height, so the difference goes into `z`. Outside the
            // height field the renderer counts the tile as height 0, so
            // the whole height goes into `z`.
            rendered.z = match lifted.under {
                Some(under) => object
                    .z
                    .checked_add(lifted.height)
                    .and_then(|z| z.checked_sub(under)),
                None => lifted
                    .base
                    .checked_add(lifted.height)
                    .and_then(|h| h.checked_add(object.z)),
            }
            .ok_or_else(|| failure("stacked object height overflow"))?;
        }
        if !object.inventory.is_empty() {
            placed.inventory += 1;
        }
        self.count(&rendered)?;
        Ok((uid, rendered))
    }
    /// The height the view's spatial layer is stacked at.
    fn stacking_base(&self) -> Result<i32, PreviewError> {
        i64::from(self.view.layer)
            .checked_mul(i64::from(self.world.profile().layer_height.unwrap_or(0)))
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| failure("stacked layer height outside renderer range"))
    }
    /// How far to lift an object whose own tile has `height` and whose
    /// turned head tile is `head`, in height field `field`.
    fn lifted(
        &self,
        head: [i64; 2],
        height: i32,
        base: i32,
        field: [i64; 4],
    ) -> Result<Lifted, PreviewError> {
        // The plane tile under the turned head, whose height the renderer
        // lifts the art by.
        let below = self.turn.inverse().tile(head)?;
        let under = inside(field, below[0], below[1])
            .then(|| self.plane_height(below))
            .transpose()?;
        Ok(Lifted {
            height,
            base,
            under,
        })
    }
    /// `object` as the renderer would draw it on plane tile `tile` of the
    /// view, culled or not, for a preview of an edit that would place it
    /// ([`crate::PreparedPreview::object_ghosts`]).
    pub(crate) fn ghost(
        &self,
        object: &tilewright_source::Object,
        tile: [i64; 2],
        placeholders: &mut Placeholders,
    ) -> Result<WorldObject, PreviewError> {
        let field = self.field()?;
        if !inside(field, tile[0], tile[1]) {
            return Err(failure("the tile is outside the view"));
        }
        let (art, offset, scale) = self.placed_art(object, tile)?;
        let (head, _) = self.turn.footprint(tile, art.footprint)?;
        let height = self.plane_height(tile)?;
        let lifted = self.lifted(head, height, self.stacking_base()?, field)?;
        self.placed(
            object,
            tile,
            lifted,
            (art, offset, scale),
            placeholders,
            &mut Placed::default(),
        )
        .map(|(_, rendered)| rendered)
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
        let base = self.stacking_base()?;
        let field = self.field()?;
        let mut placed = Placed::default();
        let mut drawn = 0usize;
        // Objects whose art can reach the view: the chunks under the view
        // and as far around it as the catalog's art and footprints reach
        // (ADR 0021), looked up by their key rather than found by a scan of
        // the plane, in the plane's key order (column, then row), so
        // objects are inserted in the order a scan gave.
        #[allow(clippy::cast_precision_loss)]
        let lift = self.layer_lift() as f64 * ppu;
        // Culling works in the turned plane the renderer is given, where
        // the art's screen rectangle and the scan's sides are; the scan is
        // then turned back to find the chunks (ADR 0022).
        let turn = self.turn;
        let turned_bounds = turn.rect(view.bounds)?;
        let (turned_scan, scan) = self.scans(turned_bounds, lift)?;
        let [low, high] = self.view_heights();
        let culled = reach::View {
            bounds: turned_bounds,
            rise: [f64::from(low) * ppu, f64::from(high) * ppu],
        };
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
                // A hidden render layer emits none of its objects: they
                // are neither drawn nor picked (ADR 0021, E3).
                if object
                    .layer
                    .as_deref()
                    .is_some_and(|layer| view.hidden_layers.contains(layer))
                {
                    continue;
                }
                let (art, offset, scale) = self.placed_art(object, [x, y])?;
                // The renderer bends ground against the height field and
                // counts tiles outside it as height 0, so ground objects
                // are drawn only on its tiles (ADR 0021).
                if art.anchor == Anchor::Ground && !inside(field, x, y) {
                    continue;
                }
                let index = usize::from(at[1]) * usize::from(CHUNK_SIZE) + usize::from(at[0]);
                let height = chunk.heights.get(index).copied().unwrap_or(0);
                // Ground is drawn on its tile, without its `z`.
                let z = if art.anchor == Anchor::Ground {
                    0
                } else {
                    object.z
                };
                let raise = (f64::from(height) + f64::from(z)) * ppu;
                let (head, footprint) = turn.footprint([x, y], art.footprint)?;
                if !inside(turned_scan, head[0], head[1]) {
                    continue;
                }
                let turned_art = Art { footprint, ..art };
                if !reach::reaches(projection, head, &turned_art, raise, culled) {
                    continue;
                }
                let lifted = self.lifted(head, height, base, field)?;
                drawn = drawn
                    .checked_add(1)
                    .filter(|n| *n <= limits.maximum_objects)
                    .ok_or_else(|| failure("placed object budget exceeded"))?;
                let (uid, rendered) = self.placed(
                    object,
                    [x, y],
                    lifted,
                    (art, offset, scale),
                    placeholders,
                    &mut placed,
                )?;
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
                    // A hidden ground layer emits none of its cells.
                    if view.hidden_layers.contains(grid) {
                        continue;
                    }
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
                                // A cell has no id: its phase is keyed by
                                // where it is (ADR 0023).
                                let key =
                                    format!("{}\0{}\0{grid}\0{x}\0{y}", view.plane, view.layer);
                                let (animation, anchor) =
                                    self.art(proto, true, key.as_bytes(), placeholders)?;
                                let rendered = WorldObject {
                                    animation,
                                    ..WorldObject::new(
                                        SemanticId(1),
                                        self.turn.tile([x, y])?,
                                        layer_rank,
                                        anchor,
                                        PLACEHOLDER_TEXTURE,
                                    )
                                };
                                self.count(&rendered)?;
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
                            self.turn.tile([x, y])?,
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
