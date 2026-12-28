// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Ghosts: what an edit would draw, in its own art and in its own place in
//! the World's draw order, over a view that is already prepared. Terrain
//! ghosts are made in [`crate::PreparedPreview::ghost_quads`]; this module
//! makes those of objects an edit would place (ADR 0025) and holds what
//! both share.
use crate::placeholder::Placeholders;
use crate::prepare::Adapter;
use crate::turn::Turn;
use crate::{
    PreparedPreview, PreviewCatalog, PreviewError, PreviewLimits, ReadyResources, ViewSpec,
    failure, loader,
};
use std::collections::{BTreeMap, BTreeSet};
use tilewright_render_world::{WorldObject, WorldView};
use tilewright_scene::{Layer, Quad, SemanticId};
use tilewright_source::{Object, SourceRoot, World};

/// A World quad's place in the draw order: its depth and painter order.
type Slot = (i16, u32);

/// The most ghosts of one edit.
pub const MAXIMUM_OBJECT_GHOSTS: usize = 4096;

impl PreparedPreview {
    /// Ghosts of `objects`, each as an edit would place it on its plane
    /// tile of this view: drawn as preparing the view with it would draw it
    /// (its facing, its variant there, its footprint, height and `z`),
    /// unpickable, in `tint`. Each takes its place in the draw order as the
    /// top of its tile's stack, as [`Self::ghost_quads`] places a tile.
    ///
    /// Their art is loaded as a palette row's is, beside the view's, and
    /// held by this preview's resources until the next call. `view` is what
    /// this preview was prepared with.
    ///
    /// # Errors
    /// When a prototype has no art that can be used, a tile is outside the
    /// view, or the ghosts do not fit the scene limits; the caller then
    /// marks the tiles instead.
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
    ) -> Result<Vec<Quad>, PreviewError> {
        let keep = |art| {
            *self
                .art
                .placed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = art;
        };
        keep(BTreeMap::new());
        if objects.is_empty() {
            return Ok(Vec::new());
        }
        if view.frame_revision != self.frame_revision
            || world.source_digest() != self.source_revision
            || catalog.revision() != self.catalog_revision
        {
            return Err(failure("ghosts of another view"));
        }
        if objects.len() > MAXIMUM_OBJECT_GHOSTS {
            return Err(failure("too many ghosts"));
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
            turn: Turn::new(view.rotation)?,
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
        // After every placed object: an edit puts an object on top of its
        // tile's stack, and equal order keys keep list order.
        let mut all = inputs.world_view.objects.clone();
        for (index, (object, tile)) in objects.iter().enumerate() {
            if catalog.placement(&object.proto).is_none() {
                return Err(failure(format!("{} has no art", object.proto)));
            }
            let id = u32::try_from(index + 1)
                .ok()
                .and_then(|index| offset.checked_add(index))
                .ok_or_else(|| failure("ghost identity overflow"))?;
            // An object has a uid only once it is placed.
            let mut object = object.clone();
            object.uid.get_or_insert_with(|| "ghost".into());
            let ghost = adapter.ghost(&object, *tile, &mut placeholders)?;
            all.push(WorldObject {
                semantic_id: SemanticId(id),
                ..ghost
            });
        }
        let used: BTreeSet<u64> = std::mem::take(&mut placeholders.used);
        loader::ensure_rows(root, cache, &used, limits)?;
        let held = cache.held(&used).0;
        if used.iter().any(|id| !held.contains_key(id)) || !placeholders.findings().is_empty() {
            return Err(failure(
                "the art is broken or does not fit beside the view's",
            ));
        }
        let quads = self.slotted(all, offset, tint)?;
        keep(held);
        Ok(quads)
    }

    /// The quads of `objects` whose identity is past `offset`, compiled by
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
