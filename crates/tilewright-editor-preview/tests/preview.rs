// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fmt::Write, fs, path::Path};
use tilewright_editor_preview::{
    AnchorGrant, HeightGrant, MAXIMUM_HEIGHT, ObjectGrant, Palette, PreviewLimits, RoadBank,
    RoadHeights, RoadPaint, RoadStyle, SelectionKey, ZoneGrant, loader, placeholder_resources,
    prepare, render_scene,
};
use tilewright_render_api::{BackendPreference, TargetDescriptor, TargetKind};
use tilewright_render_resources::ResourceRequest;
use tilewright_render_testkit::ReferenceRenderer;
use tilewright_scene::{Digest256, ResourceId};
use tilewright_source::{SourceRoot, VariantChoice, World};

fn put(root: &Path, path: &str, text: &str) {
    let p = root.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}
fn digest(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(output, "{byte:02x}").unwrap();
    }
    output
}
fn atx(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let mut b = b"ATX1".to_vec();
    b.extend(width.to_le_bytes());
    b.extend(height.to_le_bytes());
    for _ in 0..width * height {
        b.extend(color);
    }
    b
}
fn fixture(iso: bool, negative: bool) -> (tempfile::TempDir, SourceRoot, World, Value) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(
        root,
        "world.jsonc",
        r#"{"format":"tilewright.world/1","profile":"profile/profile.jsonc","planes":["main"]}"#,
    );
    let projection = if iso {
        json!({"kind":"isometric","tile_width":32,"tile_height":16})
    } else {
        json!({"kind":"top_down","tile_size":32})
    };
    put(root,"profile/profile.jsonc",&json!({"format":"tilewright.profile/1","id":"preview.test","version":"1","projection":projection,"render_layers":["floor","item"],"ground_layers":["floor"],"definition_types":{"proto":{"schema":"schema/empty.jsonc"}},"object_fields":"schema/empty.jsonc","zone_properties":"schema/empty.jsonc","layer_height":8}).to_string());
    put(
        root,
        "profile/schema/empty.jsonc",
        r#"{"format":"tilewright.schema/1","fields":{}}"#,
    );
    for proto in ["grass", "marker"] {
        put(
            root,
            &format!("defs/proto/{proto}.jsonc"),
            &json!({"format":"tilewright.def/1","type":"proto","id":proto,"fields":{}}).to_string(),
        );
    }
    put(
        root,
        "planes/main/plane.jsonc",
        r#"{"format":"tilewright.plane/1","id":"main","kind":"shared","chunk_size":32}"#,
    );
    let (cx, x, bounds) = if negative {
        (-1, 31, [-1, 0, 2, 1])
    } else {
        (0, 0, [0, 0, 2, 1])
    };
    let chunk = json!({"format":"tilewright.chunk/1","plane":"main","layer":0,"chunk":[cx,0],"terrain":{"floor":{"palette":{"g":"grass"},"fill":"g"}},"objects":[{"uid":"marker_1","at":[x,0],"proto":"marker","layer":"item","sub_layer":2,"z":0}]});
    put(
        root,
        &format!("planes/main/layers/0/{cx}_0.jsonc"),
        &chunk.to_string(),
    );
    let mut resources = Vec::new();
    for (id, width, height, color) in [
        ("grass", 32, if iso { 16 } else { 32 }, [20, 180, 40, 255]),
        ("marker", 16, 32, [220, 30, 40, 255]),
    ] {
        let b = atx(width, height, color);
        let p = format!("preview-assets/{id}.atx1");
        fs::create_dir_all(root.join("preview-assets")).unwrap();
        fs::write(root.join(&p), &b).unwrap();
        resources.push(json!({"id":id,"path":p,"sha256":digest(&b),"width":width,"height":height,"license":"MIT","author":"Seraphina Studios","notice":"authored deterministic geometric fixture"}));
    }
    let catalog = json!({"format":"tilewright.editor-preview/1","profile":{"id":"preview.test","version":"1"},"view":{"plane":"main","layer":0,"bounds":bounds},"presentation":"schematic","resources":resources,"prototypes":[{"proto":"grass","resource":"grass","anchor":"ground"},{"proto":"marker","resource":"marker","anchor":"standing"}],"editing":{"movable_uids":["marker_1"],"terrain":[{"grid":"floor","values":["grass"]}],"fields":[]}});
    put(root, "preview.jsonc", &catalog.to_string());
    let source = SourceRoot::new(root);
    let world = tilewright_source::load(root).unwrap();
    (dir, source, world, catalog)
}

#[test]
fn reference_pixels_masks_and_empty_cell_selection_are_concrete() {
    let (_dir, root, world, _) = fixture(false, false);
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let view = catalog.default_view(&world, 128, 96, 7);
    let prepared = prepare(&world, &catalog, &cache, &view, limits).unwrap();
    let mut renderer = ReferenceRenderer::new(TargetDescriptor {
        kind: TargetKind::Offscreen,
        width: 128,
        height: 96,
        backend: BackendPreference::Automatic,
    })
    .unwrap();
    let frame = render_scene(&mut renderer, &prepared.scene, prepared.resources.clone()).unwrap();
    // Fixed pixels are independent expected art/position facts, not geometry
    // recomputed by the bridge. The standing marker covers the first tile.
    assert_eq!(
        &frame.rgba8[(32 * 128 + 40) * 4..(32 * 128 + 40) * 4 + 4],
        &[220, 30, 40, 255]
    );
    assert_eq!(
        prepared.pick(7, 40, 32, false).unwrap(),
        Some(SelectionKey::Object {
            uid: "marker_1".into()
        })
    );
    assert_eq!(
        prepared.pick(7, 80, 48, false).unwrap(),
        Some(SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 1,
            y: 0
        })
    );
    assert_eq!(
        prepared.pick(7, 80, 48, true).unwrap(),
        Some(SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 1,
            y: 0
        })
    );
    assert!(prepared.pick(6, 40, 32, false).is_err());
    assert!(prepared.pick(7, 128, 0, false).is_err());
}

#[test]
fn empty_terrain_has_a_reference_hit_with_no_main_hit() {
    let (dir, root, _, _) = fixture(false, false);
    let path = dir.path().join("planes/main/layers/0/0_0.jsonc");
    let mut chunk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    chunk["terrain"] = json!({});
    fs::write(path, chunk.to_string()).unwrap();
    let world = tilewright_source::load(dir.path()).unwrap();
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let p = prepare(
        &world,
        &catalog,
        &cache,
        &catalog.default_view(&world, 128, 96, 1),
        limits,
    )
    .unwrap();
    assert_eq!(p.pick(1, 80, 48, false).unwrap(), None);
    assert_eq!(
        p.pick(1, 80, 48, true).unwrap(),
        Some(SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 1,
            y: 0
        })
    );
}

#[test]
fn catalog_and_resource_edits_invalidate_without_world_revision_change() {
    let (dir, root, world, mut text) = fixture(false, false);
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let original = world.source_digest();
    text["editing"]["movable_uids"] = json!([]);
    put(dir.path(), "preview.jsonc", &text.to_string());
    assert_eq!(
        tilewright_source::load(dir.path()).unwrap().source_digest(),
        original
    );
    assert!(loader::revalidate(&root, &catalog, &cache, limits).is_err());
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    fs::write(
        dir.path().join("preview-assets/marker.atx1"),
        atx(16, 32, [1, 2, 3, 255]),
    )
    .unwrap();
    assert!(loader::revalidate(&root, &catalog, &cache, limits).is_err());
    // Art that does not match its entry no longer refuses the catalog: it
    // is broken, and drawn with placeholder art (ADR 0021).
    let (_, cache) = loader::load(&root, &world, limits).unwrap();
    assert_eq!(cache.loaded().2, 1);
}

#[test]
fn catalog_rejects_unknown_duplicate_capabilities_paths_and_bad_resources() {
    let (dir, root, world, original) = fixture(false, false);
    let limits = PreviewLimits::default();
    for mutation in 0..9 {
        let mut c = original.clone();
        match mutation {
            0 => c["extra"] = json!(true),
            1 => c["resources"][0]["path"] = json!("preview-assets/../grass.atx1"),
            2 => c["resources"][0]["license"] = json!("GPL-2.0"),
            3 => c["resources"][0]["width"] = json!(0),
            4 => c["resources"][0]["sha256"] = json!("A".repeat(64)),
            5 => c["prototypes"][1] = c["prototypes"][0].clone(),
            6 => c["editing"]["movable_uids"] = json!(["marker_1", "marker_1"]),
            7 => c["view"]["bounds"] = json!([0, 0, 9_007_199_254_740_991_i64, 2]),
            _ => c["resources"][0]["author"] = json!(""),
        }
        put(dir.path(), "preview.jsonc", &c.to_string());
        assert!(
            loader::load(&root, &world, limits).is_err(),
            "case {mutation}"
        );
    }
    put(
        dir.path(),
        "preview.jsonc",
        &original
            .to_string()
            .replacen("\"format\":", "\"format\":\"duplicate\",\"format\":", 1),
    );
    assert!(loader::load(&root, &world, limits).is_err());
    put(dir.path(), "preview.jsonc", &original.to_string());
    let tight = PreviewLimits {
        maximum_catalog_bytes: 16,
        ..limits
    };
    assert!(loader::load(&root, &world, tight).is_err());
    // A truncated file is broken art, not a refused catalog (ADR 0021).
    fs::write(dir.path().join("preview-assets/grass.atx1"), b"ATX1").unwrap();
    let (_, cache) = loader::load(&root, &world, limits).unwrap();
    assert_eq!(cache.loaded().2, 1);
}

#[test]
fn identity_is_deterministic_across_negative_chunk_boundary_and_projection() {
    for iso in [false, true] {
        let (_dir, root, world, _) = fixture(iso, true);
        let limits = PreviewLimits::default();
        let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
        let view = catalog.default_view(&world, 128, 96, 3);
        let a = prepare(&world, &catalog, &cache, &view, limits).unwrap();
        let b = prepare(&world, &catalog, &cache, &view, limits).unwrap();
        assert_eq!(a.scene, b.scene);
        assert_eq!(a.picks, b.picks);
        assert!(
            a.picks
                .values()
                .any(|key| matches!(key,SelectionKey::Object{uid} if uid=="marker_1"))
        );
        assert!(
            a.cell_picks
                .values()
                .any(|key| matches!(key, SelectionKey::Cell { x: -1, .. }))
        );
        assert!(
            a.cell_picks
                .values()
                .any(|key| matches!(key, SelectionKey::Cell { x: 0, .. }))
        );
        assert!(a.picks.keys().all(|id| id.0 > 0));
        let mut invalid = view.clone();
        invalid.frame_revision = 0;
        assert!(prepare(&world, &catalog, &cache, &invalid, limits).is_err());
        invalid.frame_revision = 3;
        invalid.bounds = [i64::MAX, 0, 2, 1];
        assert!(prepare(&world, &catalog, &cache, &invalid, limits).is_err());
        let request = ResourceRequest {
            id: ResourceId(1),
            revision: 2,
            digest: Digest256([1; 32]),
            maximum_bytes: 4096,
        };
        assert!(a.resources.load(request).is_err());
    }
}

#[cfg(unix)]
#[test]
fn retained_root_refuses_resource_symlink() {
    let (dir, root, world, _) = fixture(false, false);
    let p = dir.path().join("preview-assets/grass.atx1");
    fs::remove_file(&p).unwrap();
    std::os::unix::fs::symlink("marker.atx1", p).unwrap();
    // The link is not followed: the art is broken, not read through it.
    let (_, cache) = loader::load(&root, &world, PreviewLimits::default()).unwrap();
    assert_eq!(cache.loaded().2, 1);
}

#[test]
fn spatial_height_render_rank_sub_layer_and_z_reach_the_shared_compiler() {
    let (dir, root, _, mut catalog_text) = fixture(false, false);
    let old = dir.path().join("planes/main/layers/0/0_0.jsonc");
    let mut chunk: Value = serde_json::from_slice(&fs::read(&old).unwrap()).unwrap();
    chunk["layer"] = json!(1);
    chunk["objects"][0]["z"] = json!(4);
    let mut behind = chunk["objects"][0].clone();
    behind["uid"] = json!("marker_2");
    behind["sub_layer"] = json!(-2);
    behind["z"] = json!(0);
    chunk["objects"].as_array_mut().unwrap().push(behind);
    fs::remove_file(old).unwrap();
    put(
        dir.path(),
        "planes/main/layers/1/0_0.jsonc",
        &chunk.to_string(),
    );
    catalog_text["view"]["layer"] = json!(1);
    put(dir.path(), "preview.jsonc", &catalog_text.to_string());
    let world = tilewright_source::load(dir.path()).unwrap();
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let p = prepare(
        &world,
        &catalog,
        &cache,
        &catalog.default_view(&world, 128, 96, 4),
        limits,
    )
    .unwrap();
    assert_eq!(
        p.pick(4, 40, 20, false).unwrap(),
        Some(SelectionKey::Object {
            uid: "marker_1".into()
        })
    );
    // Layer 1 sits eight pixels above layer 0 and z adds four pixels for
    // this standing object. The reference ground mask uses the same height.
    assert_eq!(
        p.pick(4, 80, 25, true).unwrap(),
        Some(SelectionKey::Cell {
            plane: "main".into(),
            layer: 1,
            grid: "floor".into(),
            x: 1,
            y: 0
        })
    );
    assert_eq!(p.pick(4, 80, 60, true).unwrap(), None);
    let object_id = p
        .picks
        .iter()
        .find(|(_, key)| {
            **key
                == SelectionKey::Object {
                    uid: "marker_1".into(),
                }
        })
        .unwrap()
        .0;
    let object_quad = p
        .scene
        .quads()
        .iter()
        .find(|quad| quad.semantic_id == *object_id)
        .unwrap();
    assert_eq!(object_quad.positions[0][1].to_bits(), 20.0_f32.to_bits());
}

#[test]
fn unsupported_visible_objects_are_explicit_errors() {
    let (dir, root, _, catalog) = fixture(false, false);
    let path = dir.path().join("planes/main/layers/0/0_0.jsonc");
    let original: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for missing in ["uid", "layer"] {
        let mut chunk = original.clone();
        chunk["objects"][0].as_object_mut().unwrap().remove(missing);
        fs::write(&path, chunk.to_string()).unwrap();
        let world = tilewright_source::load(dir.path()).unwrap();
        let mut c = catalog.clone();
        c["editing"]["movable_uids"] = json!([]);
        put(dir.path(), "preview.jsonc", &c.to_string());
        let limits = PreviewLimits::default();
        let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
        let error = prepare(
            &world,
            &catalog,
            &cache,
            &catalog.default_view(&world, 128, 96, 1),
            limits,
        )
        .err()
        .unwrap();
        assert!(error.0.contains(if missing == "uid" {
            "UID-less"
        } else {
            "missing render-layer"
        }));
    }
}

#[test]
fn isometric_reference_diamonds_pick_centers_and_leave_corners_empty() {
    let (_dir, root, world, _) = fixture(true, true);
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let p = prepare(
        &world,
        &catalog,
        &cache,
        &catalog.default_view(&world, 128, 96, 5),
        limits,
    )
    .unwrap();
    assert_eq!(
        p.pick(5, 52, 44, true).unwrap(),
        Some(SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: -1,
            y: 0
        })
    );
    assert_eq!(
        p.pick(5, 72, 52, true).unwrap(),
        Some(SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 0,
            y: 0
        })
    );
    assert_eq!(p.pick(5, 40, 36, true).unwrap(), None);
    assert_eq!(p.pick(5, 87, 44, true).unwrap(), None);
}

#[test]
fn coincident_object_source_order_survives_sorted_semantic_ids() {
    let (dir, root, _, mut catalog) = fixture(false, false);
    let path = dir.path().join("planes/main/layers/0/0_0.jsonc");
    let mut chunk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    chunk["objects"][0]["uid"] = json!("z_first");
    chunk["objects"][0]["layer"] = json!("floor");
    let mut last = chunk["objects"][0].clone();
    last["uid"] = json!("a_last");
    chunk["objects"].as_array_mut().unwrap().push(last);
    fs::write(path, chunk.to_string()).unwrap();
    catalog["editing"]["movable_uids"] = json!([]);
    put(dir.path(), "preview.jsonc", &catalog.to_string());
    let world = tilewright_source::load(dir.path()).unwrap();
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let p = prepare(
        &world,
        &catalog,
        &cache,
        &catalog.default_view(&world, 128, 96, 1),
        limits,
    )
    .unwrap();
    // Alphabetical identity allocation gives a_last the smaller ID, while
    // source ordering still lets the later coincident object cover z_first.
    assert_eq!(
        p.picks[&tilewright_scene::SemanticId(1)],
        SelectionKey::Object {
            uid: "a_last".into()
        }
    );
    assert_eq!(
        p.pick(1, 40, 32, false).unwrap(),
        Some(SelectionKey::Object {
            uid: "a_last".into()
        })
    );
}

#[test]
fn a_retained_gesture_mask_matches_every_single_pick_and_only_its_frame() {
    let (_dir, root, world, _) = fixture(true, true);
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let p = prepare(
        &world,
        &catalog,
        &cache,
        &catalog.default_view(&world, 128, 96, 5),
        limits,
    )
    .unwrap();
    for terrain in [false, true] {
        let mask = p.mask(5, terrain).unwrap();
        assert_eq!(mask.generation(), 5);
        assert_eq!(mask.size(), [128, 96]);
        for (x, y) in [(52, 44), (72, 52), (40, 36), (87, 44), (0, 0), (127, 95)] {
            assert_eq!(
                mask.pick(x, y).unwrap(),
                p.pick(5, x, y, terrain).unwrap(),
                "{x},{y}"
            );
        }
        assert!(mask.pick(128, 0).is_err());
        assert!(mask.pick(0, 96).is_err());
    }
    assert!(p.mask(4, true).is_err());
    assert!(p.mask(0, true).is_err());
}

#[test]
fn optional_object_grants_parse_strictly_and_their_absence_changes_nothing() {
    let (dir, root, _, original) = fixture(false, false);
    put(
        dir.path(),
        "profile/schema/object.jsonc",
        r#"{"format":"tilewright.schema/1","fields":{"label":{"type":"string","max_length":8},"note":{"type":"string","max_length":8}}}"#,
    );
    let profile_path = dir.path().join("profile/profile.jsonc");
    let mut profile: Value = serde_json::from_slice(&fs::read(&profile_path).unwrap()).unwrap();
    profile["object_fields"] = json!("schema/object.jsonc");
    put(dir.path(), "profile/profile.jsonc", &profile.to_string());
    let world = tilewright_source::load(dir.path()).unwrap();
    let limits = PreviewLimits::default();

    // An existing producer's catalog, without the key, grants no deletion.
    let (absent, _) = loader::load(&root, &world, limits).unwrap();
    let editing = absent.editing();
    assert!(editing.objects.is_empty());
    assert!(!absent.can_delete(&world, "marker_1"));
    assert!(absent.can_move(&world, "marker_1"));
    assert!(!absent.can_move(&world, "unknown_uid"));
    assert!(!absent.can_edit_field(&world, "marker_1", "label"));
    assert!(absent.editable_fields(&world, "marker_1").is_empty());

    let mut granted = original.clone();
    granted["editing"]["objects"] = json!([{"proto": "marker", "layer": "item", "fields": ["label"]}, {"proto": "grass", "layer": "floor"}]);
    put(dir.path(), "preview.jsonc", &granted.to_string());
    let (catalog, _) = loader::load(&root, &world, limits).unwrap();
    let editing = catalog.editing();
    assert_eq!(editing.movable_uids, absent.editing().movable_uids);
    assert_eq!(editing.terrain, absent.editing().terrain);
    assert_eq!(editing.fields, absent.editing().fields);
    assert_eq!(
        editing.objects["marker"],
        ObjectGrant {
            layer: "item".into(),
            fields: ["label".to_owned()].into(),
            defaults: Vec::new(),
            portal: false,
        }
    );
    assert!(
        !catalog.can_edit_portal(&world, "marker_1"),
        "no portal member"
    );
    assert!(editing.objects["grass"].fields.is_empty());
    assert!(catalog.in_active_view(&world, "marker_1"));
    assert!(catalog.can_delete(&world, "marker_1"));
    assert!(catalog.can_edit_field(&world, "marker_1", "label"));
    assert!(!catalog.can_edit_field(&world, "marker_1", "note"));
    assert_eq!(catalog.editable_fields(&world, "marker_1"), ["label"]);
    assert!(!catalog.can_delete(&world, "unknown_uid"));
    granted["editing"]["objects"] = json!([]);
    put(dir.path(), "preview.jsonc", &granted.to_string());
    assert!(
        loader::load(&root, &world, limits)
            .unwrap()
            .0
            .editing()
            .objects
            .is_empty()
    );

    for (case, objects) in [
        json!({}),
        json!([{"proto": "marker"}]),
        json!([{"layer": "item"}]),
        json!([{"proto": "marker", "layer": "item", "extra": true}]),
        json!([{"proto": "unmapped", "layer": "item"}]),
        json!([{"proto": "", "layer": "item"}]),
        json!([{"proto": "marker", "layer": "sky"}]),
        json!([{"proto": "marker", "layer": 1}]),
        json!([{"proto": "marker", "layer": "item", "fields": "label"}]),
        json!([{"proto": "marker", "layer": "item", "fields": ["unknown"]}]),
        json!([{"proto": "marker", "layer": "item", "fields": ["label", "label"]}]),
        json!([{"proto": "marker", "layer": "item", "fields": [1]}]),
        json!([{"proto": "marker", "layer": "item"}, {"proto": "marker", "layer": "floor"}]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = original.clone();
        c["editing"]["objects"] = objects;
        put(dir.path(), "preview.jsonc", &c.to_string());
        assert!(loader::load(&root, &world, limits).is_err(), "case {case}");
    }
    // Other unknown editing keys stay refused.
    let mut c = original.clone();
    c["editing"]["placement"] = json!([]);
    put(dir.path(), "preview.jsonc", &c.to_string());
    assert!(loader::load(&root, &world, limits).is_err());
}

#[test]
fn the_optional_zone_grant_is_two_strict_flags_and_its_absence_changes_nothing() {
    let (dir, root, world, original) = fixture(false, false);
    let limits = PreviewLimits::default();
    let (absent, _) = loader::load(&root, &world, limits).unwrap();
    assert_eq!(absent.editing().zones, ZoneGrant::default());
    assert!(!absent.editing().zones.paint && !absent.editing().zones.manage);

    for (flags, expected) in [
        (
            json!({"paint": true, "manage": false}),
            ZoneGrant {
                paint: true,
                manage: false,
            },
        ),
        (
            json!({"paint": false, "manage": true}),
            ZoneGrant {
                paint: false,
                manage: true,
            },
        ),
    ] {
        let mut granted = original.clone();
        granted["editing"]["zones"] = flags;
        put(dir.path(), "preview.jsonc", &granted.to_string());
        let (catalog, _) = loader::load(&root, &world, limits).unwrap();
        assert_eq!(catalog.editing().zones, expected);
        // Every other capability is exactly what the catalog without the
        // member grants.
        assert_eq!(catalog.editing().terrain, absent.editing().terrain);
        assert_eq!(
            catalog.editing().movable_uids,
            absent.editing().movable_uids
        );
        assert_eq!(catalog.editing().objects, absent.editing().objects);
    }

    // A capability flag, never a list of zone ids; closed and strict.
    for (case, zones) in [
        json!(true),
        json!([]),
        json!(["meadow"]),
        json!({}),
        json!({"paint": true}),
        json!({"manage": true}),
        json!({"paint": "yes", "manage": false}),
        json!({"paint": 1, "manage": false}),
        json!({"paint": true, "manage": null}),
        json!({"paint": true, "manage": false, "zones": ["meadow"]}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = original.clone();
        c["editing"]["zones"] = zones;
        put(dir.path(), "preview.jsonc", &c.to_string());
        assert!(loader::load(&root, &world, limits).is_err(), "case {case}");
    }
}

#[test]
fn the_optional_anchor_grant_is_one_strict_flag_and_its_absence_changes_nothing() {
    let (dir, root, world, original) = fixture(false, false);
    let limits = PreviewLimits::default();
    let (absent, _) = loader::load(&root, &world, limits).unwrap();
    assert_eq!(absent.editing().anchors, AnchorGrant::default());
    assert!(!absent.editing().anchors.edit);

    for edit in [true, false] {
        let mut granted = original.clone();
        granted["editing"]["anchors"] = json!({"edit": edit});
        put(dir.path(), "preview.jsonc", &granted.to_string());
        let (catalog, _) = loader::load(&root, &world, limits).unwrap();
        assert_eq!(catalog.editing().anchors, AnchorGrant { edit });
        // Every other capability is exactly what the catalog without the
        // member grants.
        assert_eq!(catalog.editing().zones, absent.editing().zones);
        assert_eq!(catalog.editing().terrain, absent.editing().terrain);
        assert_eq!(
            catalog.editing().movable_uids,
            absent.editing().movable_uids
        );
        assert_eq!(catalog.editing().objects, absent.editing().objects);
    }

    // A capability flag, never a list of anchor ids; closed and strict.
    for (case, anchors) in [
        json!(true),
        json!([]),
        json!(["arrival"]),
        json!({}),
        json!({"edit": "yes"}),
        json!({"edit": 1}),
        json!({"edit": null}),
        json!({"edit": true, "anchors": ["arrival"]}),
        json!({"create": true}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = original.clone();
        c["editing"]["anchors"] = anchors;
        put(dir.path(), "preview.jsonc", &c.to_string());
        assert!(loader::load(&root, &world, limits).is_err(), "case {case}");
    }
}

/// Give the preview fixture's profile an object field schema: an optional
/// short `label`, an optional `count` from 0 to 9, a required `kind` of a
/// fixed set, and a structured `settings` object.
fn with_object_fields(dir: &Path, required_kind: bool) -> World {
    put(
        dir,
        "profile/schema/object.jsonc",
        &json!({"format": "tilewright.schema/1", "fields": {
            "label": {"type": "string", "max_length": 8},
            "count": {"type": "integer", "min": 0, "max": 9},
            "kind": {"type": "string", "values": ["plain", "fancy"], "required": required_kind},
            "settings": {"type": "object", "fields": {"active": {"type": "boolean", "required": true}}},
            "note": {"type": "json"}
        }})
        .to_string(),
    );
    let profile_path = dir.join("profile/profile.jsonc");
    let mut profile: Value = serde_json::from_slice(&fs::read(&profile_path).unwrap()).unwrap();
    profile["object_fields"] = json!("schema/object.jsonc");
    put(dir, "profile/profile.jsonc", &profile.to_string());
    tilewright_source::load(dir).unwrap()
}

#[test]
fn object_defaults_parse_strictly_and_their_absence_changes_nothing() {
    let (dir, root, _, original) = fixture(false, false);
    let world = with_object_fields(dir.path(), false);
    let limits = PreviewLimits::default();
    let load = |objects: Value| {
        let mut catalog = original.clone();
        catalog["editing"]["objects"] = objects;
        put(dir.path(), "preview.jsonc", &catalog.to_string());
        loader::load(&root, &world, limits)
    };

    // An entry written for deletion alone loads unchanged, with no defaults.
    let (catalog, _) =
        load(json!([{"proto": "marker", "layer": "item", "fields": ["label"]}])).unwrap();
    assert!(catalog.editing().objects["marker"].defaults.is_empty());
    let (catalog, _) = load(json!([{"proto": "marker", "layer": "item", "defaults": {}}])).unwrap();
    assert!(catalog.editing().objects["marker"].defaults.is_empty());

    // Defaults keep catalog order (written out of sorted order here) and
    // canonical JSON; `fields` keeps its meaning as editable field names.
    let mut text = original.clone();
    text["editing"]["objects"] =
        json!([{"proto": "marker", "layer": "item", "fields": ["label"], "defaults": "DEFAULTS"}]);
    let text = text.to_string().replace(
        r#""DEFAULTS""#,
        r#"{"settings": {"active": true}, "label": "New", "kind": "plain", "count": 3}"#,
    );
    put(dir.path(), "preview.jsonc", &text);
    let (catalog, _) = loader::load(&root, &world, limits).unwrap();
    let grant = &catalog.editing().objects["marker"];
    assert_eq!(grant.fields, ["label".to_owned()].into());
    assert_eq!(
        grant.defaults,
        [
            ("settings".to_owned(), r#"{"active":true}"#.to_owned()),
            ("label".to_owned(), r#""New""#.to_owned()),
            ("kind".to_owned(), r#""plain""#.to_owned()),
            ("count".to_owned(), "3".to_owned()),
        ]
    );

    for (case, defaults) in [
        json!([]),
        json!("label"),
        json!({"unknown": 1}),
        json!({"label": 1}),
        json!({"label": "far too long"}),
        json!({"count": 10}),
        json!({"count": -1}),
        json!({"count": 1.5}),
        json!({"kind": "other"}),
        json!({"settings": "on"}),
        // Object member names are refused only as unknown fields: this
        // profile declares none of them.
        json!({"at": [0, 0]}),
        json!({"uid": "o.fixed"}),
        json!({"proto": "grass"}),
        json!({"layer": "floor"}),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            load(json!([{"proto": "marker", "layer": "item", "defaults": defaults}])).is_err(),
            "case {case}"
        );
    }
    // A duplicate member is refused by the strict JSONC reader itself.
    let mut text = original.clone();
    text["editing"]["objects"] =
        json!([{"proto": "marker", "layer": "item", "defaults": {"label": "a"}}]);
    let text = text
        .to_string()
        .replace(r#"{"label":"a"}"#, r#"{"label":"a","label":"b"}"#);
    put(dir.path(), "preview.jsonc", &text);
    assert!(loader::load(&root, &world, limits).is_err());
}

/// The same prototype grants, one tile at a time around the view edges and
/// in another plane at in-bounds x/y.
#[test]
fn prototype_grants_stop_at_the_view_plane_and_its_upper_bounds() {
    let (dir, root, _, mut catalog) = fixture(false, false);
    put(
        dir.path(),
        "world.jsonc",
        r#"{"format":"tilewright.world/1","profile":"profile/profile.jsonc","planes":["main","other"]}"#,
    );
    put(
        dir.path(),
        "planes/other/plane.jsonc",
        r#"{"format":"tilewright.plane/1","id":"other","kind":"shared","chunk_size":32}"#,
    );
    let object = |uid: &str, x: i64, y: i64| json!({"uid": uid, "at": [x, y], "proto": "marker", "layer": "item"});
    put(
        dir.path(),
        "planes/other/layers/0/0_0.jsonc",
        &json!({"format": "tilewright.chunk/1", "plane": "other", "layer": 0, "chunk": [0, 0],
            "objects": [object("elsewhere", 1, 1)]})
        .to_string(),
    );
    put(
        dir.path(),
        "planes/main/layers/0/0_0.jsonc",
        &json!({"format": "tilewright.chunk/1", "plane": "main", "layer": 0, "chunk": [0, 0],
            "objects": [object("marker_1", 0, 0), object("last_x", 2, 1), object("last_y", 1, 2),
                object("past_x", 3, 1), object("past_y", 1, 3)]})
        .to_string(),
    );
    let world = with_object_fields(dir.path(), false);
    // View [0, 0] to [2, 2] inclusive: width and height 3.
    catalog["view"]["bounds"] = json!([0, 0, 3, 3]);
    catalog["editing"]["objects"] =
        json!([{"proto": "marker", "layer": "item", "fields": ["label"]}]);
    put(dir.path(), "preview.jsonc", &catalog.to_string());
    let (catalog, _) = loader::load(&root, &world, PreviewLimits::default()).unwrap();

    for object in ["marker_1", "last_x", "last_y"] {
        assert!(catalog.in_active_view(&world, object), "{object}");
        assert!(catalog.can_delete(&world, object), "{object}");
        assert!(catalog.can_edit_field(&world, object, "label"), "{object}");
    }
    // Another plane at in-bounds x/y, and one tile past the upper x and y
    // bounds: no delete, no field edit, no move.
    for object in ["elsewhere", "past_x", "past_y"] {
        assert!(!catalog.in_active_view(&world, object), "{object}");
        assert!(!catalog.can_delete(&world, object), "{object}");
        assert!(!catalog.can_edit_field(&world, object, "label"), "{object}");
        assert!(!catalog.can_move(&world, object), "{object}");
    }
    // Placement targets use the same scope.
    assert!(catalog.tile_in_active_view("main", 0, 2, 2));
    assert!(catalog.tile_in_active_view("main", 0, 0, 0));
    for (plane, layer, x, y) in [
        ("other", 0, 1, 1),
        ("main", 1, 1, 1),
        ("main", 0, 3, 2),
        ("main", 0, 2, 3),
        ("main", 0, -1, 0),
        ("main", 0, 0, -1),
    ] {
        assert!(
            !catalog.tile_in_active_view(plane, layer, x, y),
            "{plane} {layer} {x} {y}"
        );
    }
}

#[test]
fn object_defaults_values_share_one_64_kib_budget_per_entry() {
    let (dir, root, _, original) = fixture(false, false);
    let world = with_object_fields(dir.path(), false);
    let limits = PreviewLimits::default();
    // The budget counts the canonical bytes of the values, not the names.
    let load = |note: usize, label: &str| {
        let mut catalog = original.clone();
        catalog["editing"]["objects"] = json!([{"proto": "marker", "layer": "item",
            "defaults": {"label": label, "note": "n".repeat(note)}}]);
        put(dir.path(), "preview.jsonc", &catalog.to_string());
        loader::load(&root, &world, limits)
    };
    // `"ab"` is 4 bytes; the note string is its length plus 2 quotes.
    let fits = 65536 - 4 - 2;
    let (catalog, _) = load(fits, "ab").unwrap();
    let total: usize = catalog.editing().objects["marker"]
        .defaults
        .iter()
        .map(|(_, value)| value.len())
        .sum();
    assert_eq!(total, 65536);
    assert!(load(fits + 1, "ab").is_err());
    assert!(load(fits, "abc").is_err());
}

#[test]
fn the_optional_portal_member_is_a_strict_flag_and_its_absence_changes_nothing() {
    let (dir, root, world, original) = fixture(false, false);
    let limits = PreviewLimits::default();
    let load = |objects: Value| {
        let mut catalog = original.clone();
        catalog["editing"]["objects"] = objects;
        put(dir.path(), "preview.jsonc", &catalog.to_string());
        loader::load(&root, &world, limits)
    };
    // Without the member, and with `false`, the entry grants what it did.
    for objects in [
        json!([{"proto": "marker", "layer": "item"}]),
        json!([{"proto": "marker", "layer": "item", "portal": false}]),
    ] {
        let (catalog, _) = load(objects).unwrap();
        assert!(!catalog.editing().objects["marker"].portal);
        assert!(catalog.can_delete(&world, "marker_1"));
        assert!(!catalog.can_edit_portal(&world, "marker_1"));
    }
    let (catalog, _) = load(json!([{"proto": "marker", "layer": "item", "portal": true}])).unwrap();
    assert!(catalog.editing().objects["marker"].portal);
    assert!(catalog.can_edit_portal(&world, "marker_1"));
    assert!(!catalog.can_edit_portal(&world, "unknown_uid"));
    for objects in [
        json!([{"proto": "marker", "layer": "item", "portal": 1}]),
        json!([{"proto": "marker", "layer": "item", "portal": "true"}]),
        json!([{"proto": "marker", "layer": "item", "portal": null}]),
        json!([{"proto": "marker", "layer": "item", "portal": {"edit": true}}]),
        json!([{"proto": "marker", "layer": "item", "portals": true}]),
    ] {
        assert!(load(objects.clone()).is_err(), "{objects}");
    }
}

/// Loads `catalog` as the fixture's `preview.jsonc`: the loaded catalog, or
/// the loader's message.
fn load_catalog(
    dir: &Path,
    root: &SourceRoot,
    world: &World,
    catalog: &Value,
) -> Result<
    (
        tilewright_editor_preview::PreviewCatalog,
        tilewright_editor_preview::ReadyResources,
    ),
    String,
> {
    put(dir, "preview.jsonc", &catalog.to_string());
    loader::load(root, world, PreviewLimits::default()).map_err(|error| error.0)
}

#[test]
fn format_2_with_mit_resources_loads_and_draws_exactly_as_format_1() {
    let (dir, root, world, original) = fixture(false, false);
    let limits = PreviewLimits::default();
    let (one, one_cache) = load_catalog(dir.path(), &root, &world, &original).unwrap();
    let mut two = original.clone();
    two["format"] = json!("tilewright.editor-preview/2");
    let (two, two_cache) = load_catalog(dir.path(), &root, &world, &two).unwrap();
    assert_eq!(one.format(), tilewright_editor_preview::FORMAT_1);
    assert_eq!(two.format(), tilewright_editor_preview::FORMAT_2);
    assert_eq!(
        tilewright_editor_preview::FORMAT_1,
        "tilewright.editor-preview/1"
    );
    assert_eq!(
        tilewright_editor_preview::FORMAT_2,
        "tilewright.editor-preview/2"
    );
    for catalog in [&one, &two] {
        assert_eq!(catalog.project_art_resources(), 0);
        assert!(!catalog.contains_project_art());
    }
    // The catalog text differs, so its revision does; nothing else does.
    assert_ne!(one.revision(), two.revision());
    let draw = |catalog: &tilewright_editor_preview::PreviewCatalog, cache| {
        let view = catalog.default_view(&world, 128, 96, 3);
        let prepared = prepare(&world, catalog, cache, &view, limits).unwrap();
        assert_eq!(prepared.project_art_resources, 0);
        (prepared.reference_frame().unwrap(), prepared.picks.clone())
    };
    assert_eq!(draw(&one, &one_cache), draw(&two, &two_cache));
}

#[test]
fn format_2_counts_project_resources_in_mixed_catalogs() {
    let (dir, root, world, original) = fixture(false, false);
    let limits = PreviewLimits::default();
    let mut catalog = original.clone();
    catalog["format"] = json!("tilewright.editor-preview/2");
    catalog["resources"][1]["license"] = json!("project");
    let (mixed, cache) = load_catalog(dir.path(), &root, &world, &catalog).unwrap();
    assert_eq!(mixed.project_art_resources(), 1);
    assert!(mixed.contains_project_art());
    let view = mixed.default_view(&world, 128, 96, 1);
    let prepared = prepare(&world, &mixed, &cache, &view, limits).unwrap();
    assert_eq!(prepared.project_art_resources, 1);
    catalog["resources"][0]["license"] = json!("project");
    let (all, _) = load_catalog(dir.path(), &root, &world, &catalog).unwrap();
    assert_eq!(all.project_art_resources(), 2);
    // A project resource that no prototype draws still counts: the flag is
    // about what the catalog loads, not what a frame shows.
    catalog["resources"][0]["license"] = json!("MIT");
    let mut unused = catalog["resources"][1].clone();
    unused["id"] = json!("spare");
    unused["license"] = json!("project");
    let bytes = atx(4, 4, [1, 2, 3, 255]);
    fs::write(dir.path().join("preview-assets/spare.atx1"), &bytes).unwrap();
    unused["path"] = json!("preview-assets/spare.atx1");
    unused["sha256"] = json!(digest(&bytes));
    unused["width"] = json!(4);
    unused["height"] = json!(4);
    catalog["resources"][1]["license"] = json!("MIT");
    catalog["resources"].as_array_mut().unwrap().push(unused);
    let (spare, cache) = load_catalog(dir.path(), &root, &world, &catalog).unwrap();
    assert_eq!(spare.resource_count(), 3);
    assert_eq!(spare.project_art_resources(), 1);
    let prepared = prepare(&world, &spare, &cache, &view, limits).unwrap();
    assert_eq!(prepared.project_art_resources, 1);
}

#[test]
fn the_project_license_is_refused_in_format_1_and_every_other_value_in_both() {
    let (dir, root, world, original) = fixture(false, false);
    for (format, license, expected) in [
        (
            "tilewright.editor-preview/1",
            json!("project"),
            "resource license must be MIT",
        ),
        (
            "tilewright.editor-preview/1",
            json!("GPL-2.0"),
            "resource license must be MIT",
        ),
        (
            "tilewright.editor-preview/1",
            json!("mit"),
            "resource license must be MIT",
        ),
        (
            "tilewright.editor-preview/2",
            json!("Project"),
            "resource license must be MIT or project",
        ),
        (
            "tilewright.editor-preview/2",
            json!("PROJECT"),
            "resource license must be MIT or project",
        ),
        (
            "tilewright.editor-preview/2",
            json!("project "),
            "resource license must be MIT or project",
        ),
        (
            "tilewright.editor-preview/2",
            json!("mit"),
            "resource license must be MIT or project",
        ),
        (
            "tilewright.editor-preview/2",
            json!("GPL-2.0"),
            "resource license must be MIT or project",
        ),
        (
            "tilewright.editor-preview/2",
            json!(""),
            "resource license must be MIT or project",
        ),
        (
            "tilewright.editor-preview/2",
            json!(true),
            "resource license must be MIT or project",
        ),
        (
            "tilewright.editor-preview/2",
            json!(["project"]),
            "resource license must be MIT or project",
        ),
    ] {
        let mut catalog = original.clone();
        catalog["format"] = json!(format);
        catalog["resources"][1]["license"] = license.clone();
        assert_eq!(
            load_catalog(dir.path(), &root, &world, &catalog)
                .err()
                .as_deref(),
            Some(expected),
            "{format} {license}"
        );
    }
    for format in [
        "tilewright.editor-preview/3",
        "tilewright.editor-preview/0",
        "tilewright.editor-preview/2 ",
        "tilewright.editor-preview",
    ] {
        let mut catalog = original.clone();
        catalog["format"] = json!(format);
        assert_eq!(
            load_catalog(dir.path(), &root, &world, &catalog)
                .err()
                .as_deref(),
            Some("unsupported preview format"),
            "{format}"
        );
    }
    // Format 2 changes nothing else: its keys are format 1's, still closed.
    let mut catalog = original.clone();
    catalog["format"] = json!("tilewright.editor-preview/2");
    catalog["resources"][0]["license"] = json!("project");
    catalog["resources"][0]["origin"] = json!("project");
    assert!(load_catalog(dir.path(), &root, &world, &catalog).is_err());
    let mut catalog = original;
    catalog["format"] = json!("tilewright.editor-preview/2");
    catalog["resources"][0]["license"] = json!("project");
    catalog["resources"][0]
        .as_object_mut()
        .unwrap()
        .remove("notice");
    assert!(load_catalog(dir.path(), &root, &world, &catalog).is_err());
}

#[test]
fn the_file_limit_counts_the_header_so_2048_by_2048_is_refused() {
    // docs/OFFLINE-PROTOTYPE.md (Project art) states these numbers.
    let (dir, root, world, original) = fixture(false, false);
    let limit = PreviewLimits::default().maximum_resource_bytes;
    assert_eq!(limit, 16 * 1024 * 1024);
    assert_eq!((limit - 12) / 4, 4_194_301);
    for (height, fits) in [(2047, true), (2048, false)] {
        let bytes = atx(2048, height, [1, 2, 3, 255]);
        assert_eq!(bytes.len() <= limit, fits);
        fs::write(dir.path().join("preview-assets/grass.atx1"), &bytes).unwrap();
        let mut catalog = original.clone();
        catalog["resources"][0]["sha256"] = json!(digest(&bytes));
        catalog["resources"][0]["width"] = json!(2048);
        catalog["resources"][0]["height"] = json!(height);
        assert_eq!(
            load_catalog(dir.path(), &root, &world, &catalog).is_ok(),
            fits,
            "{height}"
        );
    }
    // Width and height are at least 1.
    let mut catalog = original;
    catalog["resources"][0]["width"] = json!(0);
    assert!(load_catalog(dir.path(), &root, &world, &catalog).is_err());
}

#[test]
#[allow(clippy::too_many_lines)]
fn optional_palettes_parse_strictly_in_both_formats_and_their_absence_changes_nothing() {
    let (dir, root, world, mut original) = fixture(false, false);
    original["editing"]["terrain"] = json!([{"grid": "floor", "values": ["grass", "marker"]}]);
    let (absent, _) = load_catalog(dir.path(), &root, &world, &original).unwrap();
    assert!(absent.editing().palettes.is_empty());
    let entry = |value: &str, weight: Value| json!({"value": value, "weight": weight});
    let palette =
        |name: &str, entries: Value| json!({"name": name, "grid": "floor", "entries": entries});
    for format in ["tilewright.editor-preview/1", "tilewright.editor-preview/2"] {
        let mut granted = original.clone();
        granted["format"] = json!(format);
        granted["editing"]["palettes"] = json!([
            palette(
                "meadow",
                json!([entry("marker", json!(1)), entry("grass", json!(3))])
            ),
            palette("bare", json!([entry("grass", json!(10_000))])),
        ]);
        let (catalog, _) = load_catalog(dir.path(), &root, &world, &granted).unwrap();
        let palettes = &catalog.editing().palettes;
        assert_eq!(palettes.keys().collect::<Vec<_>>(), ["bare", "meadow"]);
        let meadow = Palette {
            grid: "floor".into(),
            entries: [("grass".to_owned(), 3), ("marker".to_owned(), 1)].into(),
        };
        assert_eq!(palettes["meadow"], meadow);
        assert_eq!(meadow.total_weight(), 4);
        // Every other capability is exactly what the catalog without the
        // member grants.
        assert_eq!(catalog.editing().terrain, absent.editing().terrain);
        assert_eq!(catalog.editing().objects, absent.editing().objects);
        assert_eq!(catalog.editing().zones, absent.editing().zones);
    }
    // An empty list is allowed and names no palette.
    let mut empty = original.clone();
    empty["editing"]["palettes"] = json!([]);
    let (catalog, _) = load_catalog(dir.path(), &root, &world, &empty).unwrap();
    assert!(catalog.editing().palettes.is_empty());

    let good = || json!([entry("grass", json!(1))]);
    let many = |count: usize| {
        Value::Array(
            (0..count)
                .map(|index| palette(&format!("p{index}"), good()))
                .collect(),
        )
    };
    let entries = |count: usize| {
        let mut list = vec![entry("grass", json!(1))];
        list.extend((1..count).map(|_| entry("marker", json!(1))));
        Value::Array(list)
    };
    for (case, (palettes, expected)) in [
        (json!({}), "expected array"),
        (
            json!([{"name": "meadow", "grid": "floor"}]),
            "unknown or missing",
        ),
        (
            json!([{"name": "meadow", "grid": "floor", "entries": good(), "seed": 1}]),
            "unknown or missing",
        ),
        (json!([palette("", good())]), "bounded nonempty"),
        (json!([palette("Meadow", good())]), "invalid identifier"),
        (json!([palette(&"m".repeat(65), good())]), "name too long"),
        (
            json!([palette("a", good()), palette("a", good())]),
            "duplicate palette name",
        ),
        (
            json!([{"name": "meadow", "grid": "edge", "entries": good()}]),
            "no terrain capability",
        ),
        (json!([palette("meadow", json!([]))]), "1 to 32 entries"),
        (json!([palette("meadow", entries(33))]), "1 to 32 entries"),
        (
            json!([palette("meadow", json!([entry("nothing", json!(1))]))]),
            "not granted",
        ),
        (
            json!([palette(
                "meadow",
                json!([entry("grass", json!(1)), entry("grass", json!(2))])
            )]),
            "duplicate palette value",
        ),
        (
            json!([palette("meadow", json!([entry("grass", json!(0))]))]),
            "weight",
        ),
        (
            json!([palette("meadow", json!([entry("grass", json!(-1))]))]),
            "weight",
        ),
        (
            json!([palette("meadow", json!([entry("grass", json!(10_001))]))]),
            "weight",
        ),
        (
            json!([palette("meadow", json!([entry("grass", json!(1.5))]))]),
            "weight",
        ),
        (
            json!([palette("meadow", json!([entry("grass", json!(1e30))]))]),
            "weight",
        ),
        (
            json!([palette("meadow", json!([entry("grass", json!("1"))]))]),
            "weight",
        ),
        (
            // The strict reader itself refuses an integer past i64.
            json!([palette("meadow", json!([entry("grass", json!(u64::MAX))]))]),
            "integer_out_of_range",
        ),
        (
            json!([palette("meadow", json!([{"value": "grass"}]))]),
            "unknown or missing",
        ),
        (many(33), "too many palettes"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = original.clone();
        c["editing"]["palettes"] = palettes;
        let Err(error) = load_catalog(dir.path(), &root, &world, &c) else {
            panic!("case {case} loaded");
        };
        assert!(error.contains(expected), "case {case}: {error}");
    }
    // A refusal names the palette (by its place until its name is known
    // to be valid) and the entry's value.
    for (palettes, expected) in [
        (
            json!([palette("a", good()), palette(&"m".repeat(65), good())]),
            "palette 2: palette name too long",
        ),
        (
            json!([
                palette("a", good()),
                palette("meadow", json!([entry("grass", json!(0))]))
            ]),
            "palette meadow value grass: palette weight must be an integer from 1 to 10000",
        ),
        (
            json!([palette(
                "meadow",
                json!([entry("marker", json!(1)), entry("marker", json!(2))])
            )]),
            "palette meadow value marker: duplicate palette value",
        ),
        (
            json!([palette("meadow", json!([entry("nothing", json!(1))]))]),
            "palette meadow value nothing: palette value is not granted on its grid",
        ),
        (
            json!([palette("a", good()), palette("Bad", good())]),
            "palette 2: invalid identifier",
        ),
        (
            json!([palette("a", good()), palette("a", good())]),
            "palette a: duplicate palette name",
        ),
        (
            json!([{"name": "meadow", "grid": "edge", "entries": good()}]),
            "palette meadow: palette grid has no terrain capability",
        ),
    ] {
        let mut c = original.clone();
        c["editing"]["palettes"] = palettes;
        let Err(error) = load_catalog(dir.path(), &root, &world, &c) else {
            panic!("loaded: {expected}");
        };
        assert_eq!(error, expected);
    }
    // Exactly the bounds load.
    let mut c = original.clone();
    let mut largest = entries(1);
    largest[0]["weight"] = json!(10_000);
    c["editing"]["palettes"] = many(32);
    c["editing"]["palettes"][0] = palette(&"m".repeat(64), largest);
    let (catalog, _) = load_catalog(dir.path(), &root, &world, &c).unwrap();
    assert_eq!(catalog.editing().palettes.len(), 32);
    // A value granted on another grid only is not enough: the grant is per
    // grid. (Only `floor` exists in this profile, so a palette on a grid
    // without a terrain grant is the case above.)
    let mut c = original;
    c["editing"]["terrain"] = json!([{"grid": "floor", "values": ["marker"]}]);
    c["editing"]["palettes"] = json!([palette("meadow", good())]);
    assert!(
        load_catalog(dir.path(), &root, &world, &c)
            .err()
            .is_some_and(|error| error.contains("not granted"))
    );
}

#[test]
fn an_optional_height_range_parses_strictly_in_both_formats_within_the_hard_bound() {
    let (dir, root, world, original) = fixture(false, false);
    let (absent, _) = load_catalog(dir.path(), &root, &world, &original).unwrap();
    assert_eq!(absent.editing().heights, None);
    assert_eq!(MAXIMUM_HEIGHT, 1024);
    for format in ["tilewright.editor-preview/1", "tilewright.editor-preview/2"] {
        for (min, max) in [
            (-64, 64),
            (-1024, 1024),
            (0, 1),
            (-1024, -1023),
            (1023, 1024),
            (3, 9),
        ] {
            let mut granted = original.clone();
            granted["format"] = json!(format);
            granted["editing"]["heights"] = json!({"min": min, "max": max});
            let (catalog, _) = load_catalog(dir.path(), &root, &world, &granted).unwrap();
            let grant = catalog.editing().heights.unwrap();
            assert_eq!(grant, HeightGrant { min, max });
            assert!(grant.contains(min) && grant.contains(max));
            assert!(!grant.contains(min - 1) && !grant.contains(max + 1));
            // Every other capability is what the catalog without it grants.
            let mut without = catalog.editing().clone();
            without.heights = None;
            assert_eq!(&without, absent.editing());
        }
    }
    for (case, (heights, expected)) in [
        (json!(null), "expected object"),
        (json!([-1, 1]), "expected object"),
        (json!({"min": 0}), "unknown or missing"),
        (json!({"min": 0, "max": 1, "step": 1}), "unknown or missing"),
        (
            json!({"min": -1025, "max": 0}),
            "heights min must be an integer from -1024 to 1024",
        ),
        (
            json!({"min": 0, "max": 1025}),
            "heights max must be an integer from -1024 to 1024",
        ),
        (
            json!({"min": 0, "max": i64::from(i32::MAX) + 1}),
            "heights max must be an integer from -1024 to 1024",
        ),
        (
            json!({"min": 0.0, "max": 1}),
            "heights min must be an integer from -1024 to 1024",
        ),
        (
            json!({"min": 0, "max": 1.5}),
            "heights max must be an integer from -1024 to 1024",
        ),
        (
            json!({"min": "0", "max": 1}),
            "heights min must be an integer from -1024 to 1024",
        ),
        (json!({"min": 2, "max": 1}), "heights min must be below max"),
        (json!({"min": 0, "max": 0}), "heights min must be below max"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = original.clone();
        c["editing"]["heights"] = heights;
        let Err(error) = load_catalog(dir.path(), &root, &world, &c) else {
            panic!("case {case} loaded");
        };
        assert!(error.contains(expected), "case {case}: {error}");
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn optional_stamps_parse_strictly_in_both_formats_and_their_absence_changes_nothing() {
    use tilewright_editor_preview::{
        MAXIMUM_STAMP_MEMBER_OFFSET, MAXIMUM_STAMP_MEMBERS, MAXIMUM_STAMPS, Stamp, StampMember,
    };
    let (dir, root, world, mut original) = fixture(false, false);
    original["editing"]["objects"] =
        json!([{"proto": "marker", "layer": "item"}, {"proto": "grass", "layer": "floor"}]);
    let (absent, _) = load_catalog(dir.path(), &root, &world, &original).unwrap();
    assert!(absent.editing().stamps.is_empty());
    let object = |proto: &str, dx: Value, dy: Value| json!({"proto": proto, "offset": [dx, dy]});
    let stamp = |name: &str, objects: Value| json!({"name": name, "objects": objects});
    let edge = MAXIMUM_STAMP_MEMBER_OFFSET;
    for format in ["tilewright.editor-preview/1", "tilewright.editor-preview/2"] {
        let mut granted = original.clone();
        granted["format"] = json!(format);
        granted["editing"]["stamps"] = json!([
            stamp(
                "post",
                json!([
                    object("marker", json!(0), json!(0)),
                    object("grass", json!(-1), json!(2)),
                    // Repeats and shared tiles are allowed, as in the engine.
                    object("marker", json!(0), json!(0)),
                ])
            ),
            stamp(
                "edges",
                json!([
                    object("marker", json!(edge), json!(-edge)),
                    object("marker", json!(-edge), json!(edge)),
                ])
            ),
        ]);
        let (catalog, _) = load_catalog(dir.path(), &root, &world, &granted).unwrap();
        let stamps = &catalog.editing().stamps;
        // Keyed by name; each keeps its objects in catalog order.
        assert_eq!(stamps.keys().collect::<Vec<_>>(), ["edges", "post"]);
        let member = |proto: &str, offset| StampMember {
            proto: proto.into(),
            offset,
            look: None,
        };
        assert_eq!(
            stamps["post"],
            Stamp {
                objects: vec![
                    member("marker", [0, 0]),
                    member("grass", [-1, 2]),
                    member("marker", [0, 0])
                ]
            }
        );
        assert_eq!(
            stamps["edges"].objects,
            [
                member("marker", [edge, -edge]),
                member("marker", [-edge, edge])
            ]
        );
        // Every other capability is exactly what the catalog without the
        // member grants.
        assert_eq!(catalog.editing().objects, absent.editing().objects);
        assert_eq!(catalog.editing().terrain, absent.editing().terrain);
        assert_eq!(catalog.editing().palettes, absent.editing().palettes);
    }
    // An empty list is allowed and names no stamp.
    let mut empty = original.clone();
    empty["editing"]["stamps"] = json!([]);
    let (catalog, _) = load_catalog(dir.path(), &root, &world, &empty).unwrap();
    assert!(catalog.editing().stamps.is_empty());
    // The most stamps, each with the most objects, load.
    let full = |count: usize| {
        Value::Array(
            (0..count)
                .map(|_| object("marker", json!(1), json!(1)))
                .collect(),
        )
    };
    let many = |count: usize| {
        Value::Array(
            (0..count)
                .map(|index| stamp(&format!("s{index}"), full(MAXIMUM_STAMP_MEMBERS)))
                .collect(),
        )
    };
    let mut largest = original.clone();
    largest["editing"]["stamps"] = many(MAXIMUM_STAMPS);
    let (catalog, _) = load_catalog(dir.path(), &root, &world, &largest).unwrap();
    assert_eq!(catalog.editing().stamps.len(), 32);
    assert!(
        catalog
            .editing()
            .stamps
            .values()
            .all(|s| s.objects.len() == 64)
    );

    let good = || json!([object("marker", json!(0), json!(0))]);
    for (case, (stamps, expected)) in [
        (json!({}), "expected array"),
        (json!([{"name": "post"}]), "stamp 1: unknown or missing"),
        (
            json!([{"name": "post", "objects": good(), "anchor": [0, 0]}]),
            "stamp 1: unknown or missing",
        ),
        (json!([{"objects": good()}]), "stamp 1: unknown or missing"),
        (json!(["post"]), "stamp 1: expected object"),
        (json!([stamp("", good())]), "bounded nonempty"),
        (json!([stamp("Post", good())]), "invalid identifier"),
        (json!([stamp(&"s".repeat(65), good())]), "name too long"),
        (
            json!([stamp("a", good()), stamp("a", good())]),
            "stamp a: duplicate stamp name",
        ),
        (
            json!([stamp("post", json!({}))]),
            "stamp post: expected array",
        ),
        (json!([stamp("post", json!([]))]), "1 to 64 objects"),
        (json!([stamp("post", full(65))]), "1 to 64 objects"),
        (
            json!([stamp("post", json!([{"proto": "marker"}]))]),
            "stamp post object 1: unknown or missing",
        ),
        (
            json!([stamp(
                "post",
                json!([{"proto": "marker", "offset": [0, 0], "layer": "item"}])
            )]),
            "unknown or missing",
        ),
        (
            json!([stamp("post", json!([{"proto": "marker", "at": [0, 0]}]))]),
            "unknown or missing",
        ),
        (
            json!([stamp("post", json!([object("Marker", json!(0), json!(0))]))]),
            "invalid identifier",
        ),
        (
            // A prototype the catalog maps but does not grant for placing.
            json!([stamp(
                "post",
                json!([object("nothing", json!(0), json!(0))])
            )]),
            "stamp post object 1: stamp prototype is not granted by editing.objects",
        ),
        (
            json!([stamp("post", json!([{"proto": "marker", "offset": [0]}]))]),
            "stamp offset",
        ),
        (
            json!([stamp(
                "post",
                json!([{"proto": "marker", "offset": [0, 0, 0]}])
            )]),
            "stamp offset",
        ),
        (
            json!([stamp(
                "post",
                json!([{"proto": "marker", "offset": {"x": 0, "y": 0}}])
            )]),
            "stamp offset",
        ),
        (
            json!([stamp(
                "post",
                json!([object("marker", json!(edge + 1), json!(0))])
            )]),
            "stamp offset",
        ),
        (
            json!([stamp(
                "post",
                json!([object("marker", json!(0), json!(-edge - 1))])
            )]),
            "stamp offset",
        ),
        (
            json!([stamp(
                "post",
                json!([object("marker", json!(1.0), json!(0))])
            )]),
            "stamp offset",
        ),
        (
            json!([stamp(
                "post",
                json!([object("marker", json!(0.5), json!(0))])
            )]),
            "stamp offset",
        ),
        (
            json!([stamp(
                "post",
                json!([object("marker", json!("1"), json!(0))])
            )]),
            "stamp offset",
        ),
        (
            // Integers beyond 2^53 never reach the stamp reader.
            json!([stamp(
                "post",
                json!([object("marker", json!(i64::MIN), json!(0))])
            )]),
            "integer_out_of_range",
        ),
        (
            json!([stamp(
                "post",
                json!([object("marker", json!(1_i64 << 52), json!(0))])
            )]),
            "stamp offset",
        ),
        (
            // The strict reader itself refuses an integer past i64.
            json!([stamp(
                "post",
                json!([object("marker", json!(u64::MAX), json!(0))])
            )]),
            "integer_out_of_range",
        ),
        (many(33), "too many stamps"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = original.clone();
        c["editing"]["stamps"] = stamps;
        let Err(error) = load_catalog(dir.path(), &root, &world, &c) else {
            panic!("case {case} loaded");
        };
        assert!(error.contains(expected), "case {case}: {error}");
    }
    // The second object of a stamp is named by its place.
    let mut c = original.clone();
    c["editing"]["stamps"] = json!([stamp(
        "post",
        json!([
            object("marker", json!(0), json!(0)),
            object("marker", json!(4096), json!(0))
        ])
    )]);
    let Err(error) = load_catalog(dir.path(), &root, &world, &c) else {
        panic!("loaded");
    };
    assert!(
        error.contains("stamp post object 2: stamp offset"),
        "{error}"
    );
    // Without editing.objects no prototype is granted, so no stamp loads.
    let mut ungranted = original.clone();
    ungranted["editing"]
        .as_object_mut()
        .unwrap()
        .remove("objects");
    ungranted["editing"]["stamps"] = json!([stamp("post", good())]);
    let Err(error) = load_catalog(dir.path(), &root, &world, &ungranted) else {
        panic!("loaded");
    };
    assert!(error.contains("not granted by editing.objects"), "{error}");
}

/// `editing.terrain[].erase` (decisions/0014-erase.md): an optional
/// boolean per grid in both formats. `true` grants erasing on that grid;
/// `false` and absence grant nothing, and change nothing else; `values`
/// stays a non-empty list of granted values.
#[test]
fn an_optional_erase_flag_per_terrain_grant_parses_strictly() {
    let (dir, root, world, original) = fixture(false, false);
    let (absent, _) = load_catalog(dir.path(), &root, &world, &original).unwrap();
    assert!(absent.editing().terrain_erase.is_empty());
    for format in ["tilewright.editor-preview/1", "tilewright.editor-preview/2"] {
        for (erase, granted) in [(json!(true), true), (json!(false), false)] {
            let mut c = original.clone();
            c["format"] = json!(format);
            c["editing"]["terrain"][0]["erase"] = erase;
            let (catalog, _) = load_catalog(dir.path(), &root, &world, &c).unwrap();
            assert_eq!(
                catalog.editing().terrain_erase.contains("floor"),
                granted,
                "{format}"
            );
            assert_eq!(catalog.editing().terrain_erase.len(), usize::from(granted));
            // Every other capability is exactly the catalog's without it.
            assert_eq!(catalog.editing().terrain, absent.editing().terrain);
            assert_eq!(catalog.editing().objects, absent.editing().objects);
        }
    }
    for (case, entry, expected) in [
        (
            0,
            json!({"grid": "floor", "values": ["grass"], "erase": 1}),
            "terrain erase must be true or false",
        ),
        (
            1,
            json!({"grid": "floor", "values": ["grass"], "erase": "true"}),
            "terrain erase must be true or false",
        ),
        (
            2,
            json!({"grid": "floor", "values": ["grass"], "erase": null}),
            "terrain erase must be true or false",
        ),
        // Erase alone is not a grant: `values` stays required and non-empty.
        (
            3,
            json!({"grid": "floor", "erase": true}),
            "unknown or missing",
        ),
        (
            4,
            json!({"grid": "floor", "values": [], "erase": true}),
            "duplicate or empty terrain capability",
        ),
        // A null value is not how erasing is granted.
        (
            5,
            json!({"grid": "floor", "values": ["grass", null], "erase": true}),
            "",
        ),
        (
            6,
            json!({"grid": "floor", "values": ["grass"], "erase": true, "other": true}),
            "unknown or missing",
        ),
    ] {
        let mut c = original.clone();
        c["editing"]["terrain"] = json!([entry]);
        let Err(error) = load_catalog(dir.path(), &root, &world, &c) else {
            panic!("case {case} loaded");
        };
        assert!(error.contains(expected), "case {case}: {error}");
    }
    // Two entries for one grid stay refused, whichever has the flag.
    let mut c = original;
    c["editing"]["terrain"] = json!([
        {"grid": "floor", "values": ["grass"], "erase": true},
        {"grid": "floor", "values": ["marker"]},
    ]);
    assert!(load_catalog(dir.path(), &root, &world, &c).is_err());
}

#[test]
#[allow(clippy::too_many_lines)]
fn road_style_walls_name_a_granted_piece_for_every_mask_from_1_to_15() {
    let (dir, root, world, mut original) = fixture(false, false);
    original["editing"]["terrain"] = json!([{"grid": "floor", "values": ["grass"]}]);
    original["editing"]["objects"] = json!([{"proto": "marker", "layer": "item"}]);
    let table = |masks: std::ops::RangeInclusive<u8>| {
        Value::Object(
            masks
                .map(|mask| (mask.to_string(), json!("marker")))
                .collect(),
        )
    };
    let style = |walls: Value| {
        json!([{"name": "stone_wall", "grid": "floor", "center": {"value": "grass"},
            "radius": 1, "walls": walls}])
    };
    let mut granted = original.clone();
    granted["editing"]["road_styles"] = style(json!({"pieces": table(1..=15)}));
    let (catalog, _) = load_catalog(dir.path(), &root, &world, &granted).unwrap();
    let walls = catalog.editing().road_styles["stone_wall"]
        .walls
        .clone()
        .unwrap();
    assert_eq!(
        walls.pieces.keys().copied().collect::<Vec<_>>(),
        (1..=15).collect::<Vec<u8>>()
    );
    assert!(walls.pieces.values().all(|proto| proto == "marker"));
    assert!(walls.holds("marker") && !walls.holds("grass"));
    assert_eq!(tilewright_editor_preview::ROAD_WALL_MASKS, 1..=15);

    let mut zero = table(1..=15);
    zero["0"] = json!("marker");
    let mut padded = table(1..=14);
    padded["015"] = json!("marker");
    let mut ungranted = table(1..=15);
    ungranted["7"] = json!("grass");
    let mut unknown = table(1..=15);
    unknown["12"] = json!("nothing");
    for (case, (walls, expected)) in [
        (
            json!({"pieces": table(2..=15)}),
            "walls: pieces must name a prototype for every sides mask",
        ),
        (
            json!({"pieces": zero}),
            "walls: pieces must name a prototype for every sides mask",
        ),
        (
            json!({"pieces": padded}),
            "walls: pieces must name a prototype for every sides mask",
        ),
        (
            json!({"pieces": ungranted}),
            "walls: the piece for mask 7 is not granted by editing.objects",
        ),
        (
            json!({"pieces": unknown}),
            "walls: the piece for mask 12 is not granted by editing.objects",
        ),
        (
            json!({"pieces": table(1..=15), "placement": "edges"}),
            "walls: unknown or missing catalog key",
        ),
        (json!({}), "walls: unknown or missing catalog key"),
        (json!("marker"), "walls: expected object"),
        (
            json!({"pieces": []}),
            "walls: pieces must name a prototype for every sides mask",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = original.clone();
        c["editing"]["road_styles"] = style(walls);
        let Err(error) = load_catalog(dir.path(), &root, &world, &c) else {
            panic!("case {case} loaded");
        };
        assert!(
            error.contains(&format!("road style stone_wall: {expected}")),
            "case {case}: {error}"
        );
    }
    // A style with walls needs a radius of at least 1.
    let mut narrow = original.clone();
    narrow["editing"]["road_styles"] = style(json!({"pieces": table(1..=15)}));
    narrow["editing"]["road_styles"][0]["radius"] = json!(0);
    let Err(error) = load_catalog(dir.path(), &root, &world, &narrow) else {
        panic!("walls loaded with radius 0");
    };
    assert!(
        error.contains("road style stone_wall: road style walls need a radius of at least 1"),
        "{error}"
    );
    // Without editing.objects no piece is granted.
    let mut bare = original;
    bare["editing"].as_object_mut().unwrap().remove("objects");
    bare["editing"]["road_styles"] = style(json!({"pieces": table(1..=15)}));
    let Err(error) = load_catalog(dir.path(), &root, &world, &bare) else {
        panic!("walls loaded without object grants");
    };
    assert!(
        error.contains("walls: the piece for mask 1 is not granted"),
        "{error}"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn optional_road_styles_parse_strictly_and_need_their_grants() {
    let (dir, root, world, mut original) = fixture(false, false);
    original["editing"]["terrain"] = json!([{"grid": "floor", "values": ["grass", "marker"]}]);
    original["editing"]["palettes"] = json!([{"name": "meadow", "grid": "floor",
        "entries": [{"value": "grass", "weight": 3}, {"value": "marker", "weight": 1}]}]);
    original["editing"]["heights"] = json!({"min": -8, "max": 8});
    let (absent, _) = load_catalog(dir.path(), &root, &world, &original).unwrap();
    assert!(absent.editing().road_styles.is_empty());
    let mut granted = original.clone();
    granted["editing"]["road_styles"] = json!([
        {"name": "river", "grid": "floor", "center": {"value": "marker"}, "radius": 2,
            "bank": {"palette": "meadow", "width": 4}, "heights": {"carve": 3}},
        {"name": "cobble_road", "grid": "floor", "center": {"palette": "meadow"}, "radius": 0,
            "heights": "grade"},
        {"name": "path", "grid": "floor", "center": {"value": "grass"}, "radius": 8,
            "bank": {"value": "marker", "width": 1}, "heights": "none"},
        {"name": "lane", "grid": "floor", "center": {"value": "grass"}, "radius": 1},
    ]);
    let (catalog, _) = load_catalog(dir.path(), &root, &world, &granted).unwrap();
    let styles = &catalog.editing().road_styles;
    assert_eq!(
        styles.keys().collect::<Vec<_>>(),
        ["cobble_road", "lane", "path", "river"]
    );
    assert_eq!(
        styles["river"],
        RoadStyle {
            grid: "floor".into(),
            center: RoadPaint::Value("marker".into()),
            radius: 2,
            bank: Some(RoadBank {
                paint: RoadPaint::Palette("meadow".into()),
                width: 4,
            }),
            heights: RoadHeights::Carve(3),
            walls: None,
        }
    );
    assert_eq!(styles["cobble_road"].heights, RoadHeights::Grade);
    assert_eq!(styles["path"].heights, RoadHeights::None);
    assert_eq!(styles["lane"].heights, RoadHeights::None);
    assert_eq!(styles["lane"].bank, None);
    // Every other capability is what the catalog without styles grants.
    assert_eq!(catalog.editing().terrain, absent.editing().terrain);
    assert_eq!(catalog.editing().palettes, absent.editing().palettes);
    // An empty list names no style.
    let mut empty = original.clone();
    empty["editing"]["road_styles"] = json!([]);
    let (catalog, _) = load_catalog(dir.path(), &root, &world, &empty).unwrap();
    assert!(catalog.editing().road_styles.is_empty());

    let style = |changes: Value| {
        let mut style =
            json!({"name": "road", "grid": "floor", "center": {"value": "grass"}, "radius": 1});
        for (key, value) in changes.as_object().unwrap() {
            style[key] = value.clone();
        }
        style
    };
    let many = Value::Array(
        (0..33)
            .map(|index| style(json!({"name": format!("r{index}")})))
            .collect(),
    );
    for (case, (styles, expected)) in [
        (json!({}), "expected array"),
        (many, "too many road styles"),
        (
            json!([style(json!({"walls": {"pieces": {}}}))]),
            "road style road: walls: pieces must name a prototype for every sides mask",
        ),
        (
            json!([style(json!({"lanes": 2}))]),
            "road style 1: unknown or missing catalog key",
        ),
        (
            json!([{"name": "road", "grid": "floor", "center": {"value": "grass"}}]),
            "road style 1: unknown or missing catalog key",
        ),
        (json!([style(json!({"name": "Road"}))]), "road style 1: invalid identifier"),
        (
            json!([style(json!({"name": "r".repeat(65)}))]),
            "road style 1: road style name too long",
        ),
        (
            json!([style(json!({})), style(json!({}))]),
            "road style road: duplicate road style name",
        ),
        (
            json!([style(json!({"grid": "edge"}))]),
            "road style road: road style grid has no terrain capability",
        ),
        (
            json!([style(json!({"center": {"value": "nothing"}}))]),
            "road style road: center: road style value is not granted on its grid",
        ),
        (
            json!([style(json!({"center": {"palette": "gone"}}))]),
            "road style road: center: road style palette is not an editing.palettes entry on its grid",
        ),
        (
            json!([style(json!({"center": {"value": "grass", "palette": "meadow"}}))]),
            "road style road: center: unknown or missing catalog key",
        ),
        (
            json!([style(json!({"center": {}}))]),
            "road style road: center: unknown or missing catalog key",
        ),
        (
            json!([style(json!({"center": "grass"}))]),
            "road style road: center: expected object",
        ),
        (
            json!([style(json!({"radius": 9}))]),
            "road style road: road style radius must be an integer from 0 to 8",
        ),
        (
            json!([style(json!({"radius": -1}))]),
            "road style road: road style radius must be an integer from 0 to 8",
        ),
        (
            json!([style(json!({"bank": {"value": "marker"}}))]),
            "road style road: bank: missing width",
        ),
        (
            json!([style(json!({"bank": {"value": "marker", "width": 0}}))]),
            "road style road: bank: bank width must be an integer from 1 to 4",
        ),
        (
            json!([style(json!({"bank": {"value": "marker", "width": 5}}))]),
            "road style road: bank: bank width must be an integer from 1 to 4",
        ),
        (
            json!([style(json!({"bank": {"palette": "meadow", "width": 1, "seed": 2}}))]),
            "road style road: bank: unknown or missing catalog key",
        ),
        (
            json!([style(json!({"heights": "flatten"}))]),
            "road style road: road style heights must be",
        ),
        (
            json!([style(json!({"heights": {"carve": 0}}))]),
            "road style road: road style carve depth must be an integer from 1 to 2048",
        ),
        (
            json!([style(json!({"heights": {"carve": 2049}}))]),
            "road style road: road style carve depth must be an integer from 1 to 2048",
        ),
        (
            json!([style(json!({"heights": {"carve": 1, "grade": true}}))]),
            "road style road: road style heights must be",
        ),
        (
            json!([style(json!({"heights": null}))]),
            "road style road: road style heights must be",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = original.clone();
        c["editing"]["road_styles"] = styles;
        let Err(error) = load_catalog(dir.path(), &root, &world, &c) else {
            panic!("case {case} loaded");
        };
        assert!(error.contains(expected), "case {case}: {error}");
    }
    // Heights need the heights grant; a style without heights does not.
    let mut ungraded = original.clone();
    ungraded["editing"]
        .as_object_mut()
        .unwrap()
        .remove("heights");
    ungraded["editing"]["road_styles"] = json!([style(json!({"heights": "grade"}))]);
    let Err(error) = load_catalog(dir.path(), &root, &world, &ungraded) else {
        panic!("a graded style loaded without the heights grant");
    };
    assert!(
        error.contains("road style road: road style heights need the editing.heights grant"),
        "{error}"
    );
    ungraded["editing"]["road_styles"] = json!([style(json!({"heights": "none"}))]);
    assert!(load_catalog(dir.path(), &root, &world, &ungraded).is_ok());
    // A palette of another grid is not the style's.
    let mut other = original;
    other["editing"]["road_styles"] = json!([style(json!({"grid": "floor",
        "center": {"palette": "elsewhere"}}))]);
    assert!(load_catalog(dir.path(), &root, &world, &other).is_err());
}

/// The shades of the placeholder art (ADR 0021).
const PLACEHOLDER_SHADES: [[u8; 4]; 3] = [
    [168, 168, 168, 255],
    [104, 104, 104, 255],
    [48, 48, 48, 255],
];

/// The fixture's catalog without the prototype mappings `unmapped`, and
/// without the terrain grant when `grass` is among them.
fn unmapping(dir: &Path, catalog: &Value, unmapped: &[&str]) {
    let mut c = catalog.clone();
    c["prototypes"]
        .as_array_mut()
        .unwrap()
        .retain(|p| !unmapped.contains(&p["proto"].as_str().unwrap()));
    if unmapped.contains(&"grass") {
        c["editing"]["terrain"] = json!([]);
    }
    put(dir, "preview.jsonc", &c.to_string());
}

#[test]
fn an_unmapped_object_draws_placeholder_art_picks_and_reports_one_finding() {
    for iso in [false, true] {
        let (dir, root, world, text) = fixture(iso, false);
        unmapping(dir.path(), &text, &["marker"]);
        let limits = PreviewLimits::default();
        let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
        let view = catalog.default_view(&world, 128, 96, 7);
        let prepared = prepare(&world, &catalog, &cache, &view, limits).unwrap();
        let findings: Vec<_> = prepared
            .diagnostics
            .iter()
            .filter(|d| d.code == "preview.placeholder-art")
            .collect();
        assert_eq!(findings.len(), 1, "iso {iso}");
        assert_eq!(
            findings[0].message,
            "The catalog maps no art for 1 prototype in the view, so placeholder art draws 1 object: marker."
        );
        // The marker's quad draws the standing placeholder, and every pixel
        // it covers in the mask picks the marker.
        let quads: Vec<_> = prepared
            .scene
            .quads()
            .iter()
            .filter(|q| q.resource_id == placeholder_resources(catalog.resource_count()).1)
            .collect();
        assert_eq!(quads.len(), 1);
        let frame = prepared.reference_frame().unwrap();
        let mask = prepared.mask(7, false).unwrap();
        let mut hits = 0;
        for y in 0..frame.height {
            for x in 0..frame.width {
                if mask.pick(x, y).unwrap()
                    == Some(SelectionKey::Object {
                        uid: "marker_1".into(),
                    })
                {
                    let at = ((y * frame.width + x) * 4) as usize;
                    let pixel: [u8; 4] = frame.rgba8[at..at + 4].try_into().unwrap();
                    assert!(PLACEHOLDER_SHADES.contains(&pixel), "iso {iso}: {pixel:?}");
                    hits += 1;
                }
            }
        }
        assert!(hits > 100, "iso {iso}: {hits}");
        // The prepared resources serve it; the catalog's own are shared.
        assert!(
            prepared
                .resources
                .load(ResourceRequest {
                    id: quads[0].resource_id,
                    revision: quads[0].resource_revision,
                    digest: quads[0].resource_digest,
                    maximum_bytes: limits.maximum_resource_bytes,
                })
                .is_ok()
        );
    }
}

#[test]
fn a_catalog_with_no_prototypes_loads_and_draws_only_placeholders() {
    for iso in [false, true] {
        let (dir, root, world, text) = fixture(iso, false);
        unmapping(dir.path(), &text, &["grass", "marker"]);
        let limits = PreviewLimits::default();
        let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
        assert_eq!(catalog.prototypes().count(), 0);
        let view = catalog.default_view(&world, 128, 96, 3);
        let prepared = prepare(&world, &catalog, &cache, &view, limits).unwrap();
        let finding = prepared
            .diagnostics
            .iter()
            .find(|d| d.code == "preview.placeholder-art")
            .unwrap();
        assert_eq!(
            finding.message,
            "The catalog maps no art for 2 prototypes in the view, so placeholder art draws 1 object and 2 terrain tiles: grass, marker."
        );
        let ids: std::collections::BTreeSet<_> = prepared
            .scene
            .quads()
            .iter()
            .map(|q| q.resource_id)
            .collect();
        assert_eq!(
            ids,
            {
                let (ground, standing) = placeholder_resources(catalog.resource_count());
                // After the catalog's own two resources.
                assert_eq!((ground.0, standing.0), (3, 4));
                [standing, ground]
            }
            .into_iter()
            .collect()
        );
        // A placeholder tile picks as its cell, in both scenes.
        let (x, y) = if iso { (80, 52) } else { (80, 48) };
        let cell = Some(SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 1,
            y: 0,
        });
        assert_eq!(prepared.pick(3, x, y, false).unwrap(), cell, "iso {iso}");
        assert_eq!(prepared.pick(3, x, y, true).unwrap(), cell, "iso {iso}");
    }
}

#[test]
fn a_mapped_view_reports_no_placeholder_finding() {
    let (_dir, root, world, _) = fixture(true, false);
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let view = catalog.default_view(&world, 128, 96, 1);
    let prepared = prepare(&world, &catalog, &cache, &view, limits).unwrap();
    assert!(
        prepared
            .diagnostics
            .iter()
            .all(|d| d.code != "preview.placeholder-art")
    );
}

#[test]
fn art_whose_atx1_size_differs_from_its_entry_is_broken() {
    let (dir, root, world, text) = fixture(false, false);
    // 32 x 16 pixels where the catalog says 16 x 32: the same bytes, the
    // catalog's digest, the wrong size.
    let bytes = atx(32, 16, [220, 30, 40, 255]);
    fs::write(dir.path().join("preview-assets/marker.atx1"), &bytes).unwrap();
    let mut catalog = text.clone();
    catalog["resources"][1]["sha256"] = json!(digest(&bytes));
    put(dir.path(), "preview.jsonc", &catalog.to_string());
    let limits = PreviewLimits::default();
    let (catalog, cache) = loader::load(&root, &world, limits).unwrap();
    let view = catalog.default_view(&world, 128, 96, 1);
    let prepared = prepare(&world, &catalog, &cache, &view, limits).unwrap();
    let finding = prepared
        .diagnostics
        .iter()
        .find(|d| d.code == "preview.broken-art")
        .unwrap();
    assert_eq!(
        finding.message,
        "1 art file the view draws cannot be used, so placeholder art draws 1 object: preview-assets/marker.atx1 (its size differs from the catalog's)."
    );
}

/// `editing.scatters` (decisions/0026-scatter-objects.md).
#[test]
#[allow(clippy::too_many_lines)]
fn optional_scatters_parse_strictly_and_their_absence_changes_nothing() {
    use tilewright_editor_preview::{
        MAXIMUM_SCATTER_DENSITY, MAXIMUM_SCATTER_DISTANCE, MAXIMUM_SCATTER_ENTRIES,
        MAXIMUM_SCATTER_WEIGHT, MAXIMUM_SCATTERS, ObjectScatter, ScatterEntry, ScatterGround,
    };
    let (dir, root, _, mut original) = fixture(false, false);
    put(
        dir.path(),
        "defs/proto/marker.jsonc",
        r#"{"format":"tilewright.def/1","type":"proto","id":"marker","fields":{},
            "variants":{"new":{},"old":{}},
            "mixes":{"default":{"seed":1,"of":[{"variant":"new","weight":1}]}}}"#,
    );
    let world = tilewright_source::load(dir.path()).unwrap();
    original["editing"]["objects"] =
        json!([{"proto": "marker", "layer": "item"}, {"proto": "grass", "layer": "floor"}]);
    let (absent, _) = load_catalog(dir.path(), &root, &world, &original).unwrap();
    assert!(absent.editing().scatters.is_empty());
    let field = json!({"name": "field", "entries": [
            {"proto": "marker", "weight": MAXIMUM_SCATTER_WEIGHT}, {"proto": "grass", "weight": 1}],
        "density": MAXIMUM_SCATTER_DENSITY, "distance": MAXIMUM_SCATTER_DISTANCE,
        "ground": {"grid": "floor", "values": ["grass"]}});
    let load = |scatters: Value| {
        let mut catalog = original.clone();
        catalog["editing"]["scatters"] = scatters;
        load_catalog(dir.path(), &root, &world, &catalog)
    };
    let (catalog, _) = load(json!([field])).unwrap();
    let entry = |proto: &str, weight| ScatterEntry {
        proto: proto.into(),
        look: None,
        weight,
    };
    assert_eq!(
        catalog.editing().scatters["field"],
        ObjectScatter {
            entries: vec![entry("marker", MAXIMUM_SCATTER_WEIGHT), entry("grass", 1)],
            density: MAXIMUM_SCATTER_DENSITY,
            distance: MAXIMUM_SCATTER_DISTANCE,
            ground: Some(ScatterGround {
                grid: "floor".into(),
                values: vec!["grass".into()],
            }),
        }
    );
    assert_eq!(catalog.editing().objects, absent.editing().objects);
    let (empty, _) = load(json!([])).unwrap();
    assert!(empty.editing().scatters.is_empty());
    let looks = json!([{"proto": "marker", "weight": 1, "mix": "default"},
        {"proto": "marker", "weight": 1, "variant": "old"}]);
    let mut looked = field.clone();
    looked["entries"] = looks;
    let (catalog, _) = load(json!([looked])).unwrap();
    let looks: Vec<_> = catalog.editing().scatters["field"]
        .entries
        .iter()
        .map(|entry| entry.look.clone())
        .collect();
    assert_eq!(
        looks,
        [
            Some(VariantChoice::Mix("default".into())),
            Some(VariantChoice::Variant("old".into())),
        ]
    );

    let changed = |member: &str, value: Value| {
        let mut scatter = field.clone();
        scatter[member] = value;
        json!([scatter])
    };
    let mut without = field.clone();
    without.as_object_mut().unwrap().remove("density");
    let many = |count: usize| {
        Value::Array(
            (0..count)
                .map(|index| {
                    let mut scatter = field.clone();
                    scatter["name"] = json!(format!("s{index}"));
                    scatter
                })
                .collect(),
        )
    };
    assert!(load(many(MAXIMUM_SCATTERS)).is_ok());
    let marker = json!({"proto": "marker", "weight": 1});
    for (scatters, reason) in [
        (json!({}), "not a list"),
        (json!([field, field]), "a name twice"),
        (many(MAXIMUM_SCATTERS + 1), "too many"),
        (json!([without]), "a member missing"),
        (changed("name", json!("")), "no name"),
        (changed("seed", json!(1)), "an unknown member"),
        (changed("density", json!(0)), "no density"),
        (
            changed("density", json!(MAXIMUM_SCATTER_DENSITY + 1)),
            "past the density",
        ),
        (changed("distance", json!(0)), "no distance"),
        (
            changed("distance", json!(MAXIMUM_SCATTER_DISTANCE + 1)),
            "past the distance",
        ),
        (changed("entries", json!([])), "no entries"),
        (
            changed("entries", json!(vec![marker; MAXIMUM_SCATTER_ENTRIES + 1])),
            "too many entries",
        ),
        (
            changed("entries", json!([{"proto": "marker", "weight": 0}])),
            "no weight",
        ),
        (
            changed("entries", json!([{"proto": "sand", "weight": 1}])),
            "not granted",
        ),
        (
            changed(
                "entries",
                json!([{"proto": "grass", "weight": 1, "mix": "default"}]),
            ),
            "a look of a type without variants",
        ),
        (
            changed(
                "entries",
                json!([{"proto": "marker", "weight": 1, "variant": "default"}]),
            ),
            "an unknown variant",
        ),
        (
            changed(
                "entries",
                json!([{"proto": "marker", "weight": 1, "mix": "old"}]),
            ),
            "an unknown mix",
        ),
        (
            changed(
                "entries",
                json!([{"proto": "marker", "weight": 1, "mix": "default", "variant": "old"}]),
            ),
            "two looks",
        ),
        (
            changed(
                "ground",
                json!({"grid": "floor", "values": ["grass", "grass"]}),
            ),
            "a ground value twice",
        ),
        (
            changed("ground", json!({"grid": "floor", "values": []})),
            "no ground values",
        ),
        (
            changed("ground", json!({"grid": "ceiling", "values": ["grass"]})),
            "an unknown grid",
        ),
    ] {
        assert!(load(scatters).is_err(), "{reason}");
    }
}

/// A stamp's object may name its look (decisions/0025-looks.md).
#[test]
fn a_stamps_object_may_name_a_look_its_prototype_has() {
    let (dir, root, _, mut original) = fixture(false, false);
    put(
        dir.path(),
        "defs/proto/marker.jsonc",
        r#"{"format":"tilewright.def/1","type":"proto","id":"marker","fields":{},
            "variants":{"new":{},"old":{}},
            "mixes":{"default":{"seed":1,"of":[{"variant":"new","weight":1}]}}}"#,
    );
    let world = tilewright_source::load(dir.path()).unwrap();
    original["editing"]["objects"] =
        json!([{"proto": "marker", "layer": "item"}, {"proto": "grass", "layer": "floor"}]);
    let load = |objects: Value| {
        let mut catalog = original.clone();
        catalog["editing"]["stamps"] = json!([{"name": "post", "objects": objects}]);
        load_catalog(dir.path(), &root, &world, &catalog)
    };
    let (catalog, _) = load(json!([
        {"proto": "marker", "offset": [0, 0]},
        {"proto": "marker", "offset": [0, 1], "mix": "default"},
        {"proto": "marker", "offset": [0, 2], "variant": "old"},
    ]))
    .unwrap();
    let members = &catalog.editing().stamps["post"].objects;
    let looks: Vec<_> = members.iter().map(|member| member.look.clone()).collect();
    assert_eq!(
        looks,
        [
            None,
            Some(VariantChoice::Mix("default".into())),
            Some(VariantChoice::Variant("old".into())),
        ]
    );
    let no_such = "stamp post object 1: the prototype has no such mix or variant";
    for (object, expected) in [
        (
            json!({"proto": "marker", "offset": [0, 0], "variant": "burnt"}),
            no_such,
        ),
        (
            json!({"proto": "marker", "offset": [0, 0], "mix": "old"}),
            no_such,
        ),
        (
            json!({"proto": "grass", "offset": [0, 0], "mix": "default"}),
            no_such,
        ),
        (
            json!({"proto": "marker", "offset": [0, 0], "mix": "default", "variant": "old"}),
            "stamp post object 1: an object has mix or variant, not both",
        ),
    ] {
        let Err(error) = load(json!([object])) else {
            panic!("loaded");
        };
        assert!(error.contains(expected), "{error}");
    }
}
