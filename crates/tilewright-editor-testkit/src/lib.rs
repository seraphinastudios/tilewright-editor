// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::RwLock,
};
use tilewright_editor_project::{Error, FileKind, FileStamp, PathProbe, RelativePath};

/// The root of a committed fixture world under this crate's `fixtures`
/// directory. `meadow` exercises painted terrain transitions;
/// `prototype-neutral` adds authored MIT visual resources, a typed editable
/// marker, an empty paintable cell and negative/cross-chunk ground.
#[must_use]
pub fn fixture_world(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

/// The editor catalog text `catalog` with the resources `ids` labelled as
/// project art: format 2, and those resources' `license` `project`. Their
/// files are unchanged. Tests never use project art: they label the MIT
/// neutral sample in a temporary copy, and nothing labelled `project` is
/// ever committed (`tools/check-prototype-assets.py` refuses it). Pure: the
/// caller reads and writes the copy.
///
/// # Panics
/// When `catalog` is not JSON, or an id is not one of its MIT resources.
#[must_use]
pub fn project_art_catalog(catalog: &str, ids: &[&str]) -> String {
    edited(catalog, |catalog| {
        catalog["format"] = "tilewright.editor-preview/2".into();
        let mut found = 0;
        for resource in catalog["resources"].as_array_mut().unwrap() {
            assert_eq!(resource["license"], "MIT");
            if ids.contains(&resource["id"].as_str().unwrap()) {
                resource["license"] = "project".into();
                found += 1;
            }
        }
        assert_eq!(found, ids.len(), "unknown resource id in {ids:?}");
    })
}

/// A generated `width` × `height` ATX1 image of one `color`, and
/// `catalog` with resource `id`'s digest and dimensions set to the image's.
/// The caller writes the image at the resource's path. Pure.
///
/// # Panics
/// When `catalog` is not JSON or `id` is not one of its resources.
#[must_use]
pub fn generated_resource(
    catalog: &str,
    id: &str,
    width: u32,
    height: u32,
    color: [u8; 4],
) -> (Vec<u8>, String) {
    let mut bytes = b"ATX1".to_vec();
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    for _ in 0..u64::from(width) * u64::from(height) {
        bytes.extend(color);
    }
    let mut digest = String::with_capacity(64);
    for byte in <sha2::Sha256 as sha2::Digest>::digest(&bytes) {
        write!(digest, "{byte:02x}").unwrap();
    }
    let catalog = edited(catalog, |catalog| {
        let resource = catalog["resources"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|resource| resource["id"] == id)
            .unwrap();
        resource["sha256"] = digest.clone().into();
        resource["width"] = width.into();
        resource["height"] = height.into();
    });
    (bytes, catalog)
}

/// The prototypes a generated large world places, in turn: the neutral
/// sample's standing objects.
const LARGE_WORLD_OBJECTS: [&str; 4] = ["stone", "bush", "crate", "lamp"];

/// The files that grow a copy of `fixture_world("prototype-neutral")` into a
/// large world: `side` × `side` chunks of plane `main`, layer 0, chunk
/// coordinates `0..side` on both axes, each 32 × 32 floor tiles of the
/// sample's `grass` and `sand` in a fixed diagonal pattern and holding
/// `objects_per_chunk` (at most 1,024) of the sample's standing objects on
/// distinct tiles. The sample's own chunk `[0, 0]` is kept, so it is not
/// among the files; its other chunks stay as they are. Deterministic: the
/// same arguments always give the same paths and bytes. Pure: the caller
/// copies the sample and writes each `(path, text)` under it, and sets the
/// view with [`large_world_catalog`]. The art is the sample's MIT art.
///
/// # Panics
/// When `objects_per_chunk` is over 1,024, the tiles of a chunk.
#[must_use]
pub fn large_world_chunks(side: u32, objects_per_chunk: u32) -> Vec<(String, String)> {
    assert!(objects_per_chunk <= 1024, "at most one object per tile");
    let mut files = Vec::new();
    for cy in 0..side {
        for cx in 0..side {
            if (cx, cy) == (0, 0) {
                continue;
            }
            let rows: Vec<String> = (0..32)
                .map(|y| {
                    (0..32)
                        .map(|x| {
                            if (x / 4 + y / 4 + cx + cy) % 5 == 0 {
                                's'
                            } else {
                                'g'
                            }
                        })
                        .collect()
                })
                .collect();
            // 37 is odd, so n -> 37n is one-to-one modulo 1,024: the tiles
            // of one chunk's objects differ.
            let tile = |n: u32| (n * 37 + cx * 7 + cy * 13) % 1024;
            let objects: Vec<serde_json::Value> = (0..objects_per_chunk)
                .map(|n| {
                    serde_json::json!({
                        "uid": format!("o_{cx}_{cy}_{n}"),
                        "at": [tile(n) % 32, tile(n) / 32],
                        "proto": LARGE_WORLD_OBJECTS[n as usize % LARGE_WORLD_OBJECTS.len()],
                        "layer": "item",
                    })
                })
                .collect();
            let chunk = serde_json::json!({
                "format": "tilewright.chunk/1",
                "plane": "main",
                "layer": 0,
                "chunk": [cx, cy],
                "terrain": {"floor": {"palette": {"g": "grass", "s": "sand"}, "rows": rows}},
                "objects": objects,
            });
            files.push((
                format!("planes/main/layers/0/{cx}_{cy}.jsonc"),
                serde_json::to_string(&chunk).unwrap(),
            ));
        }
    }
    files
}

/// The sample's editor catalog text `catalog` with its view's bounds set to
/// `bounds` (`[x, y, width, height]`), for a world grown by
/// [`large_world_chunks`]. Pure.
///
/// # Panics
/// When `catalog` is not JSON.
#[must_use]
pub fn large_world_catalog(catalog: &str, bounds: [i64; 4]) -> String {
    edited(catalog, |catalog| {
        catalog["view"]["bounds"] = bounds.into();
    })
}

/// The sizes and anchors of a generated sprite library's resources, in
/// turn: flat ground art and standing art from 64 × 64 to 128 × 256, about
/// 39 KiB a resource on average.
const SPRITE_LIBRARY_SIZES: [(u32, u32, &str); 8] = [
    (64, 32, "ground"),
    (64, 32, "ground"),
    (64, 64, "standing"),
    (64, 64, "standing"),
    (64, 96, "standing"),
    (96, 128, "standing"),
    (128, 128, "standing"),
    (128, 256, "standing"),
];

/// A generated sprite library for a copy of
/// `fixture_world("prototype-neutral")`: `count` prototypes `lib_00000`,
/// `lib_00001`, ..., each with its own generated MIT ATX1 resource of a
/// size from 64 × 32 to 128 × 256 (in turn, see the sizes above), and one
/// chunk `[1, 0]` of plane `main`, layer 0, floored with the sample's
/// `grass` and holding `placed` (at most 1,024) objects of the library's
/// standing prototypes, in turn, on distinct tiles. Deterministic. Pure:
/// the caller copies the sample, writes every `files` entry under it and
/// the catalog [`SpriteLibrary::catalog`] gives.
///
/// # Panics
/// When `placed` is over 1,024, or `count` is under 8 while `placed` is
/// nonzero.
#[must_use]
pub fn sprite_library(count: u32, placed: u32) -> SpriteLibrary {
    sprite_library_scaled(count, placed, 1)
}

/// [`sprite_library`] with every sprite's sides divided by `divisor` (at
/// least 1 pixel), for tests that need many sprites but not their bytes.
///
/// # Panics
/// As [`sprite_library`], and when `divisor` is 0.
#[must_use]
pub fn sprite_library_scaled(count: u32, placed: u32, divisor: u32) -> SpriteLibrary {
    assert!(divisor > 0, "a divisor of at least 1");
    assert!(placed <= 1024, "at most one object per tile");
    assert!(placed == 0 || count >= 8, "no standing prototype to place");
    let mut files = Vec::new();
    let mut resources = Vec::new();
    let mut prototypes = Vec::new();
    let mut standing = Vec::new();
    for n in 0..count {
        let id = format!("lib_{n:05}");
        let (width, height, anchor) = SPRITE_LIBRARY_SIZES[n as usize % SPRITE_LIBRARY_SIZES.len()];
        let (width, height) = ((width / divisor).max(1), (height / divisor).max(1));
        let path = format!("preview-assets/library/{id}.atx1");
        let bytes = library_image(n, width, height);
        let mut digest = String::with_capacity(64);
        for byte in <sha2::Sha256 as sha2::Digest>::digest(&bytes) {
            write!(digest, "{byte:02x}").unwrap();
        }
        resources.push(serde_json::json!({
            "id": id,
            "path": path,
            "sha256": digest,
            "width": width,
            "height": height,
            "license": "MIT",
            "author": "Seraphina Studios",
            "notice": "Copyright 2026 Seraphina Studios; generated test sprite, MIT.",
        }));
        prototypes.push(serde_json::json!({"proto": id, "resource": id, "anchor": anchor}));
        if anchor == "standing" {
            standing.push(id.clone());
        }
        files.push((path, bytes));
        files.push((
            format!("defs/proto/{id}.jsonc"),
            serde_json::to_vec(&serde_json::json!({
                "format": "tilewright.def/1",
                "type": "proto",
                "id": id,
                "fields": {},
            }))
            .unwrap(),
        ));
    }
    if placed > 0 {
        let objects: Vec<serde_json::Value> = (0..placed)
            .map(|n| {
                // 37 is odd, so n -> 37n is one-to-one modulo 1,024.
                let tile = (n * 37) % 1024;
                serde_json::json!({
                    "uid": format!("lib_o_{n}"),
                    "at": [tile % 32, tile / 32],
                    "proto": standing[n as usize % standing.len()],
                    "layer": "item",
                })
            })
            .collect();
        let rows: Vec<String> = (0..32).map(|_| "g".repeat(32)).collect();
        let chunk = serde_json::json!({
            "format": "tilewright.chunk/1",
            "plane": "main",
            "layer": 0,
            "chunk": [1, 0],
            "terrain": {"floor": {"palette": {"g": "grass"}, "rows": rows}},
            "objects": objects,
        });
        files.push((
            "planes/main/layers/0/1_0.jsonc".into(),
            serde_json::to_vec(&chunk).unwrap(),
        ));
    }
    SpriteLibrary {
        files,
        resources,
        prototypes,
    }
}

/// See [`sprite_library`].
pub struct SpriteLibrary {
    /// `(path, bytes)` of every file to write under the world's root.
    pub files: Vec<(String, Vec<u8>)>,
    resources: Vec<serde_json::Value>,
    prototypes: Vec<serde_json::Value>,
}
impl SpriteLibrary {
    /// The sample's editor catalog text `catalog` with the library's
    /// resources and prototypes added after its own, and its view set to
    /// `bounds`. Pure.
    ///
    /// # Panics
    /// When `catalog` is not JSON.
    #[must_use]
    pub fn catalog(&self, catalog: &str, bounds: [i64; 4]) -> String {
        edited(catalog, |catalog| {
            catalog["view"]["bounds"] = bounds.into();
            catalog["resources"]
                .as_array_mut()
                .unwrap()
                .extend(self.resources.iter().cloned());
            catalog["prototypes"]
                .as_array_mut()
                .unwrap()
                .extend(self.prototypes.iter().cloned());
        })
    }
    /// The bytes of the library's resource files.
    #[must_use]
    pub fn resource_bytes(&self) -> u64 {
        self.files
            .iter()
            .filter(|(path, _)| path.starts_with("preview-assets/"))
            .map(|(_, bytes)| bytes.len() as u64)
            .sum()
    }
}

/// Generated art for library sprite `n`: a rounded block of one colour
/// with a darker rim, transparent outside, so every sprite differs.
fn library_image(n: u32, width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(12 + 4 * (width * height) as usize);
    bytes.extend_from_slice(b"ATX1");
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    #[allow(clippy::cast_possible_truncation)]
    let colour = [
        (n.wrapping_mul(97) % 200 + 40) as u8,
        (n.wrapping_mul(57) % 200 + 40) as u8,
        (n.wrapping_mul(31) % 200 + 40) as u8,
    ];
    // Tiny scaled sprites are solid, so they draw and pick whole.
    let inset = if width.min(height) >= 16 { 4 } else { 0 };
    for y in 0..height {
        for x in 0..width {
            let edge = x.min(width - 1 - x).min(y).min(height - 1 - y);
            let pixel = if edge < inset / 2 {
                [0, 0, 0, 0]
            } else if edge < inset {
                [colour[0] / 2, colour[1] / 2, colour[2] / 2, 255]
            } else {
                [colour[0], colour[1], colour[2], 255]
            };
            bytes.extend_from_slice(&pixel);
        }
    }
    bytes
}

fn edited(catalog: &str, change: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut catalog: serde_json::Value = serde_json::from_str(catalog).unwrap();
    change(&mut catalog);
    serde_json::to_string_pretty(&catalog).unwrap()
}

#[derive(Default)]
pub struct MemoryPathProbe {
    files: RwLock<BTreeMap<RelativePath, FileStamp>>,
}

impl MemoryPathProbe {
    pub fn insert(&self, path: RelativePath, stamp: FileStamp) -> Result<(), Error> {
        self.files
            .write()
            .map_err(|_| Error::Probe("poisoned fake".into()))?
            .insert(path, stamp);
        Ok(())
    }

    pub fn regular(root: &str, relative: &RelativePath, identity: u128, revision: u8) -> FileStamp {
        FileStamp {
            canonical: format!("{}/{}", root.trim_end_matches('/'), relative.as_str()),
            identity,
            revision: [revision; 32],
            kind: FileKind::Regular,
        }
    }
}

impl PathProbe for MemoryPathProbe {
    fn inspect(&self, relative: &RelativePath) -> Result<FileStamp, Error> {
        self.files
            .read()
            .map_err(|_| Error::Probe("poisoned fake".into()))?
            .get(relative)
            .cloned()
            .ok_or_else(|| Error::Probe("missing fake path".into()))
    }
}
