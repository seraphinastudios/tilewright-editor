// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The runner's requests on a sandbox laid out as the provisioner lays it
//! out: edits, undo and redo, each published at once, and what each
//! leaves on disk. Linux only, as the stores are.
#![cfg(target_os = "linux")]

mod common;

use common::{ACTOR, EDITOR, Layout, RECEIPT, label, move_marker, ok, paint, refused};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use tilewright_editor_document::revision_hex as hex;
use tilewright_editor_sandbox::Sandbox;
use tilewright_editor_ui::Actor;
use tilewright_source::SourceRoot;

const HOSTILE: &str = "Bell\u{7}\u{1b}[2J \u{202e}reversed\u{200b} \"quoted\" \\ </tag>";

#[test]
#[allow(clippy::too_many_lines)]
fn a_session_edits_only_in_its_sandbox_and_each_edit_publishes_at_once() {
    let layout = Layout::new(|_| {});
    let original = layout.files("world");
    let mut driver = layout.open(Some("client \u{1b}[31m"));
    let status = ok(driver_status(&mut driver));
    assert_eq!(status["actor"], ACTOR);
    assert_eq!(status["client"], "client \u{1b}[31m");
    assert_eq!(status["editor"], EDITOR);
    assert_eq!(status["receipt"], hex(&RECEIPT));
    assert_eq!(status["catalog_verified"], true);
    assert_eq!(
        status["view"],
        json!({"plane": "main", "layer": 0, "bounds": [0, 0, 8, 6]})
    );
    assert!(status.get("proposals").is_none(), "{status}");
    let base = status["state"]["revision"].as_str().unwrap().to_owned();
    assert_eq!(
        status["state"],
        json!({"revision": base, "phase": "ready", "undo": 0, "redo": 0})
    );

    // An edit publishes into the world copy at once and returns the step
    // it added.
    let edit = ok(driver.edit(move_marker(4, 2)));
    assert_eq!(edit["applied"]["before"], base.as_str());
    assert_ne!(edit["applied"]["after"], base.as_str());
    assert_eq!(edit["applied"]["after"], edit["state"]["revision"]);
    assert_eq!(edit["applied"]["placed"], Value::Null);
    assert_eq!(edit["warnings"], json!([]));
    assert_eq!(edit["warnings_omitted"], 0);
    assert_eq!(edit["state"]["phase"], "ready");
    assert_eq!(edit["state"]["undo"], 1);
    assert!(edit.get("pending").is_none(), "{edit}");
    assert_ne!(layout.files("world"), original);

    // World text goes into the copy as data.
    ok(driver.edit(label(HOSTILE)));

    // A grant the catalog does not give is refused, and nothing changes.
    let before = layout.files("world");
    refused(&driver.edit(paint(0, 0, "stone")), "grant.missing");
    assert_eq!(layout.files("world"), before);

    // Undo and redo publish at once too.
    let undone = ok(driver.simple("undo"));
    assert_eq!(undone["applied"], Value::Null);
    assert_eq!(undone["state"]["undo"], 1);
    assert_eq!(undone["state"]["redo"], 1);
    assert_ne!(layout.files("world"), before);
    let redone = ok(driver.simple("redo"));
    assert_eq!(redone["applied"]["after"], redone["state"]["revision"]);
    assert_eq!(redone["state"]["undo"], 2);
    assert_eq!(redone["state"]["redo"], 0);
    assert_eq!(layout.files("world"), before);

    // A placement reports the uid it assigned, and its note.
    let placed = ok(driver.edit(
        json!({"kind": "place", "plane": "main", "layer": 0, "x": 2, "y": 2, "proto": "stone"}),
    ));
    let assigned = placed["applied"]["placed"].as_str().unwrap().to_owned();
    assert!(assigned.starts_with("o."), "a generated object id");
    let notes = placed["warnings"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "{placed}");
    assert!(notes[0].as_str().unwrap().contains(&assigned), "{placed}");

    // What was published stays in the world copy: the person reviews its
    // difference afterwards.
    assert_ne!(layout.files("world"), original);
    // The sandbox holds nothing but its two directories, and recovery
    // holds one inverse per published change.
    let mut entries: Vec<_> = fs::read_dir(layout.root.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    entries.sort();
    assert_eq!(entries, ["recovery", "world"]);
    assert_eq!(layout.files("recovery").len(), 5);
    // The requests that reviewed, accepted or cancelled a pending change
    // are gone.
    for request in ["review", "accept", "cancel"] {
        refused(&driver.simple(request), "request.unknown");
    }
    // Quit ends serving: the request after it is not read.
    let (replies, _) = driver.serve(b"{\"request\":\"quit\"}\n{\"request\":\"status\"}\n");
    assert_eq!(replies.len(), 1);
    assert_eq!(common::reply(&replies[0])["request"], "quit");
}

fn driver_status<R: tilewright_editor_commands::RecoveryStore>(
    driver: &mut common::Driver<R>,
) -> Value {
    driver.simple("status")
}

#[test]
fn refusals_are_replies_with_the_engines_codes_and_change_nothing() {
    let layout = Layout::new(|_| {});
    let original = layout.files("world");
    let mut driver = layout.open(None);
    let revision = driver.revision();
    refused(&driver.simple("undo"), "history.nothing_to_undo");
    refused(&driver.simple("redo"), "history.nothing_to_redo");
    // A stale revision.
    let mut stale = move_marker(4, 2);
    stale["expected"] = Value::from("0".repeat(64));
    refused(
        &driver.request(&json!({"request": "edit", "action": stale})),
        "revision.stale",
    );
    // Targets, scope and input the engine refuses.
    refused(
        &driver.edit(json!({"kind": "remove", "uid": "missing"})),
        "target.unknown",
    );
    refused(&driver.edit(paint(100, 0, "sand")), "scope.outside_view");
    // Every refusal names the state it left.
    let reply = driver.edit(paint(100, 0, "sand"));
    assert_eq!(reply["state"]["revision"], revision.as_str());
    assert_eq!(driver.revision(), revision);
    assert_eq!(layout.files("world"), original);
    assert!(layout.files("recovery").is_empty());
}

#[test]
fn warnings_with_hostile_world_text_are_escaped_in_replies() {
    // A new zone's display name, which the edit's notes quote.
    let hostile = "Camp\u{1b}[31m\u{202e}\u{2028}\u{200b}\"\\";
    let layout = Layout::new(|_| {});
    let mut driver = layout.open(None);
    let line = {
        let action = json!({"kind": "create_zone", "plane": "main", "zone": "camp",
            "name": hostile, "parent": null, "expected": driver.revision()});
        json!({"request": "edit", "action": action}).to_string()
    };
    let (replies, _) = driver.serve(format!("{line}\n").as_bytes());
    let raw = &replies[0];
    for character in ['\u{1b}', '\u{202e}', '\u{2028}', '\u{200b}'] {
        assert!(!raw.contains(character), "raw {character:?} in {raw}");
    }
    let reply = ok(common::reply(raw));
    let warnings = reply["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|warning| warning.as_str().unwrap().contains("Camp\u{1b}[31m\u{202e}")),
        "{reply}"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_failed_publication_blocks_the_run() {
    let layout = Layout::new(|_| {});
    let mut driver = layout.open(None);
    ok(driver.edit(move_marker(4, 2)));
    // The chunk's directory can no longer be written: publication fails
    // after the inverse was retained.
    let chunk = layout.path("world/planes/main/layers/0");
    fs::set_permissions(&chunk, fs::Permissions::from_mode(0o500)).unwrap();
    if !permissions_bind(&chunk) {
        return;
    }
    let failed = driver.edit(move_marker(5, 2));
    fs::set_permissions(&chunk, fs::Permissions::from_mode(0o700)).unwrap();
    refused(&failed, "publish.failed");
    assert_eq!(failed["engine"], "publish.failed");
    assert_eq!(failed["state"]["phase"], "blocked");
    // From then on every change is refused, with the engine's code beside
    // it.
    for request in ["undo", "redo"] {
        let reply = driver.simple(request);
        refused(&reply, "session.blocked");
        assert_eq!(reply["engine"], "session.blocked", "{request}");
        assert_eq!(reply["step"], Value::Null, "{request}");
    }
    refused(&driver.edit(move_marker(6, 2)), "session.blocked");
    assert_eq!(ok(driver.simple("status"))["state"]["phase"], "blocked");
    drop(driver);
    // Nor can the sandbox be started again: its recovery store has records.
    let restarted = Sandbox::open(
        &layout.path("world"),
        SourceRoot::new(&layout.path("recovery")),
        Actor::new(ACTOR).unwrap(),
        Layout::settings(None),
    );
    assert!(restarted.err().unwrap().0.contains("recovery"));
}

/// Whether a directory's write permission binds this process: as root it
/// does not, and there is nothing to test.
fn permissions_bind(directory: &std::path::Path) -> bool {
    let probe = directory.join("probe");
    if fs::write(&probe, b"").is_ok() {
        fs::remove_file(&probe).unwrap();
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).unwrap();
        eprintln!("skipped: permissions do not bind this process (root?)");
        return false;
    }
    true
}

#[test]
fn after_the_recovery_store_refuses_once_no_edit_can_succeed() {
    let layout = Layout::new(|_| {});
    let mut driver = layout.open(None);
    ok(driver.edit(move_marker(4, 2)));
    let before = layout.files("world");
    let recovery = layout.path("recovery");
    fs::set_permissions(&recovery, fs::Permissions::from_mode(0o500)).unwrap();
    if !permissions_bind(&recovery) {
        return;
    }
    let failed = driver.edit(move_marker(5, 2));
    fs::set_permissions(&recovery, fs::Permissions::from_mode(0o700)).unwrap();
    refused(&failed, "recovery.failed");
    assert_eq!(failed["engine"], "recovery.failed");
    // Not blocked: nothing was published and nothing stays prepared.
    assert_eq!(failed["state"]["phase"], "ready");
    assert_eq!(failed["state"]["undo"], 1);
    assert_eq!(layout.files("world"), before);
    // The store keeps refusing, even with its access restored: the runner
    // says so at once, for edits, undo and redo, and the status shows it.
    let again = driver.edit(move_marker(5, 2));
    refused(&again, "recovery.failed");
    assert_eq!(again["engine"], "recovery.failed");
    assert!(
        again["message"]
            .as_str()
            .unwrap()
            .contains("start a new sandbox"),
        "{again}"
    );
    assert_eq!(ok(driver.simple("status"))["recovery_failed"], true);
    refused(&driver.simple("undo"), "recovery.failed");
    refused(&driver.simple("redo"), "recovery.failed");
    assert_eq!(layout.files("world"), before);
}

#[test]
fn engine_and_runner_refusals_name_their_source() {
    let layout = Layout::new(|_| {});
    let mut driver = layout.open(None);
    let engine = driver.simple("undo");
    refused(&engine, "history.nothing_to_undo");
    assert_eq!(engine["engine"], "history.nothing_to_undo");
    let runner = driver.send("[]");
    refused(&runner, "request.invalid");
    assert_eq!(runner["engine"], Value::Null);
    assert_eq!(runner["step"], Value::Null);
    let codec = driver.edit(json!({"kind": "move"}));
    refused(&codec, "proposal.invalid");
    assert_eq!(codec["engine"], Value::Null);
    let unknown = driver.simple("accept");
    refused(&unknown, "request.unknown");
    assert_eq!(unknown["engine"], Value::Null);
}

#[test]
fn malformed_oversized_and_unknown_lines_each_get_one_refusal_and_serving_goes_on() {
    let layout = Layout::new(|_| {});
    let mut driver = layout.open(None);
    let oversized = format!(
        "{{\"request\":\"edit\",\"action\":{}}}",
        label(&"x".repeat(tilewright_editor_sandbox::MAXIMUM_REQUEST_BYTES))
    );
    let mut input = Vec::new();
    for line in [
        "not json",
        "",
        "[1]",
        "{\"request\":\"status\",}",
        "{\"request\":\"status\"} {}",
        "{\"request\":\"shell\"}",
        "{\"request\":\"submit\"}",
        "{\"request\":\"status\",\"path\":\"/etc\"}",
        "{\"request\":\"edit\",\"action\":{\"kind\":\"move\"}}",
        oversized.as_str(),
        "{\"request\":\"status\"}",
    ] {
        input.extend_from_slice(line.as_bytes());
        input.push(b'\n');
    }
    input.extend_from_slice(b"{\"request\":\"st\xffatus\"}\n{\"request\":\"status\"}");
    let (replies, log) = driver.serve(&input);
    let codes: Vec<Value> = replies
        .iter()
        .map(|line| {
            let reply = common::reply(line);
            if reply["ok"] == true {
                Value::Null
            } else {
                reply["code"].clone()
            }
        })
        .collect();
    assert_eq!(
        codes,
        [
            json!("request.parse"),
            json!("request.parse"),
            json!("request.invalid"),
            json!("request.parse"),
            json!("request.parse"),
            json!("request.unknown"),
            json!("request.unknown"),
            json!("request.invalid"),
            json!("proposal.invalid"),
            json!("request.too_large"),
            Value::Null,
            json!("request.not_utf8"),
            Value::Null,
        ]
    );
    assert_eq!(
        log.lines().count(),
        2,
        "the startup line and the oversized line: {log}"
    );
}

#[test]
fn an_edit_too_large_for_the_old_review_limit_publishes() {
    // `marker_1`'s label was too large for a complete review; the review
    // gate is gone, so the edit publishes.
    let layout = Layout::new(|world| {
        common::edit_json(world, "profile/schema/object.jsonc", |schema| {
            schema["fields"]["label"]["max_length"] = Value::from(80_000);
        });
        common::edit_json(world, "planes/main/layers/0/0_0.jsonc", |chunk| {
            chunk["objects"][0]["fields"]["label"] = Value::String("a\"".repeat(35_000));
        });
    });
    let original = layout.files("world");
    let mut driver = layout.open(None);
    let edit = ok(driver.edit(label(&"b".repeat(100))));
    assert_eq!(edit["state"]["undo"], 1);
    assert_ne!(layout.files("world"), original);
    assert_eq!(layout.files("recovery").len(), 1);
}

/// A stamp of `count` stones in a row from (0, 0): one note per object.
fn stamp(count: i64) -> Value {
    let objects: Vec<Value> = (0..count)
        .map(|dx| json!({"proto": "stone", "offset": [dx, 0]}))
        .collect();
    json!({"kind": "place_objects", "plane": "main", "layer": 0, "x": 0, "y": 0,
        "objects": objects})
}

#[test]
fn replies_over_the_cap_keep_the_first_warnings_and_count_the_rest() {
    let layout = Layout::new(|_| {});
    let full = {
        let mut driver = layout.open(None);
        ok(driver.edit(stamp(8)))
    };
    let notes = full["warnings"].as_array().unwrap().clone();
    assert!(notes.len() >= 8, "{full}");
    assert_eq!(full["warnings_omitted"], 0);
    let mut partial = 0;
    // From room for the fixed members only, up to room for everything.
    for cap in (4096..4096 + 2048).step_by(16) {
        let layout = Layout::new(|_| {});
        let mut driver = layout.open(None);
        driver.sandbox.set_reply_limit(cap);
        let line = {
            let mut action = stamp(8);
            action["expected"] = Value::from(driver.revision());
            json!({"request": "edit", "action": action}).to_string()
        };
        let (replies, _) = driver.serve(format!("{line}\n").as_bytes());
        assert!(replies[0].len() <= cap, "{cap}: {}", replies[0].len());
        let reply = ok(common::reply(&replies[0]));
        let kept = reply["warnings"].as_array().unwrap();
        let omitted = usize::try_from(reply["warnings_omitted"].as_u64().unwrap()).unwrap();
        assert_eq!(kept.len() + omitted, notes.len(), "{cap}");
        // What is kept is the start of the full list, in order. The uids
        // are drawn afresh in each sandbox, so only the count is compared.
        if omitted > 0 && !kept.is_empty() {
            partial += 1;
        }
    }
    assert!(partial > 0);
}

#[test]
fn a_sandbox_opens_only_on_provisioned_stores_with_an_agent_actor() {
    let open = |layout: &Layout, actor: &str, client: Option<&str>| {
        Sandbox::open(
            &layout.path("world"),
            SourceRoot::new(&layout.path("recovery")),
            Actor::new(actor).unwrap(),
            Layout::settings(client),
        )
        .map(|_| ())
        .map_err(|error| error.0)
    };
    let layout = Layout::new(|_| {});
    assert_eq!(open(&layout, ACTOR, None), Ok(()));
    for actor in ["human:tester", "editor:prototype", "agent:", "Agent:x"] {
        let error = open(&layout, actor, None).unwrap_err();
        assert!(error.contains("agent:<name>"), "{actor}: {error}");
    }
    assert!(open(&layout, ACTOR, Some(&"x".repeat(257))).is_err());
    assert!(open(&layout, ACTOR, Some("")).is_err());
    assert_eq!(open(&layout, ACTOR, Some(&"x".repeat(256))), Ok(()));
    // A recovery store that is not private, or already has records, as a
    // tree that was not freshly provisioned would.
    let shared = Layout::new(|_| {});
    fs::set_permissions(shared.path("recovery"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(open(&shared, ACTOR, None).unwrap_err().contains("recovery"));
    let used = Layout::new(|_| {});
    fs::write(used.path("recovery/inverse-0001.json"), b"{}").unwrap();
    assert!(open(&used, ACTOR, None).unwrap_err().contains("recovery"));
    // One process per store: a second runner on the same sandbox is
    // refused while the first holds it.
    let first = layout.open(None);
    assert!(open(&layout, ACTOR, None).is_err());
    drop(first);
    assert_eq!(open(&layout, ACTOR, None), Ok(()));
}

#[test]
fn a_stamp_reports_its_uids_as_a_list() {
    let layout = Layout::new(|_| {});
    let mut driver = layout.open(None);
    let published = ok(driver.edit(
        json!({"kind": "place_objects", "plane": "main", "layer": 0, "x": 2, "y": 2,
        "objects": [{"proto": "marker", "offset": [0, 0]}, {"proto": "stone", "offset": [1, -1]}]}),
    ));
    let placed: Vec<String> = published["applied"]["placed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|uid| uid.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(placed.len(), 2);
    assert!(placed.iter().all(|uid| uid.starts_with("o.")));
}

#[test]
fn with_an_edit_area_the_sandbox_edits_its_view_exactly_as_without_one() {
    // The sandbox's view is always the catalog's, which lies in every edit
    // area, so the area changes nothing here: the same rule as the desktop.
    for area in [json!("plane"), json!([0, 0, 16, 12])] {
        let layout = Layout::new(|world| {
            common::edit_json(world, "preview.jsonc", |catalog| {
                catalog["editing"]["area"] = area.clone();
            });
        });
        let mut driver = layout.open(None);
        ok(driver.edit(paint(2, 1, "sand")));
        refused(&driver.edit(paint(100, 0, "sand")), "scope.outside_view");
        refused(&driver.edit(paint(9, 1, "sand")), "scope.outside_view");
    }
}
