// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draw-order editing (ADR 0024): an object's place among the objects of
//! its render layer and sub-layer on its tile, by a `remove` and an `insert`
//! in its chunk's list, and its `sub_layer`, by a `set`. Each is one World
//! transaction that tests what it edits, so its inverse gives the exact
//! bytes back.
use super::{RefusalCode, Session, SessionError, SourceSpellings, carry, refuse};
use crate::stack_order::{self, StackMove};
use serde_json::{Value, json};

impl Session {
    /// The prototype of placed object `uid`, when the catalog grants
    /// editing its order: the grant and view scope of a deletion.
    fn orderable(&self, uid: &str) -> Result<String, SessionError> {
        let world = self.history.document().world();
        let object = world
            .object(uid)
            .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown UID"))?;
        if !self.catalog.can_delete(world, uid) {
            let code = self.object_grant_refusal(uid, |_| true);
            return Err(refuse(
                code,
                if code == RefusalCode::GrantMissing {
                    "order editing refused: the catalog does not grant this object's prototype (editing.objects)"
                } else {
                    "only placed objects in the active view can have their order or sub-layer edited"
                },
            ));
        }
        Ok(object.proto.clone())
    }

    pub(super) fn reorder(
        &mut self,
        uid: &str,
        to: StackMove,
        expected: [u8; 32],
    ) -> Result<(), SessionError> {
        let proto = self.orderable(uid)?;
        self.verify_revision(expected)?;
        let world = self.history.document().world();
        let Some(index) = stack_order::destination(world, uid, to) else {
            let place = stack_order::place(world, uid)
                .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown UID location"))?;
            return Err(SessionError::new(
                RefusalCode::ChangeNone,
                format!(
                    "the object is already at the {} of its render layer and sub-layer on this tile. {}",
                    if to.forward() { "top" } else { "bottom" },
                    place.edge(to)
                ),
            ));
        };
        self.relist(uid, &proto, index, expected)
    }

    /// Moves placed object `uid` to `index` among its tile's other objects,
    /// as World's `object.move` counts and does it, but with every object's
    /// comments kept with it (see [`carry`]): `object.move` drops some.
    fn relist(
        &mut self,
        uid: &str,
        proto: &str,
        index: usize,
        expected: [u8; 32],
    ) -> Result<(), SessionError> {
        let unknown = || refuse(RefusalCode::TargetUnknown, "unknown UID location");
        let world = self.history.document().world();
        let location = world.object_location(uid).ok_or_else(unknown)?;
        let chunk = world
            .planes()
            .get(&location.plane)
            .and_then(|plane| plane.chunks.get(&location.chunk))
            .ok_or_else(unknown)?;
        let from = *location.path.first().ok_or_else(unknown)?;
        let at = chunk.objects.get(from).ok_or_else(unknown)?.at;
        // The places, in the list without the object, of the tile's others.
        let others = chunk.objects.iter().enumerate();
        let tile: Vec<usize> = others
            .filter(|(item, object)| *item != from && object.at == at)
            .map(|(item, _)| item - usize::from(item > from))
            .collect();
        let to = match (tile.get(index), tile.last()) {
            (Some(place), _) => *place,
            (None, Some(last)) => last + 1,
            (None, None) => return Err(unknown()),
        };
        let path = chunk.path.clone();
        let (object, texts) = self.inspect_object_source(uid, |syntax, object| {
            let text = |value: &tilewright_jsonc::Value| {
                let span = value.span();
                &syntax.source()[span.start..span.end]
            };
            let list = syntax.root().get("objects");
            let texts = list.and_then(|list| {
                let items = list.as_array()?;
                carry::texts(text(list), list.span().start, items, from, to)
            });
            let texts = texts.ok_or_else(|| {
                refuse(RefusalCode::SourceChanged, "object source location changed")
            })?;
            Ok((text(object).to_owned(), texts))
        })?;
        let operations = [
            json!({"op":"test","object":{"uid":uid},"pointer":["proto"],"value":proto}),
            json!({"op":"test","path":path,"pointer":["objects",from,"uid"],"value":uid}),
            json!({"op":"remove","path":path,"pointer":["objects",from],"separator":texts.separator}),
            json!({"op":"insert","path":path,"pointer":["objects",to],"value":Value::Null,"before":texts.before,"after":texts.after}),
        ];
        // The object goes in as the source spells it.
        let spelling = SourceSpellings {
            operations: operations.len(),
            guards: vec![(3, "value", object)],
        };
        self.prepare_guarded_operations(expected, &operations, Some(&spelling))
    }

    pub(super) fn set_sub_layer(
        &mut self,
        uid: &str,
        sub_layer: i16,
        expected: [u8; 32],
    ) -> Result<(), SessionError> {
        self.orderable(uid)?;
        self.verify_revision(expected)?;
        let world = self.history.document().world();
        if world
            .object(uid)
            .is_some_and(|object| object.sub_layer == sub_layer)
        {
            return Err(SessionError::new(
                RefusalCode::ChangeNone,
                format!("the object is already on sub-layer {sub_layer}"),
            ));
        }
        let object = json!({ "uid": uid });
        let mut set = json!({"op":"set","object":object,"pointer":["sub_layer"],"value":sub_layer});
        // An object without the member is on sub-layer 0.
        let stored = self.inspect_object_source(uid, |syntax, object| {
            let value = object.get("sub_layer");
            Ok(value.map(|value| syntax.canonical(value)))
        })?;
        if let Some(spelling) = stored {
            // Expected as the source spells it: `-0` is a spelling of 0.
            set["expect"] = Value::Null;
            let spelling = SourceSpellings {
                operations: 1,
                guards: vec![(0, "expect", spelling)],
            };
            return self.prepare_guarded_operations(expected, &[set], Some(&spelling));
        }
        self.prepare_operations(
            expected,
            &[
                json!({"op":"test","object":object,"pointer":["sub_layer"],"absent":true}),
                set,
            ],
        )
    }
}
