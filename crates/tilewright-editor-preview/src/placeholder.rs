// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Placeholder art (ADR 0021): what the preview draws for a prototype the
//! catalog does not map, generated here, one image per anchor. A grey
//! checker with a dark rim, so it reads as "art missing" rather than as
//! anyone's art: `ground` art is the tile's own shape (a diamond in
//! isometric, a square top-down), `standing` art an upright card half a
//! tile wide and a tile tall. Projection and drawing stay the renderer's.

use crate::{PreviewError, failure, hash};
use std::collections::{BTreeMap, BTreeSet};
use tilewright_render_world::{Anchor, Projection, TextureRef};
use tilewright_scene::{Digest256, ResourceId};

/// The resource identities of the `ground` and `standing` placeholder art
/// under a catalog of `resources` resources: the two after the catalog's
/// own (`1..=resources`), so an interface composed above the highest
/// identity a frame draws still has room (the reserved top of the range
/// stays the cell reference art's alone).
#[must_use]
pub fn placeholder_resources(resources: usize) -> (ResourceId, ResourceId) {
    let base = resources as u64;
    (ResourceId(base + 1), ResourceId(base + 2))
}
/// Most prototype names the placeholder finding lists; the rest are
/// counted.
pub const MAXIMUM_LISTED_UNMAPPED: usize = 8;

const LIGHT: [u8; 4] = [168, 168, 168, 255];
const DARK: [u8; 4] = [104, 104, 104, 255];
const RIM: [u8; 4] = [48, 48, 48, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// What placeholder art stood in for, and how often: the objects and
/// terrain tiles it drew, and the names (prototypes, or resource paths
/// with the reason) in byte order.
#[derive(Default)]
pub(crate) struct Tally {
    pub(crate) names: BTreeMap<String, String>,
    pub(crate) objects: usize,
    pub(crate) cells: usize,
}
impl Tally {
    fn count(&mut self, name: &str, why: &str, ground: bool) {
        if !self.names.contains_key(name) {
            self.names.insert(name.to_owned(), why.to_owned());
        }
        if ground {
            self.cells += 1;
        } else {
            self.objects += 1;
        }
    }
    fn drawn(&self) -> String {
        match (self.objects, self.cells) {
            (objects, 0) => plural(objects, "object"),
            (0, cells) => plural(cells, "terrain tile"),
            (objects, cells) => format!(
                "{} and {}",
                plural(objects, "object"),
                plural(cells, "terrain tile")
            ),
        }
    }
    /// The first [`MAXIMUM_LISTED_UNMAPPED`] names, each with its reason
    /// when it has one, then how many more.
    fn listed(&self) -> String {
        let listed: Vec<String> = self
            .names
            .iter()
            .take(MAXIMUM_LISTED_UNMAPPED)
            .map(|(name, why)| {
                if why.is_empty() {
                    name.clone()
                } else {
                    format!("{name} ({why})")
                }
            })
            .collect();
        let more = self.names.len() - listed.len();
        let names = listed.join(", ");
        if more > 0 {
            format!("{names} and {more} more")
        } else {
            names
        }
    }
}

/// The placeholder art one prepare uses, made on first use, what it stood
/// in for, and the catalog art the prepare drew.
pub(crate) struct Placeholders {
    projection: Projection,
    /// The catalog's resource count: see [`placeholder_resources`].
    resources: usize,
    maximum_bytes: usize,
    pub(crate) ground: Option<(TextureRef, Vec<u8>)>,
    pub(crate) standing: Option<(TextureRef, Vec<u8>)>,
    /// Prototypes the catalog does not map.
    pub(crate) unmapped: Tally,
    /// Catalog resources whose art is broken, by path.
    pub(crate) broken: Tally,
    /// The catalog resources drawn.
    pub(crate) used: BTreeSet<u64>,
}

impl Placeholders {
    pub(crate) fn new(projection: Projection, resources: usize, maximum_bytes: usize) -> Self {
        Self {
            projection,
            resources,
            maximum_bytes,
            ground: None,
            standing: None,
            unmapped: Tally::default(),
            broken: Tally::default(),
            used: BTreeSet::new(),
        }
    }

    /// The placeholder art drawn for unmapped `proto` as terrain
    /// (`ground`) or as a placed object, counted for the finding.
    pub(crate) fn stand_in(
        &mut self,
        proto: &str,
        ground: bool,
    ) -> Result<(TextureRef, Anchor), PreviewError> {
        self.unmapped.count(proto, "", ground);
        let anchor = if ground {
            Anchor::Ground
        } else {
            Anchor::Standing
        };
        Ok((self.texture(anchor)?, anchor))
    }

    /// The placeholder art drawn, with the resource's own anchor, for a
    /// mapped prototype whose resource at `path` is broken (`why`).
    pub(crate) fn stand_in_broken(
        &mut self,
        path: &str,
        why: &str,
        anchor: Anchor,
        ground: bool,
    ) -> Result<(TextureRef, Anchor), PreviewError> {
        self.broken.count(path, why, ground);
        Ok((self.texture(anchor)?, anchor))
    }

    fn texture(&mut self, anchor: Anchor) -> Result<TextureRef, PreviewError> {
        let slot = match anchor {
            Anchor::Ground => &mut self.ground,
            Anchor::Standing => &mut self.standing,
        };
        if let Some((texture, _)) = slot {
            return Ok(*texture);
        }
        let made = art(self.projection, anchor, self.resources, self.maximum_bytes)?;
        let texture = made.0;
        *slot = Some(made);
        Ok(texture)
    }

    /// Adds the placeholder art drawn to `memory`, the prepared view's own
    /// resources.
    pub(crate) fn serve_from(&mut self, memory: &mut crate::loader::MemoryResources) {
        for (texture, bytes) in [self.ground.take(), self.standing.take()]
            .into_iter()
            .flatten()
        {
            memory.0.insert(texture.id.0, (texture, bytes));
        }
    }

    /// The findings, one for unmapped prototypes and one for broken art,
    /// each only when that placeholder art was drawn.
    pub(crate) fn findings(&self) -> Vec<crate::PreviewDiagnostic> {
        let mut findings = Vec::new();
        if !self.unmapped.names.is_empty() {
            findings.push(crate::PreviewDiagnostic {
                code: "preview.placeholder-art",
                message: format!(
                    "The catalog maps no art for {} in the view, so placeholder art draws {}: {}.",
                    plural(self.unmapped.names.len(), "prototype"),
                    self.unmapped.drawn(),
                    self.unmapped.listed(),
                ),
            });
        }
        if !self.broken.names.is_empty() {
            findings.push(crate::PreviewDiagnostic {
                code: "preview.broken-art",
                message: format!(
                    "{} the view draws cannot be used, so placeholder art draws {}: {}.",
                    capitalised(&plural(self.broken.names.len(), "art file")),
                    self.broken.drawn(),
                    self.broken.listed(),
                ),
            });
        }
        findings
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// The tile's drawn width and height in the projection.
fn tile(projection: Projection) -> (u32, u32) {
    match projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => (tile_width, tile_height),
        Projection::TopDown { tile_size } => (tile_size, tile_size),
    }
}

/// The width and height of the placeholder art for `anchor` in
/// `projection`.
pub(crate) fn size(projection: Projection, anchor: Anchor) -> (u32, u32) {
    let (tile_width, tile_height) = tile(projection);
    match anchor {
        Anchor::Ground => (tile_width, tile_height),
        Anchor::Standing => ((tile_width / 2).max(8), tile_width.max(16)),
    }
}

/// The placeholder art for `anchor` in `projection`, as an ATX1 image and
/// the texture that names it. Deterministic: the same projection always
/// gives the same bytes.
pub(crate) fn art(
    projection: Projection,
    anchor: Anchor,
    resources: usize,
    maximum_bytes: usize,
) -> Result<(TextureRef, Vec<u8>), PreviewError> {
    let (ground, standing) = placeholder_resources(resources);
    let (width, height) = size(projection, anchor);
    let id = match anchor {
        Anchor::Ground => ground,
        Anchor::Standing => standing,
    };
    let payload = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|n| n.checked_mul(4))
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| n.checked_add(12).is_some_and(|v| v <= maximum_bytes))
        .ok_or_else(|| failure("placeholder art budget exceeded"))?;
    let mut bytes = Vec::with_capacity(payload + 12);
    bytes.extend_from_slice(b"ATX1");
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    let diamond =
        matches!(anchor, Anchor::Ground) && matches!(projection, Projection::Isometric { .. });
    for row in 0..height {
        for column in 0..width {
            let pixel = if diamond {
                diamond_pixel(column, row, width, height)
            } else {
                card_pixel(column, row, width, height, matches!(anchor, Anchor::Ground))
            };
            bytes.extend_from_slice(&pixel);
        }
    }
    let texture = TextureRef {
        id,
        revision: 1,
        digest: Digest256(hash(&bytes)),
        width,
        height,
    };
    Ok((texture, bytes))
}

/// A rectangle: a 4 × 4 checker on ground, 2 × 4 on a standing card, with
/// a one-pixel rim.
fn card_pixel(column: u32, row: u32, width: u32, height: u32, ground: bool) -> [u8; 4] {
    if column == 0 || row == 0 || column + 1 == width || row + 1 == height {
        return RIM;
    }
    let across = if ground { 4 } else { 2 };
    let cell = column * across / width + row * 4 / height;
    if cell.is_multiple_of(2) { LIGHT } else { DARK }
}

/// The isometric tile's diamond: a 4 × 4 checker along the tile's own
/// axes, a rim about a pixel and a half wide, clear outside, the same
/// coverage test as the cell reference art.
fn diamond_pixel(column: u32, row: u32, width: u32, height: u32) -> [u8; 4] {
    let (w, h) = (i64::from(width), i64::from(height));
    // Twice the offset from the centre, in half pixels.
    let dx = i64::from(column) * 2 + 1 - w;
    let dy = i64::from(row) * 2 + 1 - h;
    let reach = dx.abs() * h + dy.abs() * w;
    let whole = w * h;
    if reach > whole {
        return CLEAR;
    }
    if reach > whole - 3 * w.max(h) {
        return RIM;
    }
    // The tile's axes, each from 0 to 2 * whole across the diamond.
    let a = dx * h + dy * w + whole;
    let b = dx * h - dy * w + whole;
    let cell = (a * 4).div_euclid(2 * whole) + (b * 4).div_euclid(2 * whole);
    if cell.rem_euclid(2) == 0 { LIGHT } else { DARK }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_anchor_has_one_deterministic_image_in_each_projection() {
        for projection in [
            Projection::TopDown { tile_size: 32 },
            Projection::Isometric {
                tile_width: 64,
                tile_height: 32,
            },
        ] {
            let (ground, bytes) = art(projection, Anchor::Ground, 23, 1 << 20).unwrap();
            let (standing, standing_bytes) =
                art(projection, Anchor::Standing, 23, 1 << 20).unwrap();
            assert_eq!(ground.id, ResourceId(24));
            assert_eq!(standing.id, ResourceId(25));
            assert_eq!((ground.width, ground.height), tile(projection));
            assert_eq!(standing.height, tile(projection).0);
            assert_eq!(
                art(projection, Anchor::Ground, 23, 1 << 20).unwrap().1,
                bytes
            );
            assert_ne!(bytes, standing_bytes);
            // Opaque checker and rim, both shades present.
            let pixels: Vec<&[u8]> = bytes[12..].chunks(4).collect();
            assert!(pixels.contains(&&LIGHT[..]) && pixels.contains(&&DARK[..]));
            assert!(pixels.contains(&&RIM[..]));
        }
    }

    #[test]
    fn the_finding_counts_and_lists_a_bounded_number_of_names() {
        let mut placeholders =
            Placeholders::new(Projection::TopDown { tile_size: 32 }, 23, 1 << 20);
        for n in 0..10 {
            placeholders.stand_in(&format!("p{n}"), false).unwrap();
        }
        placeholders.stand_in("p0", true).unwrap();
        let finding = placeholders.findings().remove(0);
        assert_eq!(finding.code, "preview.placeholder-art");
        assert_eq!(
            finding.message,
            "The catalog maps no art for 10 prototypes in the view, so placeholder art draws 10 objects and 1 terrain tile: p0, p1, p2, p3, p4, p5, p6, p7 and 2 more."
        );
        assert!(
            Placeholders::new(Projection::TopDown { tile_size: 32 }, 23, 1 << 20)
                .findings()
                .is_empty()
        );
        let mut broken = Placeholders::new(Projection::TopDown { tile_size: 32 }, 23, 1 << 20);
        broken
            .stand_in_broken(
                "preview-assets/a.atx1",
                "it is missing",
                Anchor::Standing,
                false,
            )
            .unwrap();
        let findings = broken.findings();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].code, "preview.broken-art");
        assert_eq!(
            findings[0].message,
            "1 art file the view draws cannot be used, so placeholder art draws 1 object: preview-assets/a.atx1 (it is missing)."
        );
    }

    #[test]
    fn art_over_the_resource_bound_is_refused() {
        assert!(
            art(
                Projection::TopDown { tile_size: 32 },
                Anchor::Ground,
                23,
                64
            )
            .is_err()
        );
    }
}
