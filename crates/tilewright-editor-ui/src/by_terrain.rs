// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Matching by terrain rather than by raw value: the `by_terrain` member
//! of [`Action::PaintStroke`](crate::Action::PaintStroke) and
//! [`Action::FillTerrain`](crate::Action::FillTerrain)
//! (`decisions/0016-by-terrain.md`).
//!
//! A value's *terrain* is the terrain of the profile's transitions whose
//! `protos` hold it (World FORMAT.md, section 13); a value in no terrain,
//! and the empty value, have none. The rules, frozen for both kinds:
//!
//! - **Brush.** When the stroke writes a terrain's first prototype, the
//!   cells whose value is already of that terrain are left out, so their
//!   variants survive. When it writes a variant, a value in no terrain, or
//!   erases, the member changes nothing.
//! - **Fill and replace.** When the start cell's value has terrain `T`, the
//!   region matches every cell whose value has terrain `T`; otherwise it
//!   matches the start cell's raw value, as without the member. Then, as
//!   for the brush, a fill writing a terrain's first prototype leaves out
//!   the region's cells already of that terrain.
//!
//! The member is refused with [`RefusalCode::InputInvalid`] when the
//! profile has no transitions or the grid is not their terrain layer.
use tilewright_source::World;
use tilewright_source::transitions::Transitions;

use crate::session::refusal::refuse;
use crate::{RefusalCode, SessionError};

/// The profile's transitions when ground grid `grid` is their terrain
/// layer: what `by_terrain` reads.
///
/// # Errors
/// [`RefusalCode::InputInvalid`] when the profile has no transitions, or
/// `grid` is not their terrain layer.
pub(crate) fn transitions<'w>(
    world: &'w World,
    grid: &str,
) -> Result<&'w Transitions, SessionError> {
    let profile = world.profile();
    let Some(transitions) = profile.transitions.as_deref() else {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "by_terrain refused: the World profile has no terrain transitions",
        ));
    };
    if profile
        .ground_layers
        .get(transitions.terrain_layer())
        .is_none_or(|layer| layer != grid)
    {
        return Err(refuse(
            RefusalCode::InputInvalid,
            "by_terrain refused: the grid is not the terrain layer of the profile's transitions",
        ));
    }
    Ok(transitions)
}

/// The index of the terrain `value` belongs to, if any; the empty value
/// belongs to none.
pub(crate) fn terrain_of(transitions: &Transitions, value: Option<&str>) -> Option<usize> {
    value.and_then(|value| transitions.terrain_of(value))
}

/// The terrain a brush stroke or a fill writing `proto` keeps: the
/// terrain whose first prototype `proto` is. `None` for a variant, a
/// value in no terrain, and an erase, for which `by_terrain` changes
/// nothing.
pub(crate) fn kept_terrain(transitions: &Transitions, proto: Option<&str>) -> Option<usize> {
    let proto = proto?;
    let terrain = transitions.terrain_of(proto)?;
    (transitions.paint(terrain) == Some(proto)).then_some(terrain)
}
