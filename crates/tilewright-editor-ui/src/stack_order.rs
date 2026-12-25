// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The order of the objects on one tile (ADR 0024, "Draw-order editing").
//! World draws a tile's objects by render layer, then by sub-layer, then in
//! the order its chunk lists them, the later in front (FORMAT.md section
//! 7). Objects equal in the first two form a group, and only within its
//! group does an object's place in the list say what covers what. This
//! module reads an object's place in its group and works out where
//! [`crate::Action::Reorder`] puts it; the desktop asks the same functions,
//! so its rows cannot disagree with the engine.
//!
//! An object belongs to its head tile, its `at`, whatever its footprint.
//! Objects with and without a uid count alike.
use tilewright_source::{Object, World};

/// Where [`crate::Action::Reorder`] puts an object within its group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StackMove {
    /// In front of the next object of the group.
    Up,
    /// Behind the previous object of the group.
    Down,
    /// In front of the whole group.
    Top,
    /// Behind the whole group.
    Bottom,
}

impl StackMove {
    /// Every move, in the order the desktop lists them.
    pub const ALL: [Self; 4] = [Self::Up, Self::Down, Self::Top, Self::Bottom];

    /// The move's name in the Action JSON form.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    /// The move named `name` in the Action JSON form.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|to| to.name() == name)
    }

    /// Whether the move goes toward the front.
    #[must_use]
    pub const fn forward(self) -> bool {
        matches!(self, Self::Up | Self::Top)
    }
}

/// What holds an object at the edge of its group: the nearest object of the
/// tile beyond the group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Beyond<'w> {
    /// No object of the tile is beyond the group.
    Nothing,
    /// An object of another render layer (`None`: of no render layer).
    Layer(Option<&'w str>),
    /// An object of the same render layer on another sub-layer.
    SubLayer(i16),
}

/// A placed object's place among its tile's objects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StackPlace<'w> {
    pub layer: Option<&'w str>,
    pub sub_layer: i16,
    /// How many objects of the group are in front of it.
    pub in_front: usize,
    /// How many objects the group holds, itself included.
    pub count: usize,
    pub above: Beyond<'w>,
    pub below: Beyond<'w>,
}

impl StackPlace<'_> {
    /// Whether `to` would change the object's place.
    #[must_use]
    pub const fn can(&self, to: StackMove) -> bool {
        if to.forward() {
            self.in_front > 0
        } else {
            self.in_front + 1 < self.count
        }
    }

    /// What holds the object at the edge `to` moves toward, in words:
    /// "Above it: wall layer".
    #[must_use]
    pub fn edge(&self, to: StackMove) -> String {
        let (side, beyond) = if to.forward() {
            ("Above", self.above)
        } else {
            ("Below", self.below)
        };
        match beyond {
            Beyond::Nothing => format!("{side} it: no object on this tile"),
            Beyond::Layer(Some(layer)) => format!("{side} it: {layer} layer"),
            Beyond::Layer(None) => format!("{side} it: an object without a layer"),
            Beyond::SubLayer(sub_layer) => format!("{side} it: sub-layer {sub_layer}"),
        }
    }
}

/// The tile's objects in list order, and `uid`'s index among them.
fn tile_objects<'w>(world: &'w World, uid: &str) -> Option<(Vec<&'w Object>, usize)> {
    let location = world.object_location(uid)?;
    let [index] = location.path[..] else {
        return None;
    };
    let objects = &world
        .planes()
        .get(&location.plane)?
        .chunks
        .get(&location.chunk)?
        .objects;
    let at = objects.get(index)?.at?;
    let own = objects[..index]
        .iter()
        .filter(|object| object.at == Some(at))
        .count();
    let tile = objects
        .iter()
        .filter(|object| object.at == Some(at))
        .collect();
    Some((tile, own))
}

/// Whether two objects of a tile are of one group.
fn grouped(one: &Object, other: &Object) -> bool {
    one.layer == other.layer && one.sub_layer == other.sub_layer
}

/// The place of placed object `uid` on its tile; `None` for an unknown uid
/// or an object carried in an inventory.
#[must_use]
pub fn place<'w>(world: &'w World, uid: &str) -> Option<StackPlace<'w>> {
    let (tile, own) = tile_objects(world, uid)?;
    let object = tile[own];
    // As the picture ranks them: every ground layer before all others.
    let key = |object: &Object| {
        let rank = object.layer.as_ref().and_then(|layer| {
            let profile = world.profile();
            let at = profile
                .render_layers
                .iter()
                .position(|name| name == layer)?;
            Some((!profile.ground_layers.contains(layer), at))
        });
        (rank, object.sub_layer)
    };
    let beyond = |next: Option<&&'w Object>| match next {
        None => Beyond::Nothing,
        Some(next) if next.layer == object.layer => Beyond::SubLayer(next.sub_layer),
        Some(next) => Beyond::Layer(next.layer.as_deref()),
    };
    let own_key = key(object);
    let above = tile
        .iter()
        .filter(|other| key(other) > own_key)
        .min_by_key(|other| key(other));
    let below = tile
        .iter()
        .filter(|other| key(other) < own_key)
        .max_by_key(|other| key(other));
    let members = |objects: &[&Object]| {
        let found = objects.iter().filter(|other| grouped(other, object));
        found.count()
    };
    Some(StackPlace {
        layer: object.layer.as_deref(),
        sub_layer: object.sub_layer,
        in_front: members(&tile[own + 1..]),
        count: members(&tile),
        above: beyond(above),
        below: beyond(below),
    })
}

/// The index, among the tile's other objects, that `to` moves object `uid`
/// to, as World's `object.move` counts its `to.index`. Right in front of, or behind, the
/// group's next, previous, last or first object, so objects of other groups
/// between them keep their own order. `None` when it is there already, or
/// for an object [`place`] knows no place of.
#[must_use]
pub fn destination(world: &World, uid: &str, to: StackMove) -> Option<usize> {
    let (tile, own) = tile_objects(world, uid)?;
    let mut members = (0..tile.len()).filter(|index| grouped(tile[*index], tile[own]));
    // Going forward, the member met moves back by one when the object
    // leaves its place, so right in front of it is the member's own index;
    // going back, that index is right behind it.
    match to {
        StackMove::Up => members.find(|index| *index > own),
        StackMove::Top => members.next_back().filter(|index| *index > own),
        StackMove::Down => members.take_while(|index| *index < own).last(),
        StackMove::Bottom => members.next().filter(|index| *index < own),
    }
}
