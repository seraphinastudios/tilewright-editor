// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Area object removal: the objects an
//! [`Action::RemoveObjects`](crate::Action::RemoveObjects) removes, every
//! granted top-level object on the covered tiles
//! (`decisions/0018-remove-objects.md`; `docs/ENGINE.md`, "Remove
//! objects").
//!
//! The rule is part of what a recorded `remove_objects` step means, so it is
//! frozen here for that kind:
//!
//! - the cells follow the stroke rule: 1 to 4,096, distinct and in
//!   increasing order, every one a tile of the active view;
//! - the catalog grants at least one object prototype, and the filter
//!   `protos` is `None` (every granted prototype) or 1 to
//!   [`MAXIMUM_FILTER_PROTOS`] distinct prototypes in increasing order, each
//!   granted by the catalog's `editing.objects`;
//! - on each covered tile, in cell order, every top-level object whose
//!   prototype the catalog grants, and which the filter holds, is removed
//!   with its inventory, from the top of the tile's stack down (descending
//!   stack index), so the indices of the objects below stay valid while
//!   World carries the removals out in order;
//! - objects the catalog does not grant stay, and a note counts them;
//! - `skip_layers` is `None` or 1 to [`MAXIMUM_SKIP_LAYERS`] render layers
//!   of the profile, distinct and in increasing order; granted objects the
//!   filter holds on one of them stay, and a note counts them (the desktop
//!   names the layers it hides, so a person removes only what is drawn and
//!   the action records it; ADR 0021, E3);
//! - more than [`MAXIMUM_REMOVED_OBJECTS`] objects refuse the whole action
//!   with `input.budget`, never cut short; none refuse it with
//!   `change.none`.
//!
//! Each removal is addressed by tile and stack index, with an `expect` of
//! the object's prototype and its uid when it has one, so objects without
//! a uid are reached too.
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use tilewright_editor_preview::PreviewCatalog;
use tilewright_source::{Object, Portal, World};

use crate::session::refusal::refuse;
use crate::{RefusalCode, SessionError};

/// The most objects one `remove_objects` removes. Above it the action is
/// refused whole with `input.budget`, never cut short. Measured against
/// World's work limit for chunk files at the editor's per-document bound
/// (`decisions/0018-remove-objects.md`, "The cap").
pub const MAXIMUM_REMOVED_OBJECTS: usize = 1024;

/// The most prototypes a `remove_objects` filter names.
pub const MAXIMUM_FILTER_PROTOS: usize = 64;

/// The most render layers a `remove_objects` skips.
pub const MAXIMUM_SKIP_LAYERS: usize = 64;

/// One object a `remove_objects` removes: its plane tile, its stack index
/// among the tile's objects in the committed World (which is also its
/// index when World removes it, since the objects above it on its tile are
/// removed first), its prototype and its uid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Removal {
    pub at: [i64; 2],
    pub index: usize,
    pub proto: String,
    pub uid: Option<String>,
}

/// What a `remove_objects` does: the removals in the order World carries
/// them out, and how many top-level objects on the covered tiles the
/// catalog does not grant, which stay.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemovalPlan {
    pub removals: Vec<Removal>,
    pub ungranted: usize,
    /// Granted objects the filter holds on a skipped render layer, which
    /// stay.
    pub hidden: usize,
}

/// A filter's shape: 1 to [`MAXIMUM_FILTER_PROTOS`] prototypes, distinct
/// and in increasing order.
///
/// # Errors
/// `input.budget` for none or too many, `input.invalid` for an order that
/// is not strictly increasing.
pub fn check_filter(protos: &[String]) -> Result<(), SessionError> {
    if protos.is_empty() || protos.len() > MAXIMUM_FILTER_PROTOS {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!(
                "an object filter names 1 to {MAXIMUM_FILTER_PROTOS} prototypes, or is null for every granted prototype"
            ),
        ));
    }
    if !protos.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "an object filter's prototypes must be distinct and ordered",
        ));
    }
    Ok(())
}

/// A skip list's shape: 1 to [`MAXIMUM_SKIP_LAYERS`] render layers of the
/// profile, distinct and in increasing order.
///
/// # Errors
/// `input.budget` for none or too many, `input.invalid` for an order that
/// is not strictly increasing, `target.unknown` for a name that is not a
/// render layer, naming its position.
pub fn check_skip_layers(world: &World, layers: &[String]) -> Result<(), SessionError> {
    if layers.is_empty() || layers.len() > MAXIMUM_SKIP_LAYERS {
        return Err(refuse(
            RefusalCode::InputBudget,
            &format!(
                "skipped layers name 1 to {MAXIMUM_SKIP_LAYERS} render layers, or are null for none"
            ),
        ));
    }
    if !layers.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "skipped layers must be distinct and ordered",
        ));
    }
    let profile = world.profile();
    if let Some(index) = layers
        .iter()
        .position(|layer| profile.render_layer_index(layer).is_none())
    {
        return Err(SessionError::new(
            RefusalCode::TargetUnknown,
            format!(
                "skipped layer {} is not a render layer of the profile",
                index + 1
            ),
        ));
    }
    Ok(())
}

/// The plane tile's chunk key and chunk-local position, or `None` off the
/// plane's range.
fn locate(chunk_size: u16, layer: i32, [x, y]: [i64; 2]) -> Option<((i32, i64, i64), [u16; 2])> {
    let size = i64::from(chunk_size);
    if size == 0 {
        return None;
    }
    let local = |v: i64| u16::try_from(v.rem_euclid(size)).ok();
    Some((
        (layer, x.div_euclid(size), y.div_euclid(size)),
        [local(x)?, local(y)?],
    ))
}

/// The objects one `remove_objects` removes, in order, refused as its
/// dispatch would refuse it (before the revision): the stroke rule, the
/// view, the grants (a catalog that grants no object prototype, then the
/// filter's shape, then each of its prototypes' grant), the cap, then a
/// change that removes nothing.
///
/// # Errors
/// The refusal, with its stable [`RefusalCode`].
pub fn plan(
    world: &World,
    catalog: &PreviewCatalog,
    plane: &str,
    layer: i32,
    cells: &[[i64; 2]],
    (protos, skip_layers): (Option<&[String]>, Option<&[String]>),
) -> Result<RemovalPlan, SessionError> {
    crate::session::stroke_cells(cells)?;
    if !cells
        .iter()
        .all(|&[x, y]| catalog.tile_in_active_view(plane, layer, x, y))
    {
        return Err(refuse(
            RefusalCode::ScopeOutsideView,
            "objects can only be removed from tiles of the active view",
        ));
    }
    let grants = &catalog.editing().objects;
    if grants.is_empty() {
        return Err(refuse(
            RefusalCode::GrantMissing,
            "deletion capability refused: the catalog grants no object prototype",
        ));
    }
    if let Some(protos) = protos {
        check_filter(protos)?;
        if let Some(index) = protos.iter().position(|proto| !grants.contains_key(proto)) {
            return Err(SessionError::new(
                RefusalCode::GrantMissing,
                format!(
                    "deletion capability refused: the catalog does not grant prototype {} of the filter",
                    index + 1
                ),
            ));
        }
    }
    if let Some(layers) = skip_layers {
        check_skip_layers(world, layers)?;
    }
    let hidden = skip_layers.unwrap_or_default();
    let mut found = RemovalPlan::default();
    let Some(source) = world.planes().get(plane) else {
        return Err(refuse(RefusalCode::TargetUnknown, "unknown plane"));
    };
    for &at in cells {
        let Some((key, local)) = locate(source.chunk_size, layer, at) else {
            continue;
        };
        let Some(chunk) = source.chunks.get(&key) else {
            continue;
        };
        let stack: Vec<&Object> = chunk
            .objects
            .iter()
            .filter(|object| object.at == Some(local))
            .collect();
        for (index, object) in stack.iter().enumerate().rev() {
            if !grants.contains_key(&object.proto) {
                found.ungranted += 1;
                continue;
            }
            if protos.is_some_and(|protos| protos.binary_search(&object.proto).is_err()) {
                continue;
            }
            if object
                .layer
                .as_ref()
                .is_some_and(|layer| hidden.binary_search(layer).is_ok())
            {
                found.hidden += 1;
                continue;
            }
            found.removals.push(Removal {
                at,
                index,
                proto: object.proto.clone(),
                uid: object.uid.clone(),
            });
        }
    }
    if found.removals.len() > MAXIMUM_REMOVED_OBJECTS {
        return Err(SessionError::new(
            RefusalCode::InputBudget,
            format!(
                "object removal refused: the covered tiles hold {} objects to remove, more than the {MAXIMUM_REMOVED_OBJECTS} one action removes; remove them in smaller areas",
                found.removals.len()
            ),
        ));
    }
    if found.removals.is_empty() {
        let mut message = match found.ungranted {
            0 => "object removal changes nothing: the covered tiles hold no object to remove"
                .to_owned(),
            count => format!(
                "object removal changes nothing: the covered tiles hold no object to remove; {count} object{} the catalog does not grant {} there",
                plural(count),
                if count == 1 { "stays" } else { "stay" }
            ),
        };
        if found.hidden > 0 {
            let _ = write!(message, "; {}", hidden_words(found.hidden));
        }
        return Err(SessionError::new(RefusalCode::ChangeNone, message));
    }
    Ok(found)
}

/// The `object.remove` operation of `removal`, addressed by tile and stack
/// index.
#[must_use]
pub fn operation(plane: &str, layer: i32, removal: &Removal) -> serde_json::Value {
    let mut expect = serde_json::Map::new();
    expect.insert("proto".into(), removal.proto.clone().into());
    if let Some(uid) = &removal.uid {
        expect.insert("uid".into(), uid.clone().into());
    }
    serde_json::json!({"op": "object.remove", "plane": plane, "layer": layer,
        "at": removal.at, "index": removal.index, "expect": expect})
}

/// The words for `count` objects of hidden layers that stay.
#[must_use]
pub fn hidden_words(count: usize) -> String {
    if count == 1 {
        "1 object on a hidden layer stays".to_owned()
    } else {
        format!("{count} objects on hidden layers stay")
    }
}

/// At most this many names are listed in the summary per kind.
const MAXIMUM_NAMES: usize = 3;
/// At most this many prototypes are counted by name in the summary.
const MAXIMUM_PROTOS: usize = 8;

/// The summary note of a `remove_objects`, first among its notes: the
/// objects removed by prototype, the inventory deleted with them, the uids
/// freed, the portals and anchors that target a cleared tile, and the
/// objects the catalog does not grant, which stay. Judged against the
/// `committed` World that still holds the objects.
pub(crate) fn notes(
    committed: &World,
    plane: &str,
    layer: i32,
    found: &RemovalPlan,
) -> Vec<String> {
    let Some(source) = committed.planes().get(plane) else {
        return Vec::new();
    };
    let mut by_proto: BTreeMap<&str, usize> = BTreeMap::new();
    let mut carried = 0usize;
    let mut uids: Vec<String> = Vec::new();
    let mut removed: Vec<&Object> = Vec::new();
    let mut cleared: Vec<[i64; 2]> = Vec::new();
    for removal in &found.removals {
        *by_proto.entry(removal.proto.as_str()).or_default() += 1;
        if cleared.last() != Some(&removal.at) {
            cleared.push(removal.at);
        }
        let Some(object) = object_at(source, layer, removal.at, removal.index) else {
            continue;
        };
        if let Some(uid) = &object.uid {
            uids.push(crate::removal::short(uid));
        }
        let mut pending: Vec<&Object> = object.inventory.iter().rev().collect();
        removed.push(object);
        while let Some(entry) = pending.pop() {
            carried += 1;
            if let Some(uid) = &entry.uid {
                uids.push(crate::removal::short(uid));
            }
            removed.push(entry);
            pending.extend(entry.inventory.iter().rev());
        }
    }
    let count = found.removals.len();
    let mut counted: Vec<String> = by_proto
        .iter()
        .take(MAXIMUM_PROTOS)
        .map(|(proto, count)| format!("{count} {}", crate::removal::short(proto)))
        .collect();
    if by_proto.len() > MAXIMUM_PROTOS {
        let rest: usize = by_proto.values().skip(MAXIMUM_PROTOS).sum();
        counted.push(format!("{rest} of other prototypes"));
    }
    let mut line = format!(
        "Removes {count} object{} from {} tile{}: {}.",
        plural(count),
        cleared.len(),
        plural(cleared.len()),
        counted.join(", ")
    );
    if carried > 0 {
        let _ = write!(
            line,
            " {carried} inventory object{} {} deleted with them.",
            plural(carried),
            if carried == 1 { "is" } else { "are" },
        );
    }
    if !uids.is_empty() {
        let _ = write!(
            line,
            " Freed uid{} {}; do not reuse {} for other objects.",
            plural(uids.len()),
            list(&uids),
            if uids.len() == 1 { "it" } else { "them" },
        );
    }
    cleared.sort_unstable();
    let removed: HashSet<*const Object> = removed.into_iter().map(std::ptr::from_ref).collect();
    let targets = dependents(committed, plane, layer, &cleared, &removed);
    if !targets.is_empty() {
        let one = targets.len() == 1;
        let _ = write!(
            line,
            " Warning: {} target{} a cleared tile; {} will still target {} after the removal.",
            list(&targets),
            if one { "s" } else { "" },
            if one { "it" } else { "they" },
            if one { "that tile" } else { "those tiles" },
        );
    }
    let mut lines = vec![line];
    lines.extend(staying(found));
    lines
}

/// The notes on the objects of the covered tiles that stay: those of
/// skipped layers, then the ungranted ones.
fn staying(found: &RemovalPlan) -> Vec<String> {
    let mut lines = Vec::new();
    if found.hidden > 0 {
        lines.push(format!(
            "{}: {pronoun} not drawn, so {pronoun} not removed.",
            hidden_words(found.hidden),
            pronoun = if found.hidden == 1 {
                "it is"
            } else {
                "they are"
            },
        ));
    }
    if found.ungranted > 0 {
        lines.push(format!(
            "{} object{} on the covered tiles {} not granted by the catalog and {}.",
            found.ungranted,
            plural(found.ungranted),
            if found.ungranted == 1 { "is" } else { "are" },
            if found.ungranted == 1 {
                "stays"
            } else {
                "stay"
            },
        ));
    }
    lines
}

/// The `index`-th top-level object on plane tile `at` of `layer`.
pub(crate) fn object_at(
    plane: &tilewright_source::Plane,
    layer: i32,
    at: [i64; 2],
    index: usize,
) -> Option<&Object> {
    let (key, local) = locate(plane.chunk_size, layer, at)?;
    plane
        .chunks
        .get(&key)?
        .objects
        .iter()
        .filter(|object| object.at == Some(local))
        .nth(index)
}

/// The anchors of `plane` on `layer` at a cleared tile, then the portals
/// anywhere that lead to one, other than the objects removed (`removed`,
/// with their inventories), as names.
fn dependents(
    world: &World,
    plane: &str,
    layer: i32,
    cleared: &[[i64; 2]],
    removed: &HashSet<*const Object>,
) -> Vec<String> {
    let at_cleared = |target: (&str, i32, [i64; 2])| {
        target.0 == plane && target.1 == layer && cleared.binary_search(&target.2).is_ok()
    };
    let mut names = Vec::new();
    if let Some(own) = world.planes().get(plane) {
        for (id, anchor) in &own.anchors {
            if at_cleared((plane, anchor.layer, anchor.at)) {
                names.push(format!("anchor {}", crate::removal::short(id)));
            }
        }
    }
    for (source_plane, source) in world.planes() {
        for chunk in source.chunks.values() {
            for object in chunk.depth_first() {
                let Some(portal) = &object.portal else {
                    continue;
                };
                if removed.contains(&std::ptr::from_ref(object)) {
                    continue;
                }
                let target = match portal {
                    Portal::Location {
                        plane: target,
                        layer,
                        at,
                    } => Some((target.as_deref().unwrap_or(source_plane), *layer, *at)),
                    Portal::Anchor {
                        plane: target,
                        anchor,
                    } => {
                        let target = target.as_deref().unwrap_or(source_plane);
                        world
                            .planes()
                            .get(target)
                            .and_then(|p| p.anchors.get(anchor))
                            .map(|a| (target, a.layer, a.at))
                    }
                };
                if target.is_some_and(at_cleared) {
                    names.push(object.uid.as_deref().map_or_else(
                        || "an unnamed portal".to_owned(),
                        |id| format!("portal {}", crate::removal::short(id)),
                    ));
                }
            }
        }
    }
    names
}

/// The first names, then a count of the rest.
fn list(names: &[String]) -> String {
    let mut listed: Vec<String> = names.iter().take(MAXIMUM_NAMES).cloned().collect();
    if names.len() > MAXIMUM_NAMES {
        listed.push(format!("{} more", names.len() - MAXIMUM_NAMES));
    }
    listed.join(", ")
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}
