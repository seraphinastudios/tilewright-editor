// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Ghosts: what an edit would draw, in its own art and in its own place in
//! the World's draw order. Terrain ghosts are quads over a prepared view
//! ([`crate::PreparedPreview::ghost_quads`]); those of objects an edit would
//! place (ADR 0025) are the view's own scene compiled again with them in it
//! ([`crate::PreparedPreview::object_ghosts`]).
use crate::placeholder::Placeholders;
use crate::prepare::Adapter;
use crate::turn::Turn;
use crate::{
    PreparedPreview, PreviewCatalog, PreviewError, PreviewLimits, ReadyResources, SelectionKey,
    ViewSpec, failure, loader,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use tilewright_render_world::{WorldObject, WorldView};
use tilewright_scene::{Layer, Quad, SceneBundle, SemanticId};
use tilewright_source::{CHUNK_SIZE, Object, SourceRoot, World};

/// A World quad's place in the draw order: its depth and painter order.
type Slot = (i16, u32);

/// The most ghosts of one edit.
pub const MAXIMUM_OBJECT_GHOSTS: usize = 4096;

/// Why objects an edit would place cannot be shown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GhostError {
    /// One of them has no picture, or a broken one.
    Art(PreviewError),
    /// They, or their art, do not fit beside the view's, or they are not of
    /// this view.
    Room(PreviewError),
}
impl fmt::Display for GhostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Art(error) | Self::Room(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for GhostError {}

/// A prepared view with objects an edit would place
/// ([`PreparedPreview::object_ghosts`]).
pub struct Ghosted {
    /// The view's scene as preparing it with the objects would give it, but
    /// the objects are tinted and unpickable. The World's own quads keep
    /// their identities; the objects' are past them.
    pub scene: SceneBundle,
    /// The largest identity of the World's own quads.
    offset: u32,
    /// Where each slot of the view's own scene went in this one.
    slots: BTreeMap<Slot, Slot>,
    /// The last slot of each.
    last: Option<(Slot, Slot)>,
    objects: Vec<WorldObject>,
}
impl Ghosted {
    /// The quads of the objects an edit would place, in draw order.
    pub fn ghosts(&self) -> impl Iterator<Item = &Quad> {
        self.scene
            .quads()
            .iter()
            .filter(|quad| quad.semantic_id.0 > self.offset)
    }
    /// `overlay`, made for the view's own scene, for this one: a quad drawn
    /// directly after one of the World's quads still is, and one drawn after
    /// them all still is.
    #[must_use]
    pub fn over(&self, overlay: &[Quad]) -> Vec<Quad> {
        let moved = |slot: Slot| match (self.slots.get(&slot), self.last) {
            (Some(new), _) => *new,
            (None, Some((old, (depth, order)))) if slot > old => (depth, order.saturating_add(1)),
            _ => slot,
        };
        overlay
            .iter()
            .map(|quad| {
                let (depth, painter_order) = moved((quad.depth, quad.painter_order));
                Quad {
                    depth,
                    painter_order,
                    ..*quad
                }
            })
            .collect()
    }
    /// The first clock after `clock_millis` at which one of the objects an
    /// edit would place looks different, as [`PreparedPreview::next_change`].
    pub fn next_change(&self, clock_millis: u64) -> Option<u64> {
        crate::next_change(&self.objects, clock_millis)
    }
}

impl PreparedPreview {
    /// This view with `objects`, each as an edit would place it on its plane
    /// tile: the World scene compiled again with them in the places of the
    /// object list an insert gives them, so what covers them and what they
    /// cover is what preparing the changed World would show. Only their
    /// `tint` differs, and they are unpickable.
    ///
    /// Their art is loaded as a palette row's is, beside the view's, and
    /// held by this preview's resources until the next call. `view` is what
    /// this preview was prepared with; the result is of this preview's clock.
    ///
    /// # Errors
    /// When a prototype has no art that can be used, a tile is outside the
    /// view, or the view does not fit the scene limits with them; the caller
    /// then marks the tiles instead.
    #[allow(clippy::too_many_arguments)]
    pub fn object_ghosts(
        &self,
        root: &SourceRoot,
        world: &World,
        catalog: &PreviewCatalog,
        cache: &ReadyResources,
        view: &ViewSpec,
        objects: &[(Object, [i64; 2])],
        tint: [f32; 4],
        limits: PreviewLimits,
    ) -> Result<Ghosted, GhostError> {
        let keep = |art| {
            *self
                .art
                .placed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = art;
        };
        keep(BTreeMap::new());
        if view.frame_revision != self.frame_revision
            || world.source_digest() != self.source_revision
            || catalog.revision() != self.catalog_revision
        {
            return Err(GhostError::Room(failure("ghosts of another view")));
        }
        if objects.len() > MAXIMUM_OBJECT_GHOSTS {
            return Err(GhostError::Room(failure("too many ghosts")));
        }
        let inputs = &self.slot_inputs;
        let broken = cache.broken();
        let adapter = Adapter {
            world,
            catalog,
            cache,
            view,
            limits,
            broken: &broken,
            turn: Turn::new(view.rotation).map_err(GhostError::Room)?,
            frames: std::cell::RefCell::default(),
        };
        let offset = inputs
            .world_view
            .objects
            .iter()
            .map(|object| object.semantic_id.0)
            .max()
            .unwrap_or(0);
        let mut placeholders = Placeholders::new(
            view.camera.projection,
            catalog.resource_count(),
            limits.maximum_resource_bytes,
        );
        let places = self.insertions(world, view, objects);
        let mut ghosts = Vec::with_capacity(objects.len());
        for (index, ((object, tile), place)) in objects.iter().zip(places).enumerate() {
            if catalog.placement(&object.proto).is_none() {
                return Err(GhostError::Art(failure(format!(
                    "{} has no art",
                    object.proto
                ))));
            }
            let id = u32::try_from(index + 1)
                .ok()
                .and_then(|index| offset.checked_add(index))
                .ok_or_else(|| GhostError::Room(failure("ghost identity overflow")))?;
            // An object has a uid only once it is placed.
            let mut object = object.clone();
            object.uid.get_or_insert_with(|| "ghost".into());
            let ghost = adapter
                .ghost(&object, *tile, &mut placeholders)
                .map_err(GhostError::Room)?;
            ghosts.push((
                place,
                WorldObject {
                    semantic_id: SemanticId(id),
                    ..ghost
                },
            ));
        }
        let used: BTreeSet<u64> = std::mem::take(&mut placeholders.used);
        loader::ensure_rows(root, cache, &used, limits).map_err(GhostError::Room)?;
        let broken = cache.broken();
        if used.iter().any(|id| broken.contains_key(id)) || !placeholders.findings().is_empty() {
            return Err(GhostError::Art(failure("the art is broken")));
        }
        let held = cache.held(&used).0;
        if used.iter().any(|id| !held.contains_key(id)) {
            return Err(GhostError::Room(failure(
                "the art does not fit beside the view's",
            )));
        }
        let ghosted = self
            .ghosted(ghosts, offset, tint)
            .map_err(GhostError::Room)?;
        keep(held);
        Ok(ghosted)
    }

    /// Where in this view's object list each of `objects` goes: where the
    /// list would have it once an edit has put it after the last object of
    /// its tile, or at the end of its chunk's objects when the tile has none.
    /// The view lists the drawn objects by chunk, then as their chunk does.
    fn insertions(
        &self,
        world: &World,
        view: &ViewSpec,
        objects: &[(Object, [i64; 2])],
    ) -> Vec<(usize, usize)> {
        let inputs = &self.slot_inputs;
        let placed = &inputs.world_view.objects[inputs.terrain..];
        let size = i64::from(CHUNK_SIZE);
        let chunk_of = |tile: [i64; 2]| tile.map(|along| along.div_euclid(size));
        let plane = world.planes().get(&view.plane);
        let listed = |[cx, cy]: [i64; 2]| {
            plane
                .and_then(|plane| plane.chunks.get(&(view.layer, cx, cy)))
                .map_or(&[][..], |chunk| &chunk.objects)
        };
        // The objects of a chunk that gets one, by uid.
        let mut indices: BTreeMap<[i64; 2], HashMap<&str, usize>> = BTreeMap::new();
        objects
            .iter()
            .map(|(_, tile)| {
                let chunk = chunk_of(*tile);
                let list = listed(chunk);
                let local = tile.map(|along| u16::try_from(along.rem_euclid(size)).unwrap_or(0));
                let index = list
                    .iter()
                    .rposition(|object| object.at == Some(local))
                    .map_or(list.len(), |last| last + 1);
                let indices = indices.entry(chunk).or_insert_with(|| {
                    list.iter()
                        .enumerate()
                        .filter_map(|(index, object)| Some((object.uid.as_deref()?, index)))
                        .collect()
                });
                let before = placed.partition_point(|object| {
                    let Some(SelectionKey::Object { uid }) = self.picks.get(&object.semantic_id)
                    else {
                        return true;
                    };
                    crate::placed_tile(world, uid).is_none_or(|(_, _, at)| {
                        let other = chunk_of(at);
                        other < chunk
                            || (other == chunk
                                && indices.get(uid.as_str()).is_none_or(|at| *at < index))
                    })
                });
                (inputs.terrain + before, index)
            })
            .collect()
    }

    /// This view's scene with `ghosts`, each at its place in the object
    /// list ([`Self::insertions`]), its identity past `offset`.
    fn ghosted(
        &self,
        mut ghosts: Vec<((usize, usize), WorldObject)>,
        offset: u32,
        tint: [f32; 4],
    ) -> Result<Ghosted, PreviewError> {
        let inputs = &self.slot_inputs;
        ghosts.sort_by_key(|(place, _)| *place);
        let own = &inputs.world_view.objects;
        let mut objects = Vec::with_capacity(own.len() + ghosts.len());
        let mut taken = 0;
        for ((place, _), ghost) in &ghosts {
            objects.extend_from_slice(&own[taken..*place]);
            objects.push(ghost.clone());
            taken = *place;
        }
        objects.extend_from_slice(&own[taken..]);
        let view = WorldView {
            objects,
            ..inputs.cell_view.clone()
        };
        let compiled = tilewright_render_world::compile(&view, inputs.limits)
            .map_err(|error| failure(error.to_string()))?;
        let slot = |quad: &Quad| (quad.depth, quad.painter_order);
        // A World quad is the same (identity, part) in both scenes.
        let new: HashMap<(SemanticId, u16), Slot> = compiled
            .quads()
            .iter()
            .map(|quad| ((quad.semantic_id, quad.part), slot(quad)))
            .collect();
        let slots: BTreeMap<Slot, Slot> = self
            .scene
            .quads()
            .iter()
            .filter(|quad| quad.layer == Layer::World)
            .filter_map(|quad| Some((slot(quad), *new.get(&(quad.semantic_id, quad.part))?)))
            .collect();
        let last = compiled
            .quads()
            .iter()
            .filter(|quad| quad.layer == Layer::World)
            .map(slot)
            .max();
        let last = slots.last_key_value().map(|(old, _)| *old).zip(last);
        let scene = SceneBundle::from_quads(
            compiled.revision(),
            compiled.clock_millis(),
            compiled.viewport(),
            compiled.clear_color(),
            compiled.quads().iter().map(|quad| {
                if quad.semantic_id.0 > offset {
                    Quad {
                        color: tint,
                        grayscale: 0.0,
                        glow: None,
                        pickable: false,
                        layer: Layer::World,
                        ..*quad
                    }
                } else {
                    *quad
                }
            }),
            inputs.limits,
        )
        .map_err(|error| failure(error.to_string()))?;
        Ok(Ghosted {
            scene,
            offset,
            slots,
            last,
            objects: ghosts.into_iter().map(|(_, ghost)| ghost).collect(),
        })
    }

    /// Terrain ghosts: the quads of `objects` whose identity is past `offset`, compiled by
    /// the shared renderer together with the World's own (the rest), each
    /// directly after the last World quad drawn before it.
    pub(crate) fn slotted(
        &self,
        objects: Vec<WorldObject>,
        offset: u32,
        tint: [f32; 4],
    ) -> Result<Vec<Quad>, PreviewError> {
        let inputs = &self.slot_inputs;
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
        Ok(quads)
    }
}
