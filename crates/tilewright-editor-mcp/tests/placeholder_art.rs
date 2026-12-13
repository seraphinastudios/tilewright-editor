// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! An object whose prototype the catalog does not map (ADR 0021): MCP
//! `render` draws it with placeholder art and reports the finding the CLI
//! reports, and `lint` gives it as a warning, both within their schemas.
mod common;

use serde_json::json;

#[test]
fn render_and_lint_report_placeholder_art_as_the_cli_does() {
    let (_directory, root) = common::fixture_copy("prototype-neutral");
    common::store_json(
        &root,
        "defs/proto/orphan.jsonc",
        &json!({"format": "tilewright.def/1", "type": "proto", "id": "orphan", "fields": {}}),
    );
    common::edit(&root, "planes/main/layers/0/0_0.jsonc", |chunk| {
        chunk["objects"]
            .as_array_mut()
            .unwrap()
            .push(json!({"uid": "orphan_1", "at": [2, 2], "proto": "orphan", "layer": "item"}));
    });
    let message = "The catalog maps no art for 1 prototype in the view, so placeholder art draws 1 object: orphan.";
    let mut server = common::server(&root);
    // `common::call` checks each result against the tool's output schema.
    let rendered = common::call(&mut server, "render", &json!({}));
    assert!(!rendered.is_error(), "{}", rendered.error_text());
    let diagnostics = rendered.structured()["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics.contains(&json!({"code": "preview.placeholder-art", "message": message})),
        "{diagnostics:?}"
    );
    let report = common::call(&mut server, "lint", &json!({}))
        .structured()
        .clone();
    let found: Vec<_> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["code"] == "preview.placeholder-art")
        .collect();
    assert_eq!(found.len(), 1, "{report}");
    assert_eq!(found[0]["severity"], "warning");
    assert_eq!(found[0]["message"], message);
}

#[test]
fn render_and_lint_report_broken_art_as_a_warning() {
    let (_directory, root) = common::fixture_copy("prototype-neutral");
    std::fs::write(root.join("preview-assets/marker.atx1"), b"ATX1").unwrap();
    let mut server = common::server(&root);
    let rendered = common::call(&mut server, "render", &json!({}));
    assert!(!rendered.is_error(), "{}", rendered.error_text());
    let message = "1 art file the view draws cannot be used, so placeholder art draws 2 objects: preview-assets/marker.atx1 (its SHA-256 differs from the catalog's).";
    let diagnostics = rendered.structured()["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics.contains(&json!({"code": "preview.broken-art", "message": message})),
        "{diagnostics:?}"
    );
    let report = common::call(&mut server, "lint", &json!({}))
        .structured()
        .clone();
    let found: Vec<_> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| {
            finding["code"].as_str().unwrap().ends_with("broken-art")
                || finding["code"] == "catalog.broken_art"
        })
        .collect();
    // One finding, over the whole catalog: the view's is folded into it.
    assert_eq!(found.len(), 1, "{report}");
    assert_eq!(found[0]["code"], "catalog.broken_art");
    assert_eq!(found[0]["severity"], "warning");
    assert_eq!(
        found[0]["location"]["files"],
        json!([{"path": "preview-assets/marker.atx1", "reason": "its SHA-256 differs from the catalog's"}])
    );
}

#[test]
fn lint_checks_art_no_view_draws_and_refresh_sees_it_change() {
    let (_directory, root) = common::fixture_copy("prototype-neutral");
    let mut server = common::server(&root);
    let clean = common::call(&mut server, "lint", &json!({}))
        .structured()
        .clone();
    assert!(!clean.to_string().contains("broken_art"));
    // An edge tile the default view does not draw goes missing.
    std::fs::remove_file(root.join("preview-assets/grass_edge_9.atx1")).unwrap();
    let refreshed = common::call(&mut server, "refresh", &json!({}));
    assert_eq!(refreshed.structured()["changed"], true);
    let report = common::call(&mut server, "lint", &json!({}))
        .structured()
        .clone();
    let found: Vec<_> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["code"] == "catalog.broken_art")
        .collect();
    assert_eq!(found.len(), 1, "{report}");
    assert_eq!(
        found[0]["location"]["files"],
        json!([{"path": "preview-assets/grass_edge_9.atx1", "reason": "it is missing"}])
    );
    // A different wrong file is a change too.
    std::fs::write(root.join("preview-assets/grass_edge_9.atx1"), b"ATX1").unwrap();
    assert_eq!(
        common::call(&mut server, "refresh", &json!({})).structured()["changed"],
        true
    );
    std::fs::write(root.join("preview-assets/grass_edge_9.atx1"), b"ATX2").unwrap();
    assert_eq!(
        common::call(&mut server, "refresh", &json!({})).structured()["changed"],
        true
    );
    assert_eq!(
        common::call(&mut server, "refresh", &json!({})).structured()["changed"],
        false
    );
    // Missing, then a link in its place: nothing is read either way, so
    // only the reason tells them apart, and it changes the snapshot.
    #[cfg(unix)]
    {
        let path = root.join("preview-assets/grass_edge_9.atx1");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            common::call(&mut server, "refresh", &json!({})).structured()["changed"],
            true
        );
        std::os::unix::fs::symlink("grass_edge_8.atx1", &path).unwrap();
        assert_eq!(
            common::call(&mut server, "refresh", &json!({})).structured()["changed"],
            true
        );
        let report = common::call(&mut server, "lint", &json!({}))
            .structured()
            .clone();
        assert!(report.to_string().contains("it is a link"), "{report}");
    }
}
