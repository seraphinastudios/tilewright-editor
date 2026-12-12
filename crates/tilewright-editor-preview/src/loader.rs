// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The only preview I/O seam. All reads use the caller's retained rooted authority.
//!
//! A loaded catalog lists every resource, but its art is read on demand
//! (ADR 0021): a resource is read, hashed and checked when a view or a
//! palette row first needs it, and stays resident under
//! [`PreviewLimits::maximum_total_resource_bytes`], least recently used
//! first out. A catalog whose art fits that budget whole is read whole at
//! load, as before. Art that cannot be read or does not match its catalog
//! entry is *broken*: it is drawn with placeholder art and reported,
//! never refusing a view.
use crate::{
    PreparedPreview, PreviewCatalog, PreviewError, PreviewLimits, ViewSpec, failure, hash,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard},
};
use tilewright_render_resources::{ResourceBlob, ResourceProvider, ResourceRequest, Rgba8Image};
use tilewright_render_world::TextureRef;
use tilewright_scene::{Digest256, ResourceId};
use tilewright_source::{SourceRoot, World};

/// One resident resource's bytes, shared with every prepared preview that
/// drew it.
pub(crate) type Art = Arc<Vec<u8>>;

#[derive(Clone)]
pub struct ReadyResources {
    pub(crate) catalog_revision: [u8; 32],
    /// Every catalog resource's texture, by resource name, whether its art
    /// is resident or not: its identity, digest and size come from the
    /// catalog.
    pub(crate) textures: BTreeMap<String, TextureRef>,
    /// Each resource identity's catalog path, digest and size.
    pub(crate) entries: Arc<BTreeMap<u64, Entry>>,
    pub(crate) resident: Arc<Mutex<Resident>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) path: String,
    pub(crate) texture: TextureRef,
}
impl Entry {
    /// The bytes of the ATX1 file its catalog entry promises.
    fn bytes(&self) -> u64 {
        u64::from(self.texture.width) * u64::from(self.texture.height) * 4 + 12
    }
}

/// The art read so far.
#[derive(Default)]
pub(crate) struct Resident {
    pub(crate) art: BTreeMap<u64, (Art, u64)>,
    pub(crate) bytes: u64,
    clock: u64,
    /// Broken resources: why, and the SHA-256 of what was read (`None`
    /// when nothing could be), so a later change on disk is noticed.
    pub(crate) broken: BTreeMap<u64, (String, Option<[u8; 32]>)>,
}

impl ReadyResources {
    /// The ready texture `proto` is drawn with under `catalog`, for UI
    /// previews such as palette thumbnails: the identity the prepared scene
    /// uses, served by every prepared preview's provider. `None` for an
    /// unmapped prototype, a different catalog, or art that is not
    /// resident ([`ensure_prototypes`] reads it) or is broken.
    pub fn prototype_texture(&self, catalog: &PreviewCatalog, proto: &str) -> Option<TextureRef> {
        if self.catalog_revision != catalog.revision() {
            return None;
        }
        let (name, _) = catalog.prototypes.get(proto)?;
        let texture = self.textures.get(name).copied()?;
        self.lock()
            .art
            .contains_key(&texture.id.0)
            .then_some(texture)
    }
    /// Whether the catalog maps art for `proto` that is not known to be
    /// broken, resident or not: for layout that must not move as art is
    /// read.
    pub fn prototype_has_art(&self, catalog: &PreviewCatalog, proto: &str) -> bool {
        if self.catalog_revision != catalog.revision() {
            return false;
        }
        catalog
            .prototypes
            .get(proto)
            .and_then(|(name, _)| self.textures.get(name))
            .is_some_and(|texture| !self.lock().broken.contains_key(&texture.id.0))
    }
    /// The bytes of art now resident, and how many resources are resident
    /// and broken.
    pub fn resident(&self) -> (u64, usize, usize) {
        let resident = self.lock();
        (resident.bytes, resident.art.len(), resident.broken.len())
    }
    /// The resident art, shared, and why each broken resource is broken.
    pub(crate) fn snapshot(&self) -> (BTreeMap<u64, Art>, BTreeMap<u64, String>) {
        let resident = self.lock();
        (
            resident
                .art
                .iter()
                .map(|(id, (art, _))| (*id, art.clone()))
                .collect(),
            resident
                .broken
                .iter()
                .map(|(id, (why, _))| (*id, why.clone()))
                .collect(),
        )
    }
    pub(crate) fn lock(&self) -> MutexGuard<'_, Resident> {
        // A panic while the lock was held leaves art that was checked
        // whole: nothing is half-written into the map.
        self.resident
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) struct MemoryResources(pub(crate) BTreeMap<u64, (TextureRef, Vec<u8>)>);
impl ResourceProvider for MemoryResources {
    fn load(
        &self,
        request: ResourceRequest,
    ) -> Result<ResourceBlob, tilewright_render_resources::Error> {
        serve(
            self.0
                .get(&request.id.0)
                .map(|(texture, bytes)| (texture, bytes.as_slice())),
            request,
        )
    }
}

/// What one prepared preview serves: the art it adds itself (the cell
/// reference art and any placeholder art); then the catalog art that was
/// resident when it was prepared, shared rather than copied, so eviction
/// never takes art from a view that draws it; then whatever is resident
/// now, for palette thumbnails read after it was prepared.
pub(crate) struct PreparedResources {
    pub(crate) own: MemoryResources,
    pub(crate) snapshot: BTreeMap<u64, Art>,
    pub(crate) cache: ReadyResources,
}
impl ResourceProvider for PreparedResources {
    fn load(
        &self,
        request: ResourceRequest,
    ) -> Result<ResourceBlob, tilewright_render_resources::Error> {
        if let Some((texture, bytes)) = self.own.0.get(&request.id.0) {
            return serve(Some((texture, bytes.as_slice())), request);
        }
        let entry = self.cache.entries.get(&request.id.0);
        let art = self.snapshot.get(&request.id.0).cloned().or_else(|| {
            self.cache
                .lock()
                .art
                .get(&request.id.0)
                .map(|(art, _)| art.clone())
        });
        match (entry, art) {
            (Some(entry), Some(art)) => serve(Some((&entry.texture, art.as_slice())), request),
            _ => serve(None, request),
        }
    }
}

fn serve(
    entry: Option<(&TextureRef, &[u8])>,
    request: ResourceRequest,
) -> Result<ResourceBlob, tilewright_render_resources::Error> {
    request.validate()?;
    let (texture, bytes) = entry.ok_or(tilewright_render_resources::Error::NotFound)?;
    if texture.revision != request.revision || texture.digest != request.digest {
        return Err(tilewright_render_resources::Error::DigestMismatch);
    }
    if bytes.len() > request.maximum_bytes {
        return Err(tilewright_render_resources::Error::LimitExceeded);
    }
    ResourceBlob::for_request(request, bytes.to_vec())
}

fn read(root: &SourceRoot, path: &str, maximum: usize) -> Result<Vec<u8>, PreviewError> {
    root.read(
        path,
        u64::try_from(maximum).map_err(|_| failure("read bound overflow"))?,
    )
    .map_err(|e| failure(e.to_string()))?
    .ok_or_else(|| failure(format!("missing preview file: {path}")))
}

/// Loads the catalog. Its art is read now only when all of it fits the
/// resident budget; otherwise as views need it ([`prepare_view`]).
pub fn load(
    root: &SourceRoot,
    world: &World,
    limits: PreviewLimits,
) -> Result<(PreviewCatalog, ReadyResources), PreviewError> {
    if let Ok(Some(length)) = root.length("preview.jsonc")
        && length > u64::try_from(limits.maximum_catalog_bytes).unwrap_or(u64::MAX)
    {
        return Err(failure(format!(
            "preview.jsonc is {length} bytes, over the editor's {} byte catalog bound",
            limits.maximum_catalog_bytes
        )));
    }
    let bytes = read(root, "preview.jsonc", limits.maximum_catalog_bytes)?;
    let text = String::from_utf8(bytes).map_err(|_| failure("catalog is not UTF-8"))?;
    let catalog = crate::catalog::decode(text, world, limits)?;
    let mut textures = BTreeMap::new();
    let mut entries = BTreeMap::new();
    for (index, (name, spec)) in catalog.resources.iter().enumerate() {
        let texture = TextureRef {
            id: ResourceId(
                u64::try_from(index)
                    .map_err(|_| failure("resource identity overflow"))?
                    .checked_add(1)
                    .ok_or_else(|| failure("resource identity overflow"))?,
            ),
            revision: 1,
            digest: Digest256(spec.digest),
            width: spec.width,
            height: spec.height,
        };
        let entry = Entry {
            path: spec.path.clone(),
            texture,
        };
        if entry.bytes() > u64::try_from(limits.maximum_resource_bytes).unwrap_or(u64::MAX) {
            return Err(failure(format!(
                "resource {name} is {} x {} pixels: its ATX1 file would pass the {} byte limit per file",
                spec.width, spec.height, limits.maximum_resource_bytes
            )));
        }
        textures.insert(name.clone(), texture);
        entries.insert(texture.id.0, entry);
    }
    let cache = ReadyResources {
        catalog_revision: catalog.revision(),
        textures,
        entries: Arc::new(entries),
        resident: Arc::default(),
    };
    let whole: u64 = cache.entries.values().map(Entry::bytes).sum();
    if whole <= budget(limits) {
        let all: BTreeSet<u64> = cache.entries.keys().copied().collect();
        ensure(root, &cache, &all, limits)?;
    }
    Ok((catalog, cache))
}

fn budget(limits: PreviewLimits) -> u64 {
    u64::try_from(limits.maximum_total_resource_bytes).unwrap_or(u64::MAX)
}

/// Reads, checks and keeps resident every resource of `ids` that is
/// neither resident nor broken, then drops the least recently used other
/// art until the resident art fits the budget. Art that cannot be read or
/// does not match its catalog entry is recorded as broken, not refused.
/// Refused only when the art of `ids` alone exceeds the budget. Returns the
/// identities that broke in this call.
pub(crate) fn ensure(
    root: &SourceRoot,
    cache: &ReadyResources,
    ids: &BTreeSet<u64>,
    limits: PreviewLimits,
) -> Result<BTreeSet<u64>, PreviewError> {
    let needed: u64 = ids
        .iter()
        .filter_map(|id| cache.entries.get(id))
        .map(Entry::bytes)
        .sum();
    if needed > budget(limits) {
        return Err(failure(format!(
            "the art this view draws needs {} KiB, over the {} KiB resident budget",
            needed.div_ceil(1 << 10),
            budget(limits) >> 10
        )));
    }
    let mut resident = cache.lock();
    let mut broke = BTreeSet::new();
    for id in ids {
        let Some(entry) = cache.entries.get(id) else {
            continue;
        };
        resident.clock += 1;
        let clock = resident.clock;
        if let Some((_, used)) = resident.art.get_mut(id) {
            *used = clock;
            continue;
        }
        if resident.broken.contains_key(id) {
            continue;
        }
        match checked(root, entry, limits) {
            Ok(bytes) => {
                resident.bytes += bytes.len() as u64;
                resident.art.insert(*id, (Arc::new(bytes), clock));
            }
            Err((reason, seen)) => {
                resident.broken.insert(*id, (reason, seen));
                broke.insert(*id);
            }
        }
    }
    while resident.bytes > budget(limits) {
        let Some(oldest) = resident
            .art
            .iter()
            .filter(|(id, _)| !ids.contains(id))
            .min_by_key(|(_, (_, used))| *used)
            .map(|(id, _)| *id)
        else {
            break;
        };
        if let Some((art, _)) = resident.art.remove(&oldest) {
            resident.bytes -= art.len() as u64;
        }
    }
    Ok(broke)
}

/// One resource's file, read and checked against its catalog entry: why
/// not, and the digest of what was read, when it cannot be used.
#[allow(clippy::type_complexity)]
fn checked(
    root: &SourceRoot,
    entry: &Entry,
    limits: PreviewLimits,
) -> Result<Vec<u8>, (String, Option<[u8; 32]>)> {
    let bytes = read(root, &entry.path, limits.maximum_resource_bytes).map_err(|e| (e.0, None))?;
    let digest = hash(&bytes);
    let refuse = |reason: &str| (reason.to_owned(), Some(digest));
    if digest != entry.texture.digest.0 {
        return Err(refuse("its SHA-256 differs from the catalog's"));
    }
    let request = ResourceRequest {
        id: entry.texture.id,
        revision: 1,
        digest: entry.texture.digest,
        maximum_bytes: limits.maximum_resource_bytes,
    };
    let blob = ResourceBlob::for_request(request, bytes).map_err(|e| refuse(&e.to_string()))?;
    let dimensions = Rgba8Image::envelope_dimensions(
        &blob,
        limits.scene.maximum_dimension,
        limits.scene.maximum_pixels,
    )
    .map_err(|e| refuse(&e.to_string()))?;
    if dimensions != (entry.texture.width, entry.texture.height) {
        return Err(refuse("its ATX1 size differs from the catalog's"));
    }
    Ok(blob.bytes().to_vec())
}

/// Prepares `view` as [`crate::prepare`] does, after reading the art it
/// draws: the entry point for every caller with a source root. Art that
/// turns out broken is drawn with placeholder art and reported.
pub fn prepare_view(
    root: &SourceRoot,
    world: &World,
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    view: &ViewSpec,
    limits: PreviewLimits,
) -> Result<PreparedPreview, PreviewError> {
    let prepared = crate::prepare(world, catalog, cache, view, limits)?;
    if prepared.unresident.is_empty() {
        return Ok(prepared);
    }
    ensure(root, cache, &prepared.used, limits)?;
    // Now every art it draws is resident or broken.
    crate::prepare(world, catalog, cache, view, limits)
}

/// Reads the art of `protos` for palette thumbnails, as many as the budget
/// holds beside the art they would displace: best effort, never refused;
/// [`ReadyResources::prototype_texture`] then gives the ones resident.
pub fn ensure_prototypes<'a>(
    root: &SourceRoot,
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    protos: impl IntoIterator<Item = &'a str>,
    limits: PreviewLimits,
) {
    if cache.catalog_revision != catalog.revision() {
        return;
    }
    let ids: BTreeSet<u64> = protos
        .into_iter()
        .filter_map(|proto| catalog.prototypes.get(proto))
        .filter_map(|(name, _)| cache.textures.get(name))
        .map(|texture| texture.id.0)
        .collect();
    let missing = {
        let resident = cache.lock();
        ids.iter()
            .any(|id| !resident.art.contains_key(id) && !resident.broken.contains_key(id))
    };
    if missing {
        // Over budget only when the rows' art alone exceeds it; then the
        // rows show without thumbnails.
        let _ = ensure(root, cache, &ids, limits);
    }
}

/// A broken resource and the digest of what was read.
type Seen = (u64, Option<[u8; 32]>);

/// Recheck capability text and every file read so far (resident art and
/// broken art) before pending, publication or picking. A mismatch is
/// actionable: explicitly reopen before using the new capabilities.
pub fn revalidate(
    root: &SourceRoot,
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    limits: PreviewLimits,
) -> Result<(), PreviewError> {
    if cache.catalog_revision != catalog.revision()
        || hash(&read(root, "preview.jsonc", limits.maximum_catalog_bytes)?) != catalog.revision()
    {
        return Err(failure("preview catalog changed; reopen required"));
    }
    let (resident, broken): (Vec<u64>, Vec<Seen>) = {
        let resident = cache.lock();
        (
            resident.art.keys().copied().collect(),
            resident
                .broken
                .iter()
                .map(|(id, (_, seen))| (*id, *seen))
                .collect(),
        )
    };
    let changed =
        |path: &str| failure(format!("preview resource changed: {path}; reopen required"));
    for id in resident {
        let entry = &cache.entries[&id];
        if hash(&read(root, &entry.path, limits.maximum_resource_bytes)?) != entry.texture.digest.0
        {
            return Err(changed(&entry.path));
        }
    }
    for (id, seen) in broken {
        let entry = &cache.entries[&id];
        let now = read(root, &entry.path, limits.maximum_resource_bytes)
            .ok()
            .map(|bytes| hash(&bytes));
        if now != seen {
            return Err(changed(&entry.path));
        }
    }
    Ok(())
}
