// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draw-order editing (ADR 0024): an object's place among the objects of
//! its render layer and sub-layer on its tile, by World's `object.move` to
//! an index of the same tile, and its `sub_layer`, by a `set`. Each is one
//! World transaction addressed by uid, so its inverse gives the exact bytes
//! back.
use super::{RefusalCode, Session, SessionError, SourceSpellings, refuse};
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
        self.prepare(
            expected,
            &json!({"op":"object.move","uid":uid,"expect":{"proto":proto},"to":{"index":index}}),
        )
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
