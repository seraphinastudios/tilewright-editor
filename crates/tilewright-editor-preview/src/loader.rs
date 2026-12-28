// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The only preview I/O seam. All reads use the caller's retained rooted authority.
//!
//! A loaded catalog lists every resource, but the editor's views load its
//! art on demand (ADR 0021):
//!
//! - A catalog whose art fits the art budget
//!   ([`PreviewLimits::maximum_total_resource_bytes`]) is read whole at
//!   load, as before; a larger one reads none.
//! - [`prepare_view`] loads the art a view draws; that art is reserved
//!   until the next view replaces it. [`ensure_prototypes`] loads palette
//!   thumbnails in the room the view leaves, best effort, and only ever
//!   unloads other thumbnails. Least recently used art goes first.
//! - Whatever a frame draws, it holds by `Arc`: a prepared view holds the
//!   art it draws (and its ghosts'), and a frame holds its thumbnails
//!   ([`with_art`]), so unloading never takes art from a frame.
//! - Art that cannot be read, or does not match its catalog entry, when it
//!   is read (first shown, or read again after it was unloaded) is
//!   *broken*: drawn with placeholder art and reported, never refusing a
//!   view. [`revalidate`] checks the art loaded now: loaded art that
//!   changed on disk means reopen.
//! - [`check_art`] reads every resource and keeps none, for `lint`.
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
use tilewright_source::{AccessError, SourceRoot, World};

/// One loaded resource's bytes, shared with every view and frame that
/// draws it.
pub type Art = Arc<Vec<u8>>;

#[derive(Clone)]
pub struct ReadyResources {
    pub(crate) catalog_revision: [u8; 32],
    /// Every catalog resource's texture, by resource name, loaded or not:
    /// its identity, digest and size come from the catalog.
    pub(crate) textures: BTreeMap<String, TextureRef>,
    /// Each resource identity's catalog path, digest and size.
    pub(crate) entries: Arc<BTreeMap<u64, Entry>>,
    pub(crate) loaded: Arc<Mutex<Loaded>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) path: String,
    pub(crate) texture: TextureRef,
}
impl Entry {
    /// The bytes of the ATX1 file its catalog entry promises.
    pub(crate) fn bytes(&self) -> u64 {
        u64::from(self.texture.width) * u64::from(self.texture.height) * 4 + 12
    }
}

/// A World revision, plane, spatial layer and chunk window (first and last
/// chunk coordinates).
pub(crate) type LiftKey = ([u8; 32], String, i32, [[i64; 2]; 2]);

/// The art loaded so far.
#[derive(Default)]
pub(crate) struct Loaded {
    /// Each loaded resource's art and when it was last asked for.
    art: BTreeMap<u64, (Art, u64)>,
    bytes: u64,
    clock: u64,
    /// The loaded art the last prepared view draws: reserved from rows
    /// until the next view.
    view: BTreeSet<u64>,
    /// Broken resources: why, and the SHA-256 of what was read (`None`
    /// when nothing could be), so a later change on disk is noticed.
    broken: BTreeMap<u64, (String, Option<[u8; 32]>)>,
    /// The preview's scan-margin lift for a World revision, plane, spatial
    /// layer and chunk window (see `prepare`), in height units.
    pub(crate) lift: Option<(LiftKey, i64)>,
}

impl ReadyResources {
    /// The texture `proto` is drawn with under `catalog` and its loaded
    /// art, for UI previews such as palette thumbnails: the caller holds the
    /// art for as long as it draws the texture ([`with_art`]). `None` for
    /// an unmapped prototype, a different catalog, or art that is not loaded
    /// ([`ensure_prototypes`] loads it) or is broken.
    pub fn prototype_texture(
        &self,
        catalog: &PreviewCatalog,
        proto: &str,
    ) -> Option<(TextureRef, Art)> {
        self.variant_texture(catalog, proto, None)
    }
    /// [`Self::prototype_texture`] of `proto`'s variant `variant` when one
    /// is given ([`ensure_variants`] loads it): its own still art in the
    /// catalog's `variants` member (ADR 0025), else the entry's.
    pub fn variant_texture(
        &self,
        catalog: &PreviewCatalog,
        proto: &str,
        variant: Option<&str>,
    ) -> Option<(TextureRef, Art)> {
        let texture = self.mapped_texture(catalog, proto, variant)?;
        let art = self.lock().art.get(&texture.id.0)?.0.clone();
        Some((texture, art))
    }
    /// Whether the catalog maps art for `proto` that is not known to be
    /// broken, loaded or not: for layout that must not move as art loads.
    pub fn prototype_has_art(&self, catalog: &PreviewCatalog, proto: &str) -> bool {
        self.variant_has_art(catalog, proto, None)
    }
    /// [`Self::prototype_has_art`] for what [`Self::variant_texture`] gives.
    pub fn variant_has_art(
        &self,
        catalog: &PreviewCatalog,
        proto: &str,
        variant: Option<&str>,
    ) -> bool {
        self.mapped_texture(catalog, proto, variant)
            .is_some_and(|texture| !self.lock().broken.contains_key(&texture.id.0))
    }
    fn mapped_texture(
        &self,
        catalog: &PreviewCatalog,
        proto: &str,
        variant: Option<&str>,
    ) -> Option<TextureRef> {
        if self.catalog_revision != catalog.revision() {
            return None;
        }
        let entry = catalog.prototypes.get(proto)?;
        self.textures.get(entry.still_of(variant)).copied()
    }
    /// The bytes of art now loaded, how many resources are loaded, and how
    /// many are broken.
    pub fn loaded(&self) -> (u64, usize, usize) {
        let loaded = self.lock();
        (loaded.bytes, loaded.art.len(), loaded.broken.len())
    }
    /// The loaded art of `ids`, shared, and why each broken one of them is
    /// broken; the rest are not loaded.
    pub(crate) fn art_of<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a u64>,
    ) -> (BTreeMap<u64, Art>, BTreeMap<u64, String>) {
        let loaded = self.lock();
        let mut art = BTreeMap::new();
        let mut broken = BTreeMap::new();
        for id in ids {
            if let Some((bytes, _)) = loaded.art.get(id) {
                art.insert(*id, bytes.clone());
            } else if let Some((why, _)) = loaded.broken.get(id) {
                broken.insert(*id, why.clone());
            }
        }
        (art, broken)
    }
    /// The loaded art of `ids` with its textures, shared, for a view that
    /// draws them, and the ones not loaded.
    pub(crate) fn held(&self, ids: &BTreeSet<u64>) -> (BTreeMap<u64, (TextureRef, Art)>, Vec<u64>) {
        let (art, _) = self.art_of(ids);
        let unloaded = ids
            .iter()
            .filter(|id| !art.contains_key(id))
            .copied()
            .collect();
        let held = art
            .into_iter()
            .map(|(id, art)| (id, (self.entries[&id].texture, art)))
            .collect();
        (held, unloaded)
    }
    /// Why each broken resource is broken.
    pub(crate) fn broken(&self) -> BTreeMap<u64, String> {
        self.lock()
            .broken
            .iter()
            .map(|(id, (why, _))| (*id, why.clone()))
            .collect()
    }
    pub(crate) fn lock(&self) -> MutexGuard<'_, Loaded> {
        // A panic while the lock was held leaves art that was checked
        // whole: nothing is half-written into the map.
        self.loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) struct MemoryResources(pub(crate) BTreeMap<u64, (TextureRef, Vec<u8>)>);

/// What one prepared preview serves: the art it adds itself (the cell
/// reference art and any placeholder art), the catalog art it draws, and
/// the art of its ghosts (`pins` for terrain, `placed` for objects), all held here, so unloading never takes
/// art from it.
pub(crate) struct PreparedResources {
    pub(crate) own: MemoryResources,
    pub(crate) drawn: BTreeMap<u64, (TextureRef, Art)>,
    pub(crate) pins: Mutex<BTreeMap<u64, (TextureRef, Art)>>,
    pub(crate) placed: Mutex<BTreeMap<u64, (TextureRef, Art)>>,
}
impl ResourceProvider for PreparedResources {
    fn load(
        &self,
        request: ResourceRequest,
    ) -> Result<ResourceBlob, tilewright_render_resources::Error> {
        if let Some((texture, bytes)) = self.own.0.get(&request.id.0) {
            return serve(Some((texture, bytes.as_slice())), request);
        }
        if let Some((texture, art)) = self.drawn.get(&request.id.0) {
            return serve(Some((texture, art.as_slice())), request);
        }
        let lock = |ghosts: &Mutex<BTreeMap<u64, (TextureRef, Art)>>| {
            ghosts
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&request.id.0)
                .cloned()
        };
        let ghost = lock(&self.pins).or_else(|| lock(&self.placed));
        serve(
            ghost
                .as_ref()
                .map(|(texture, art)| (texture, art.as_slice())),
            request,
        )
    }
}

/// A frame's resources: `base` (a prepared view's), and the catalog art
/// `art` the frame draws besides, such as thumbnails, held for the frame.
#[must_use]
pub fn with_art(
    base: Arc<dyn ResourceProvider>,
    art: BTreeMap<u64, (TextureRef, Art)>,
) -> Arc<dyn ResourceProvider> {
    if art.is_empty() {
        return base;
    }
    Arc::new(FrameResources { base, art })
}

struct FrameResources {
    base: Arc<dyn ResourceProvider>,
    art: BTreeMap<u64, (TextureRef, Art)>,
}
impl ResourceProvider for FrameResources {
    fn load(
        &self,
        request: ResourceRequest,
    ) -> Result<ResourceBlob, tilewright_render_resources::Error> {
        match self.art.get(&request.id.0) {
            Some((texture, art)) => serve(Some((texture, art.as_slice())), request),
            None => self.base.load(request),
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

/// Loads the catalog. Its art is read now only when all of it fits the art
/// budget; otherwise as views need it ([`prepare_view`]).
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
        loaded: Arc::default(),
    };
    let whole: u64 = cache.entries.values().map(Entry::bytes).sum();
    if whole <= budget(limits) {
        let all: BTreeSet<u64> = cache.entries.keys().copied().collect();
        ensure(root, &cache, &all, Role::Rows, limits)?;
    }
    Ok((catalog, cache))
}

fn budget(limits: PreviewLimits) -> u64 {
    u64::try_from(limits.maximum_total_resource_bytes).unwrap_or(u64::MAX)
}

/// Who asks for art: a view, whose art is reserved and must all load, or
/// rows of thumbnails (and the load of a whole small catalog), which load
/// what fits beside the view's art.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Role {
    View,
    Rows,
}

/// Loads every resource of `ids` that is neither loaded nor broken, and
/// marks every one of them used now. Art goes, least recently used first,
/// to make room; never art `ids` names, and for rows never the view's.
/// A view is refused when its art alone passes the budget; rows load what
/// fits. Art that fails its checks when read is recorded as broken, and the
/// rest of `ids` still loads.
fn ensure(
    root: &SourceRoot,
    cache: &ReadyResources,
    ids: &BTreeSet<u64>,
    role: Role,
    limits: PreviewLimits,
) -> Result<(), PreviewError> {
    if role == Role::View {
        let needed: u64 = ids
            .iter()
            .filter_map(|id| cache.entries.get(id))
            .map(Entry::bytes)
            .sum();
        if needed > budget(limits) {
            return Err(failure(format!(
                "the art this view draws needs {} KiB, over the {} KiB budget for loaded art",
                needed.div_ceil(1 << 10),
                budget(limits) >> 10
            )));
        }
    }
    let mut loaded = cache.lock();
    if role == Role::View {
        // Reserved while it loads, so loading part of it never unloads the
        // rest.
        loaded.view.clone_from(ids);
    }
    for id in ids {
        let Some(entry) = cache.entries.get(id) else {
            continue;
        };
        loaded.clock += 1;
        let clock = loaded.clock;
        if let Some((_, used)) = loaded.art.get_mut(id) {
            *used = clock;
            continue;
        }
        if loaded.broken.contains_key(id) {
            continue;
        }
        if !make_room(&mut loaded, ids, entry.bytes(), budget(limits)) {
            // Only rows can find no room: the view's art is reserved.
            continue;
        }
        match checked(root, entry) {
            Ok(bytes) => {
                loaded.bytes += bytes.len() as u64;
                loaded.art.insert(*id, (Arc::new(bytes), clock));
            }
            Err((why, seen)) => {
                loaded.broken.insert(*id, (why, seen));
            }
        }
    }
    if role == Role::View {
        // The view's art that loaded: what it draws.
        let Loaded { view, art, .. } = &mut *loaded;
        view.retain(|id| art.contains_key(id));
    }
    Ok(())
}

/// Unloads the least recently used art that neither `keep` nor the view
/// names until `incoming` more bytes fit the budget. Whether they fit; when
/// they cannot fit even with all that art gone, nothing is unloaded.
fn make_room(loaded: &mut Loaded, keep: &BTreeSet<u64>, incoming: u64, budget: u64) -> bool {
    // Most loads fit as they are: no scan of the loaded art.
    if loaded.bytes + incoming <= budget {
        return true;
    }
    let evictable: u64 = loaded
        .art
        .iter()
        .filter(|(id, _)| !keep.contains(id) && !loaded.view.contains(id))
        .map(|(_, (art, _))| art.len() as u64)
        .sum();
    if loaded.bytes - evictable + incoming > budget {
        return false;
    }
    while loaded.bytes + incoming > budget {
        let Some(oldest) = loaded
            .art
            .iter()
            .filter(|(id, _)| !keep.contains(id) && !loaded.view.contains(id))
            .min_by_key(|(_, (_, used))| *used)
            .map(|(id, _)| *id)
        else {
            return false;
        };
        if let Some((art, _)) = loaded.art.remove(&oldest) {
            loaded.bytes -= art.len() as u64;
        }
    }
    true
}

fn changed(path: &str) -> PreviewError {
    failure(format!("preview resource changed: {path}; reopen required"))
}

/// One resource's file, read within its entry's declared bytes and checked
/// against the entry: why not, in fixed words, and the digest of what was
/// read, when it cannot be used.
fn checked(root: &SourceRoot, entry: &Entry) -> Result<Vec<u8>, (String, Option<[u8; 32]>)> {
    let declared = entry.bytes();
    let bytes = match root.read(&entry.path, declared) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Err(("it is missing".into(), None)),
        Err(AccessError::Link(_)) => return Err(("it is a link".into(), None)),
        Err(AccessError::TooLarge(_)) => {
            return Err((format!("it is over the {declared} byte limit"), None));
        }
        Err(_) => return Err(("it cannot be read".into(), None)),
    };
    let digest = hash(&bytes);
    let refuse = |why: &str| (why.to_owned(), Some(digest));
    if digest != entry.texture.digest.0 {
        return Err(refuse("its SHA-256 differs from the catalog's"));
    }
    let request = ResourceRequest {
        id: entry.texture.id,
        revision: 1,
        digest: entry.texture.digest,
        maximum_bytes: usize::try_from(declared).unwrap_or(usize::MAX),
    };
    let dimensions = ResourceBlob::for_request(request, bytes)
        .ok()
        .and_then(|blob| {
            let dimensions = Rgba8Image::envelope_dimensions(
                &blob,
                crate::PreviewLimits::default().scene.maximum_dimension,
                crate::PreviewLimits::default().scene.maximum_pixels,
            )
            .ok()?;
            Some((dimensions, blob.bytes().to_vec()))
        });
    let Some((dimensions, bytes)) = dimensions else {
        return Err(refuse("it is not a valid ATX1 image"));
    };
    if dimensions != (entry.texture.width, entry.texture.height) {
        return Err(refuse("its size differs from the catalog's"));
    }
    Ok(bytes)
}

/// Prepares `view` as [`crate::prepare`] does, after loading the art it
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
    let prepared = crate::prepare::prepare_with(world, catalog, cache, view, limits)?;
    // Always, so the view's art is reserved and marked used now.
    ensure(root, cache, &prepared.used, Role::View, limits)?;
    if prepared.unloaded.is_empty() {
        return Ok(prepared);
    }
    // Now every art it draws is loaded or broken.
    crate::prepare(world, catalog, cache, view, limits)
}

/// Loads the art of `protos` for palette thumbnails, as much as fits beside
/// the current view's art, and marks it used now: call it once per frame
/// for every thumbnail the frame shows. It only ever unloads other
/// thumbnails, never a view's art, and a row that cannot fit even so is
/// skipped without unloading anything. Never refused: art that fails its
/// checks when read is broken art straight away; only a change to art
/// still loaded waits for [`revalidate`].
/// [`ReadyResources::prototype_texture`] then gives the art loaded.
pub fn ensure_prototypes<'a>(
    root: &SourceRoot,
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    protos: impl IntoIterator<Item = &'a str>,
    limits: PreviewLimits,
) {
    let looks = protos.into_iter().map(|proto| (proto, None));
    ensure_variants(root, catalog, cache, looks, limits);
}

/// [`ensure_prototypes`] for prototypes with the variant whose art is
/// shown, when it is one's ([`ReadyResources::variant_texture`]).
pub fn ensure_variants<'a>(
    root: &SourceRoot,
    catalog: &PreviewCatalog,
    cache: &ReadyResources,
    looks: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    limits: PreviewLimits,
) {
    if cache.catalog_revision != catalog.revision() {
        return;
    }
    let ids: BTreeSet<u64> = looks
        .into_iter()
        .filter_map(|(proto, variant)| {
            let entry = catalog.prototypes.get(proto)?;
            cache.textures.get(entry.still_of(variant))
        })
        .map(|texture| texture.id.0)
        .collect();
    let _ = ensure(root, cache, &ids, Role::Rows, limits);
}

/// Loads the art `ids` of ghosts beside the view's, as rows' art is.
pub(crate) fn ensure_rows(
    root: &SourceRoot,
    cache: &ReadyResources,
    ids: &BTreeSet<u64>,
    limits: PreviewLimits,
) -> Result<(), PreviewError> {
    ensure(root, cache, ids, Role::Rows, limits)
}

/// A resource [`check_art`] found unusable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BrokenArt {
    pub path: String,
    /// Why, in fixed words.
    pub reason: String,
    /// The SHA-256 of what was read, when anything was.
    pub seen: Option<[u8; 32]>,
}

/// Reads and checks every resource of the catalog in turn, keeping none
/// loaded: the art `lint` covers, whatever any view draws. The unusable
/// ones, in catalog path order.
pub fn check_art(cache: &ReadyResources, root: &SourceRoot) -> Vec<BrokenArt> {
    let mut broken: Vec<BrokenArt> = cache
        .entries
        .values()
        .filter_map(|entry| {
            checked(root, entry).err().map(|(reason, seen)| BrokenArt {
                path: entry.path.clone(),
                reason,
                seen,
            })
        })
        .collect();
    broken.sort_by(|a, b| a.path.cmp(&b.path));
    broken
}

/// Recheck capability text and the art read so far before pending,
/// publication or picking: the art loaded now, normally including the
/// current view's (each must still match its catalog entry), and the broken art
/// (each must read as it did). A mismatch is actionable: explicitly reopen
/// before using the new capabilities. Art unloaded earlier is not checked:
/// if it changed on disk, it is broken art when it is next shown.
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
    let (matched, broken): (BTreeSet<u64>, Vec<Seen>) = {
        let loaded = cache.lock();
        (
            loaded.art.keys().copied().collect(),
            loaded
                .broken
                .iter()
                .map(|(id, (_, seen))| (*id, *seen))
                .collect(),
        )
    };
    for id in matched {
        // Its catalog digest is what matched before: the same bytes.
        let entry = &cache.entries[&id];
        let now = root.read(&entry.path, entry.bytes()).ok().flatten();
        if now.is_none_or(|bytes| hash(&bytes) != entry.texture.digest.0) {
            return Err(changed(&entry.path));
        }
    }
    for (id, seen) in broken {
        let entry = &cache.entries[&id];
        let now = root
            .read(&entry.path, entry.bytes())
            .ok()
            .flatten()
            .map(|bytes| hash(&bytes));
        if now != seen {
            return Err(changed(&entry.path));
        }
    }
    Ok(())
}

/// A broken resource and the digest of what was read.
type Seen = (u64, Option<[u8; 32]>);
