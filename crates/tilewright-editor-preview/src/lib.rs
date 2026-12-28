// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

use std::sync::Arc;
use tilewright_render_api::{Error as RenderError, FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::ResourceProvider;
use tilewright_scene::{SceneBundle, SceneLimits, Viewport};

pub const RENDERER_COMPATIBILITY: &str = "scene-bundle-v3/0.10.0";

/// The resource identity of the cell reference art the cell scene draws
/// (`PreparedPreview::cell_scene`): the top of the range, above every
/// catalog resource.
pub const CELL_REFERENCE_RESOURCE: tilewright_scene::ResourceId =
    tilewright_scene::ResourceId(u64::MAX);

pub fn empty_scene(
    width: u32,
    height: u32,
    revision: u64,
) -> Result<SceneBundle, tilewright_scene::Error> {
    SceneBundle::new(
        revision,
        0,
        Viewport {
            width,
            height,
            scale_milli: 1_000,
        },
        [0.04, 0.05, 0.07, 1.0],
        [],
        SceneLimits::default(),
    )
}

pub fn render_scene<R: Renderer>(
    renderer: &mut R,
    scene: &SceneBundle,
    resources: Arc<dyn ResourceProvider>,
) -> Result<FrameOutput, RenderError> {
    renderer.render(RenderRequest { scene, resources })
}

mod animation;
mod bend;
mod catalog;
mod ghost;
pub mod loader;
pub mod mark;
mod placeholder;
mod prepare;
mod reach;
mod stack;
mod transition;
mod turn;
pub use animation::{
    CatalogAnimation, CatalogFrame, MAXIMUM_ANIMATION_FRAMES, MAXIMUM_FRAME_MILLIS,
    MINIMUM_REDRAW_MILLIS, next_change, next_redraw,
};
pub use bend::{BendLimit, LARGEST_ZOOM, bend_limit};
pub use catalog::{
    AnchorGrant, AnimationOf, EditArea, EditingCapabilities, FORMAT_1, FORMAT_2, Facing,
    HeightGrant, MAXIMUM_FACINGS, MAXIMUM_FOOTPRINT, MAXIMUM_HEIGHT, MAXIMUM_PALETTE_ENTRIES,
    MAXIMUM_PALETTE_NAME_BYTES, MAXIMUM_PALETTE_WEIGHT, MAXIMUM_PALETTES, MAXIMUM_ROAD_BANK_WIDTH,
    MAXIMUM_ROAD_CARVE_DEPTH, MAXIMUM_ROAD_RADIUS, MAXIMUM_ROAD_STYLE_NAME_BYTES,
    MAXIMUM_ROAD_STYLES, MAXIMUM_SCALE, MAXIMUM_SCATTER_DENSITY, MAXIMUM_SCATTER_DISTANCE,
    MAXIMUM_SCATTER_ENTRIES, MAXIMUM_SCATTER_GROUND, MAXIMUM_SCATTER_NAME_BYTES,
    MAXIMUM_SCATTER_WEIGHT, MAXIMUM_SCATTERS, MAXIMUM_STAMP_MEMBER_OFFSET, MAXIMUM_STAMP_MEMBERS,
    MAXIMUM_STAMP_NAME_BYTES, MAXIMUM_STAMPS, ObjectGrant, ObjectScatter, Palette, Placement,
    PreviewCatalog, ROAD_WALL_MASKS, RoadBank, RoadHeights, RoadPaint, RoadStyle, RoadWalls,
    ScatterEntry, ScatterGround, Stamp, StampMember, VariantArt, ZoneGrant, catalog_parse_limits,
    placed_tile,
};
pub use ghost::{GhostError, Ghosted, MAXIMUM_OBJECT_GHOSTS};
pub use loader::ReadyResources;
pub use placeholder::{MAXIMUM_LISTED_UNMAPPED, placeholder_resources};
pub use prepare::prepare;
use sha2::{Digest, Sha256};
pub use stack::{PixelStack, Silhouette};
use std::{collections::BTreeMap, fmt};
use tilewright_render_world::Camera;
use tilewright_scene::SemanticId;
pub use transition::{
    DerivedChange, StaleOverride, TerrainEdit, TransitionPreview, WhatIf, transition_preview,
};
pub use turn::{Turn, turned_pan};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SelectionKey {
    Object {
        uid: String,
    },
    Cell {
        plane: String,
        layer: i32,
        grid: String,
        x: i64,
        y: i64,
    },
}

#[derive(Clone, Debug)]
pub struct ViewSpec {
    pub plane: String,
    pub layer: i32,
    pub bounds: [i64; 4],
    pub camera: Camera,
    pub frame_revision: u64,
    /// Terrain mask target. Required when terrain picking is desired.
    pub grid: Option<String>,
    /// Render layers of the World profile this view does not draw: view
    /// state only, never written to the World (ADR 0021, E3). A hidden
    /// ground layer emits none of its terrain cells and a hidden render
    /// layer none of its placed objects, so neither is drawn or picked.
    /// The cell reference scene for `grid` is unaffected. Empty, the
    /// default, draws every layer. Each name must be a render layer of
    /// the profile, or preparing the view is refused.
    pub hidden_layers: std::collections::BTreeSet<String>,
    /// Quarter turns clockwise the view is turned (ADR 0022), 0 to 3:
    /// view state only, never written to the World. Isometric views only;
    /// a top-down view with a nonzero turn is refused. Everything else in
    /// the view, `bounds` and the camera's centre included, stays in plane
    /// tile coordinates; the preview turns the plane before the renderer
    /// projects it. 0, the default, is the view as before.
    pub rotation: u8,
    /// The view clock in milliseconds (ADR 0023): view state only, never
    /// written to the World. It chooses each animation's frame, as the
    /// shared renderer's `WorldView::clock_millis`. 0, the default, is the
    /// view as before: every still, and each animation at its phase.
    pub clock_millis: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct PreviewLimits {
    pub maximum_catalog_bytes: usize,
    pub maximum_catalog_values: usize,
    pub maximum_entries: usize,
    pub maximum_resource_bytes: usize,
    /// The budget for loaded art: the art read and kept for views and
    /// palette rows, least recently used first out (ADR 0021), not the
    /// catalog's whole art.
    pub maximum_total_resource_bytes: usize,
    pub maximum_cells: usize,
    pub maximum_objects: usize,
    pub maximum_chunks: usize,
    pub scene: SceneLimits,
}
impl Default for PreviewLimits {
    fn default() -> Self {
        Self {
            // About 10,000 sprites fit with room to spare: a library of
            // 16,384 resources and prototypes, pretty-printed, is about
            // 7.3 MB and 213,000 values (ADR 0021).
            maximum_catalog_bytes: 8 * 1024 * 1024,
            maximum_catalog_values: 262_144,
            maximum_entries: 16_384,
            maximum_resource_bytes: tilewright_render_resources::DEFAULT_MAXIMUM_RESOURCE_BYTES,
            maximum_total_resource_bytes: 64 * 1024 * 1024,
            maximum_cells: 4096,
            maximum_objects: 16384,
            maximum_chunks: 8192,
            scene: SceneLimits::default(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreviewDiagnostic {
    pub code: &'static str,
    pub message: String,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreviewError(pub String);
impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for PreviewError {}
pub(crate) fn failure(s: impl Into<String>) -> PreviewError {
    PreviewError(s.into())
}
pub(crate) fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub struct PreparedPreview {
    pub scene: SceneBundle,
    pub cell_scene: SceneBundle,
    /// See [`PreparedPreview::cell_slots`]: filled on first use.
    cell_slots: std::sync::OnceLock<Option<CellSlots>>,
    /// See [`PreparedPreview::scene_epoch`].
    scene_epoch: u64,
    slot_inputs: prepare::SlotInputs,
    pub resources: Arc<dyn ResourceProvider>,
    pub picks: BTreeMap<SemanticId, SelectionKey>,
    pub cell_picks: BTreeMap<SemanticId, SelectionKey>,
    pub source_revision: [u8; 32],
    pub catalog_revision: [u8; 32],
    pub frame_revision: u64,
    pub diagnostics: Vec<PreviewDiagnostic>,
    /// The catalog resources this view draws, and those of them whose art
    /// was not loaded when it was prepared ([`loader::prepare_view`] loads
    /// them).
    pub(crate) used: std::collections::BTreeSet<u64>,
    pub(crate) unloaded: Vec<u64>,
    /// The art `resources` serves, held by this preview: the catalog art
    /// it draws and its ghosts' (see [`PreparedPreview::ghost_quads`] and
    /// [`PreparedPreview::object_ghosts`]).
    pub(crate) art: Arc<loader::PreparedResources>,
    /// [`PreviewCatalog::project_art_resources`] of the catalog this was
    /// prepared with: when nonzero, project art is loaded and every image
    /// made of this preview carries [`mark`]'s mark.
    pub project_art_resources: usize,
}
/// For each cell-scene identity, where that cell falls in the World scene's
/// draw order: the `(depth, painter order)` of the last World quad drawn
/// before it, or `None` before the whole World.
pub type CellSlots = BTreeMap<SemanticId, Option<(i16, u32)>>;

impl PreparedPreview {
    /// Where each cell falls in the World scene's draw order (see
    /// [`CellSlots`]), from the shared renderer's own ordering of the World
    /// and the cell reference objects compiled together. Computed on first
    /// use and kept with this prepared scene, so a session that never shows
    /// an overlay never pays for it. `None` when that combined scene cannot
    /// be compiled within twice the scene limits.
    pub fn cell_slots(&self) -> Option<&CellSlots> {
        self.cell_slots
            .get_or_init(|| prepare::cell_slots(&self.scene, &self.slot_inputs))
            .as_ref()
    }
    /// How many times [`Self::retime`] changed which World quads the scene
    /// draws, or their order, by `(semantic_id, part)`: 0 as prepared.
    /// What depends only on which quads are drawn and where (the cell
    /// slots, and the ghosts and marks made from them) stays valid while it
    /// stays the same, whatever the clock. What copies the quads themselves
    /// (such as [`Self::tile_copies`]) shows their frame, so
    /// it follows the clock and must be made from the current scene.
    pub const fn scene_epoch(&self) -> u64 {
        self.scene_epoch
    }
    /// The view clock this scene was compiled at (ADR 0023).
    pub fn clock_millis(&self) -> u64 {
        self.scene.clock_millis()
    }
    /// This view at view clock `clock_millis` (ADR 0023): the World scene
    /// compiled again from the same objects, so each animation shows its
    /// frame at that clock, exactly as preparing the view with that clock
    /// would. The objects, picks, art and cell scene do not depend on the
    /// clock and are kept. Which quads are drawn can (a quad wholly outside
    /// the viewport is dropped, and a frame's size decides that): only when
    /// the drawn quads' `(semantic_id, part)` sequence changes are the cell
    /// slots dropped, to be worked out again on next use, and
    /// [`Self::scene_epoch`] stepped. Ghosts are made at the new clock. A
    /// pick or a mask made after this sees the frame now drawn.
    ///
    /// # Errors
    /// When the renderer refuses the scene; the preview is then unchanged.
    pub fn retime(&mut self, clock_millis: u64) -> Result<(), PreviewError> {
        if clock_millis == self.scene.clock_millis() {
            return Ok(());
        }
        let inputs = &mut self.slot_inputs;
        let before = inputs.world_view.clock_millis;
        inputs.world_view.clock_millis = clock_millis;
        let scene = match tilewright_render_world::compile(&inputs.world_view, inputs.limits) {
            Ok(scene) => scene,
            Err(error) => {
                inputs.world_view.clock_millis = before;
                return Err(failure(error.to_string()));
            }
        };
        inputs.cell_view.clock_millis = clock_millis;
        // The renderer drops a quad wholly outside the viewport, and a
        // frame's size decides that: only then do the cell slots, which
        // follow the drawn quads, need working out again. Comparing the
        // quads' identities in draw order is O(quads), far less than the
        // compile the slots take.
        let identities = |scene: &SceneBundle| {
            scene
                .quads()
                .iter()
                .map(|quad| (quad.semantic_id, quad.part))
                .collect::<Vec<_>>()
        };
        let changed = identities(&self.scene) != identities(&scene);
        self.scene = scene;
        if changed {
            self.cell_slots = std::sync::OnceLock::new();
            self.scene_epoch = self.scene_epoch.saturating_add(1);
        }
        Ok(())
    }
    /// The first clock after `clock_millis` at which this view looks
    /// different ([`next_change`]): `None` when it never will.
    pub fn next_change(&self, clock_millis: u64) -> Option<u64> {
        next_change(&self.slot_inputs.world_view.objects, clock_millis)
    }
    /// The longest period among the animations this view draws, in
    /// milliseconds, `None` when none changes frame.
    pub fn longest_period(&self) -> Option<u64> {
        self.slot_inputs
            .world_view
            .objects
            .iter()
            .filter_map(|object| object.animation.period_millis())
            .max()
    }
    /// Make this prepared scene's cell slots unavailable, exactly as a
    /// failed ordering compile does, unless they were already computed.
    /// Returns whether they are now unavailable. For tests of the fallback.
    #[doc(hidden)]
    pub fn withhold_cell_slots(&self) -> bool {
        self.cell_slots.get_or_init(|| None).is_none()
    }
    /// Exact reference masks on demand; the caller revalidates rooted catalog/resources
    /// before accepting input. Coordinates are physical pixels in this compiled viewport.
    pub fn pick(
        &self,
        generation: u64,
        x: u32,
        y: u32,
        terrain: bool,
    ) -> Result<Option<SelectionKey>, PreviewError> {
        self.check_generation(generation)?;
        let viewport = self.scene_for(terrain).viewport();
        if x >= viewport.width || y >= viewport.height {
            return Err(failure("pick outside viewport"));
        }
        self.mask(generation, terrain)?.pick(x, y)
    }

    /// Render one exact reference mask for this frame, so a gesture can map
    /// many pointer samples without a render per sample. The mask belongs to
    /// `generation` only; callers discard it when the frame or viewport changes.
    pub fn mask(&self, generation: u64, terrain: bool) -> Result<PickMask, PreviewError> {
        self.check_generation(generation)?;
        let scene = self.scene_for(terrain);
        let viewport = scene.viewport();
        let mut renderer = tilewright_render_testkit::ReferenceRenderer::new(
            tilewright_render_api::TargetDescriptor {
                kind: tilewright_render_api::TargetKind::Offscreen,
                width: viewport.width,
                height: viewport.height,
                backend: tilewright_render_api::BackendPreference::Automatic,
            },
        )
        .map_err(|e| failure(e.to_string()))?;
        let frame = render_scene(&mut renderer, scene, self.resources.clone())
            .map_err(|e| failure(e.to_string()))?;
        let expected = u64::from(frame.width) * u64::from(frame.height);
        if usize::try_from(expected).ok() != Some(frame.semantic_ids.len()) {
            return Err(failure("invalid renderer mask"));
        }
        Ok(PickMask {
            generation,
            width: frame.width,
            height: frame.height,
            ids: frame.semantic_ids,
            picks: if terrain {
                self.cell_picks.clone()
            } else {
                self.picks.clone()
            },
        })
    }

    /// The World scene drawn by the CPU reference renderer, the one every
    /// mask comes from: no cell scene, overlay or interface.
    pub fn reference_frame(&self) -> Result<ReferenceFrame, PreviewError> {
        let viewport = self.scene.viewport();
        let mut renderer = tilewright_render_testkit::ReferenceRenderer::new(
            tilewright_render_testkit::offscreen_target(viewport.width, viewport.height),
        )
        .map_err(|e| failure(e.to_string()))?;
        let frame = render_scene(&mut renderer, &self.scene, self.resources.clone())
            .map_err(|e| failure(e.to_string()))?;
        Ok(ReferenceFrame {
            width: frame.width,
            height: frame.height,
            rgba8: frame.rgba8,
        })
    }

    /// Where the compiled World and cell scenes put their quads in this
    /// viewport, as the renderer compiled them. The renderer drops a quad
    /// that lies wholly outside the viewport (one that reaches into it
    /// keeps its full corners), so [`Extent::undrawn`] counts the
    /// identities, World objects and view cells, with no quad left.
    pub fn extent(&self) -> Extent {
        let mut bounds: Option<[f32; 4]> = None;
        let mut drawn = std::collections::BTreeSet::new();
        for (cell, quad) in self
            .scene
            .quads()
            .iter()
            .map(|quad| (false, quad))
            .chain(self.cell_scene.quads().iter().map(|quad| (true, quad)))
        {
            drawn.insert((cell, quad.semantic_id));
            for [x, y] in quad.positions {
                let box_ = bounds.get_or_insert([x, y, x, y]);
                *box_ = [
                    box_[0].min(x),
                    box_[1].min(y),
                    box_[2].max(x),
                    box_[3].max(y),
                ];
            }
        }
        let undrawn = self
            .picks
            .keys()
            .filter(|id| !drawn.contains(&(false, **id)))
            .chain(
                self.cell_picks
                    .keys()
                    .filter(|id| !drawn.contains(&(true, **id))),
            )
            .count();
        Extent { bounds, undrawn }
    }

    fn check_generation(&self, generation: u64) -> Result<(), PreviewError> {
        if generation == 0 || generation != self.frame_revision {
            return Err(failure("stale preview frame"));
        }
        Ok(())
    }

    fn scene_for(&self, terrain: bool) -> &SceneBundle {
        if terrain {
            &self.cell_scene
        } else {
            &self.scene
        }
    }
}

/// One frame of the CPU reference renderer: `width` × `height` RGBA8
/// pixels, rows top to bottom.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReferenceFrame {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

/// See [`PreparedPreview::extent`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    /// `[min x, min y, max x, max y]` over every corner of every quad, in
    /// physical pixels of the viewport; `None` when there is no quad.
    pub bounds: Option<[f32; 4]>,
    /// Pick identities of either scene with no quad in it.
    pub undrawn: usize,
}

/// An exact semantic mask for one prepared frame and its pick identities.
#[derive(Clone, Debug)]
pub struct PickMask {
    generation: u64,
    width: u32,
    height: u32,
    ids: Vec<u32>,
    picks: BTreeMap<SemanticId, SelectionKey>,
}
impl PickMask {
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    /// Physical `[width, height]` of the frame this mask was rendered for.
    pub const fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }
    /// The semantic selection under physical pixel `x, y`, if any.
    pub fn pick(&self, x: u32, y: u32) -> Result<Option<SelectionKey>, PreviewError> {
        if x >= self.width || y >= self.height {
            return Err(failure("pick outside viewport"));
        }
        let index = usize::try_from(u64::from(y) * u64::from(self.width) + u64::from(x))
            .map_err(|_| failure("pixel index overflow"))?;
        let id = SemanticId(
            *self
                .ids
                .get(index)
                .ok_or_else(|| failure("invalid renderer mask"))?,
        );
        if id.0 == 0 {
            return Ok(None);
        }
        self.picks
            .get(&id)
            .cloned()
            .map(Some)
            .ok_or_else(|| failure("renderer returned unknown semantic ID"))
    }
}

/// The view window for a camera centred on `center` (plane tile
/// coordinates, as [`Camera::center`]): of the tiling of the plane by
/// windows the size of `home` (the catalog's own view bounds) placed from
/// it, the one that holds the tile under the centre. `home` itself while
/// that tile is inside it, so panning back always returns to it exactly.
/// A pure function of `home` and the tile: the path the camera took plays no
/// part. `home` when the centre is not a finite tile within ±2^53 or the
/// window would overflow. Pure: the caller checks the cell budget
/// ([`PreviewCatalog::with_view_bounds`]).
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn follow_camera(home: [i64; 4], center: [f64; 2]) -> [i64; 4] {
    // Within ±2^53 every tile is an exact f64.
    const LIMIT: f64 = 9_007_199_254_740_992.0;
    let mut window = home;
    for axis in 0..2 {
        let at = center[axis].floor();
        if !at.is_finite() || at.abs() > LIMIT {
            return home;
        }
        let (start, size) = (home[axis], home[axis + 2]);
        let moved = (at as i64)
            .checked_sub(start)
            .map(|offset| offset.div_euclid(size))
            .and_then(|step| step.checked_mul(size))
            .and_then(|offset| start.checked_add(offset))
            .filter(|start| start.checked_add(size).is_some());
        match moved {
            Some(start) => window[axis] = start,
            None => return home,
        }
    }
    window
}

pub(crate) fn validate_bounds(bounds: [i64; 4], limits: PreviewLimits) -> Result<(), PreviewError> {
    if bounds[2] <= 0
        || bounds[3] <= 0
        || bounds[0].checked_add(bounds[2]).is_none()
        || bounds[1].checked_add(bounds[3]).is_none()
        || bounds[2]
            .checked_mul(bounds[3])
            .and_then(|v| usize::try_from(v).ok())
            .is_none_or(|v| v > limits.maximum_cells)
    {
        return Err(failure("invalid or over-budget view bounds"));
    }
    Ok(())
}
