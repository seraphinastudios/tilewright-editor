// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Everything drawn under one pixel, and where one selection is drawn
//! (ADR 0024). Both ask the same question of a scene's quads as the CPU
//! reference renderer's mask, which every pick comes from: a quad is drawn
//! at a pixel when the shared rasteriser covers it there and its art, as
//! the shared sampling and shading give it, is not fully transparent. The
//! order is the prepared scene's own: its quads are stored in draw order.
//! Nothing is projected or ordered here.

use crate::{PreparedPreview, PreviewError, SelectionKey, failure};
use std::collections::{BTreeSet, HashMap};
use tilewright_render_resources::{
    DEFAULT_MAXIMUM_RESOURCE_BYTES, ResourceRequest, Rgba8Image, for_each_quad_pixel, quad_frame,
    quad_pixel_bounds, sample_quad_rgba8, shade_quad_rgba8,
};
use tilewright_scene::{Digest256, Quad, ResourceId, SemanticId, TextureRect};

/// The largest image side and pixel count decoded, the reference
/// renderer's own.
const MAXIMUM_IMAGE_SIDE: u32 = 8_192;
const MAXIMUM_IMAGE_PIXELS: u64 = 16_777_216;

/// What is drawn under one pixel of a prepared World scene
/// ([`PreparedPreview::stack`]).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PixelStack {
    /// Front to back, each selection once, at its frontmost part: at most
    /// the maximum asked for.
    pub keys: Vec<SelectionKey>,
    /// How many selections are drawn there in all.
    pub total: usize,
}

impl PixelStack {
    /// How many selections drawn there `keys` leaves out.
    #[must_use]
    pub fn more(&self) -> usize {
        self.total.saturating_sub(self.keys.len())
    }
}

/// The pixels of the viewport one selection's own art covers, whatever is
/// drawn over it ([`PreparedPreview::silhouette`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Silhouette {
    /// The box of the drawn quads in the viewport, in physical pixels.
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
    /// `width` × `height`, rows top to bottom: whether the art is there.
    pub covered: Vec<bool>,
}

/// The decoded images of one query, each loaded once, through the prepared
/// view's own resources.
#[derive(Default)]
struct Images(HashMap<(ResourceId, u64, Digest256), Rgba8Image>);

impl Images {
    fn of(
        &mut self,
        prepared: &PreparedPreview,
        quad: &Quad,
    ) -> Result<(&Rgba8Image, TextureRect), PreviewError> {
        let key = (
            quad.resource_id,
            quad.resource_revision,
            quad.resource_digest,
        );
        let image = match self.0.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let blob = prepared
                    .resources
                    .load(ResourceRequest {
                        id: quad.resource_id,
                        revision: quad.resource_revision,
                        digest: quad.resource_digest,
                        maximum_bytes: DEFAULT_MAXIMUM_RESOURCE_BYTES,
                    })
                    .map_err(|error| failure(error.to_string()))?;
                entry.insert(
                    Rgba8Image::decode(&blob, MAXIMUM_IMAGE_SIDE, MAXIMUM_IMAGE_PIXELS)
                        .map_err(|error| failure(error.to_string()))?,
                )
            }
        };
        let frame = quad_frame(quad, image).map_err(|error| failure(error.to_string()))?;
        Ok((image, frame))
    }
}

/// Whether `quad`'s art shows at texture coordinates `uv`: what makes the
/// reference renderer write its identity there. Pickable quads never glow.
fn shows(
    quad: &Quad,
    (image, frame): (&Rgba8Image, TextureRect),
    [u, v]: [f32; 2],
    clock: u64,
) -> bool {
    let texel = sample_quad_rgba8(image, frame, u, v, quad.sampling);
    shade_quad_rgba8(texel, quad, clock)[3] != 0
}

impl PreparedPreview {
    /// Everything drawn under physical pixel `x, y` of the World scene,
    /// front to back, at most `maximum` of it, and how many there are. The
    /// first is always what [`Self::pick`] gives there (tested); an empty
    /// stack is its `None`. Ground cells are part of it, as they are of a
    /// pick, normally last. Hidden layers are not in the scene, so not in
    /// the stack. Only the quads over the pixel are looked at, so this
    /// costs far less than a mask of the frame.
    ///
    /// # Errors
    /// A stale `generation`, a pixel outside the viewport, or art that
    /// cannot be read.
    pub fn stack(
        &self,
        generation: u64,
        x: u32,
        y: u32,
        maximum: usize,
    ) -> Result<PixelStack, PreviewError> {
        self.check_generation(generation)?;
        let viewport = self.scene.viewport();
        if x >= viewport.width || y >= viewport.height {
            return Err(failure("pick outside viewport"));
        }
        // The viewport cut right and below the pixel: the same pixels, with
        // the same coverage, up to it.
        let (width, height) = (x + 1, y + 1);
        let mut images = Images::default();
        let mut seen: BTreeSet<SemanticId> = BTreeSet::new();
        let mut stack = PixelStack::default();
        // Quads are stored in draw order, so the last is in front.
        for quad in self.scene.quads().iter().rev() {
            if !quad.pickable || seen.contains(&quad.semantic_id) {
                continue;
            }
            let bounds = quad_pixel_bounds(quad, width, height);
            if bounds.right != width || bounds.bottom != height || bounds.left > x || bounds.top > y
            {
                continue;
            }
            // A pixel is in one of a quad's two triangles, or in both when
            // the quad folds over itself.
            let mut hits = [None; 2];
            for_each_quad_pixel(quad, width, height, |column, row, _, u, v| {
                if (column, row) == (x, y)
                    && let Some(free) = hits.iter_mut().find(|hit| hit.is_none())
                {
                    *free = Some([u, v]);
                }
            });
            if hits[0].is_none() {
                continue;
            }
            let art = images.of(self, quad)?;
            let clock = self.scene.clock_millis();
            if !hits.iter().flatten().any(|uv| shows(quad, art, *uv, clock)) {
                continue;
            }
            seen.insert(quad.semantic_id);
            stack.total += 1;
            if stack.keys.len() < maximum {
                stack.keys.push(
                    self.picks
                        .get(&quad.semantic_id)
                        .cloned()
                        .ok_or_else(|| failure("renderer returned unknown semantic ID"))?,
                );
            }
        }
        Ok(stack)
    }

    /// The World-scene quads that draw `key`, in draw order: none when it
    /// is not drawn in this view.
    pub fn quads_of(&self, key: &SelectionKey) -> Vec<Quad> {
        let Some(id) = self
            .picks
            .iter()
            .find_map(|(id, picked)| (picked == key).then_some(*id))
        else {
            return Vec::new();
        };
        self.scene
            .quads()
            .iter()
            .filter(|quad| quad.pickable && quad.semantic_id == id)
            .copied()
            .collect()
    }

    /// The pixels `quads`, of this preview's World scene, draw in its
    /// viewport on their own, by the rule of [`Self::stack`]; `None` when
    /// they reach none.
    ///
    /// # Errors
    /// Art that cannot be read.
    pub fn silhouette(&self, quads: &[Quad]) -> Result<Option<Silhouette>, PreviewError> {
        let viewport = self.scene.viewport();
        let Some([left, top, right, bottom]) = quads
            .iter()
            .map(|quad| quad_pixel_bounds(quad, viewport.width, viewport.height))
            .filter(|bounds| bounds.left < bounds.right && bounds.top < bounds.bottom)
            .map(|bounds| [bounds.left, bounds.top, bounds.right, bounds.bottom])
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
        else {
            return Ok(None);
        };
        let (width, height) = (right - left, bottom - top);
        let mut covered = vec![false; width as usize * height as usize];
        let mut images = Images::default();
        for quad in quads {
            let art = images.of(self, quad)?;
            let clock = self.scene.clock_millis();
            // Neighbouring pixels mostly sample the same colour, and shading
            // it is most of the work.
            let mut last = None;
            for_each_quad_pixel(quad, viewport.width, viewport.height, |x, y, _, u, v| {
                if (left..right).contains(&x) && (top..bottom).contains(&y) {
                    let index = (y - top) as usize * width as usize + (x - left) as usize;
                    if covered[index] {
                        return;
                    }
                    let texel = sample_quad_rgba8(art.0, art.1, u, v, quad.sampling);
                    covered[index] = match last {
                        Some((shaded, shows)) if shaded == texel => shows,
                        _ => {
                            let shows = shade_quad_rgba8(texel, quad, clock)[3] != 0;
                            last = Some((texel, shows));
                            shows
                        }
                    };
                }
            });
        }
        Ok(covered.contains(&true).then_some(Silhouette {
            left,
            top,
            width,
            height,
            covered,
        }))
    }
}
