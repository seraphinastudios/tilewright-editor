// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! An object's look (ADR 0025): the `mix` of its prototype that its place
//! picks a variant from, or the one `variant` it always has. The object
//! names at most one of them; without either its place picks from the mix
//! `default`. World picks; nothing is picked here.
use super::{Action, RefusalCode, Session, SessionError, refuse};
use serde_json::{Value, json};
use tilewright_editor_preview::PreviewCatalog;
use tilewright_source::{DEFAULT_MIX, FieldValue, Object, VariantChoice, World};

/// The object member that says `look`, and the id it holds.
pub(super) fn member(look: &VariantChoice) -> (&'static str, &str) {
    match look {
        VariantChoice::Mix(id) => ("mix", id),
        VariantChoice::Variant(id) => ("variant", id),
    }
}

/// Refuses a `look` that prototype `proto` does not have.
pub(super) fn offered(
    world: &World,
    proto: &str,
    look: &VariantChoice,
) -> Result<(), SessionError> {
    let refused = |message: String| Err(SessionError::new(RefusalCode::InputInvalid, message));
    let Some(variants) = world.variants(proto) else {
        return refused("look refused: the prototype has no variants".into());
    };
    let (what, id) = member(look);
    let has = match look {
        VariantChoice::Mix(id) => variants.mixes().contains_key(id),
        VariantChoice::Variant(id) => variants.variants().contains_key(id),
    };
    if has {
        Ok(())
    } else {
        refused(format!(
            "look refused: the prototype has no {what} {}",
            crate::inspector::display_text(id)
        ))
    }
}

/// `look` in words, for people: `mix default`, `always old`.
#[must_use]
pub fn words(look: Option<&VariantChoice>) -> String {
    match look {
        None => format!("mix {DEFAULT_MIX}"),
        Some(VariantChoice::Mix(id)) => format!("mix {id}"),
        Some(VariantChoice::Variant(id)) => format!("always {id}"),
    }
}

/// What `action`, an [`Action::Place`], puts down, as a preview
/// needs it, with its plane tile: its prototype, layer, look and the text
/// fields that decide its facing. `None` for another action and for a
/// prototype the catalog does not grant.
#[must_use]
pub fn placed_object(catalog: &PreviewCatalog, action: &Action) -> Option<(Object, [i64; 2])> {
    let Action::Place {
        x,
        y,
        proto,
        facing,
        look,
        ..
    } = action
    else {
        return None;
    };
    let grant = catalog.editing().objects.get(proto)?;
    let mut fields: Vec<(String, FieldValue)> = grant
        .defaults
        .iter()
        .filter_map(|(name, value)| match serde_json::from_str(value) {
            Ok(Value::String(text)) => Some((name.clone(), FieldValue::String(text))),
            _ => None,
        })
        .collect();
    if let (Some(value), Some(member)) = (facing, catalog.facing(proto)) {
        fields.retain(|(name, _)| *name != member.field);
        fields.push((member.field.clone(), FieldValue::String(value.clone())));
    }
    let object = Object {
        uid: None,
        at: None,
        proto: proto.clone(),
        variant: look.clone(),
        layer: Some(grant.layer.clone()),
        sub_layer: 0,
        z: 0,
        fields,
        portal: None,
        inventory: Vec::new(),
        custom: None,
    };
    Some((object, [*x, *y]))
}

impl Session {
    pub(super) fn set_look(
        &mut self,
        uid: &str,
        look: Option<&VariantChoice>,
        expected: [u8; 32],
    ) -> Result<(), SessionError> {
        let world = self.history.document().world();
        let object = world
            .object(uid)
            .ok_or_else(|| refuse(RefusalCode::TargetUnknown, "unknown UID"))?;
        if !self.catalog.can_delete(world, uid) {
            let code = self.object_grant_refusal(uid, |_| true);
            return Err(refuse(
                code,
                if code == RefusalCode::GrantMissing {
                    "look editing refused: the catalog does not grant this object's prototype (editing.objects)"
                } else {
                    "only placed objects in the active view can have their look edited"
                },
            ));
        }
        if world.variants(&object.proto).is_none() {
            return Err(refuse(
                RefusalCode::InputInvalid,
                "look refused: the prototype has no variants",
            ));
        }
        if let Some(look) = look {
            offered(world, &object.proto, look)?;
        }
        self.verify_revision(expected)?;
        let stored = object.variant.as_ref();
        if stored == look {
            return Err(SessionError::new(
                RefusalCode::ChangeNone,
                format!("the object's look is already {}", words(look)),
            ));
        }
        let key = json!({ "uid": uid });
        let mut operations =
            vec![json!({"op":"test","object":key,"pointer":["proto"],"value":object.proto})];
        let old = stored.map(member);
        let new = look.map(member);
        match (old, new) {
            // The same member: its value alone changes.
            (Some((name, before)), Some((new_name, id))) if name == new_name => operations
                .push(json!({"op":"set","object":key,"pointer":[name],"value":id,"expect":before})),
            _ => {
                if let Some((name, before)) = old {
                    operations
                        .push(json!({"op":"remove","object":key,"pointer":[name],"expect":before}));
                }
                if let Some((name, id)) = new {
                    operations
                        .push(json!({"op":"test","object":key,"pointer":[name],"absent":true}));
                    operations.push(json!({"op":"set","object":key,"pointer":[name],"value":id}));
                }
            }
        }
        self.prepare_operations(expected, &operations)
    }
}
