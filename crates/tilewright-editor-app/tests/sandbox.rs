// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The whole loop with the binary: `tools/provision-sandbox.py` makes a
//! sandbox from a copy of the neutral fixture and starts the runner in
//! it; a script drives the runner over its standard input and output,
//! editing steps in the sandbox's copy; what it published stays in that
//! copy, for a person to review as a difference, and the source tree is
//! untouched. A second run does the same in a sandbox that is a git
//! worktree of a repository made at test time, where `git status` and
//! `git diff` show what the agent published.
//!
//! The provisioner refuses volatile storage: run with
//! `TILEWRIGHT_CHECKED_TEST_ROOT` (or `TMPDIR`) on persistent local
//! storage, as CI and `tools/validate.sh` do.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use tilewright_editor_testkit::fixture_world;

const AGENT: &str = "agent:e2e";
const LABEL: &str = "e2e client \u{1b}[31m\u{202e}";
const HOSTILE: &str = "Sign \u{1b}]0;title\u{7} \u{202e}desrever \"q\" \\ <b>";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("tilewright-sandbox-e2e-")
        .tempdir_in(
            std::env::var_os("TILEWRIGHT_CHECKED_TEST_ROOT")
                .map_or_else(std::env::temp_dir, PathBuf::from),
        )
        .unwrap()
}

fn copy_tree(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Every entry of a tree by relative path: file bytes, or `None` for a
/// directory.
fn tree(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                pending.push(path);
                found.insert(relative, None);
            } else {
                found.insert(relative, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    found
}

/// The runner, through the provisioner, and its two streams.
struct Runner {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Runner {
    fn start(source: &Path, parent: &Path) -> Self {
        Self::start_with(&[OsStr::new("--world"), source.as_os_str()], parent)
    }
    /// The provisioner with `world` (`--world` or the git options).
    fn start_with(world: &[&OsStr], parent: &Path) -> Self {
        let mut child = Command::new("python3")
            .arg("-I")
            .arg(repository().join("tools/provision-sandbox.py"))
            .args(world)
            .arg("--destination-parent")
            .arg(parent)
            .args(["--actor", AGENT, "--client-label", LABEL, "--editor"])
            .arg(env!("CARGO_BIN_EXE_tilewright-editor"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
        }
    }
    /// One request, and its one reply line, checked and parsed.
    fn send(&mut self, request: &Value) -> Value {
        writeln!(self.input, "{request}").unwrap();
        self.input.flush().unwrap();
        let mut line = String::new();
        let read = self.output.read_line(&mut line).unwrap();
        assert!(
            read > 0,
            "the runner ended; is the test root on persistent storage? {request}"
        );
        let line = line.strip_suffix('\n').unwrap();
        assert!(
            !line
                .chars()
                .any(|character| character < ' ' || character == '\u{202e}'),
            "unescaped text in {line}"
        );
        serde_json::from_str(line).unwrap()
    }
    fn ok(&mut self, request: &Value) -> Value {
        let reply = self.send(request);
        assert_eq!(reply["ok"], true, "{request} {reply}");
        reply
    }
    fn simple(&mut self, request: &str) -> Value {
        self.ok(&json!({ "request": request }))
    }
    fn revision(&mut self) -> String {
        self.simple("status")["state"]["revision"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    fn edit(&mut self, mut action: Value) -> Value {
        action["expected"] = Value::from(self.revision());
        self.send(&json!({"request": "edit", "action": action}))
    }
    /// An edit, published into the sandbox copy at once.
    fn step(&mut self, action: Value) -> Value {
        let edit = self.edit(action);
        assert_eq!(edit["ok"], true, "{edit}");
        assert_eq!(
            edit["state"]["revision"], edit["applied"]["after"],
            "{edit}"
        );
        assert_eq!(edit["state"]["phase"], "ready", "{edit}");
        edit
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_sandbox_run_edits_only_its_own_copy() {
    let scratch = scratch();
    let root = scratch.path();
    let fixture = tree(&fixture_world("prototype-neutral"));
    let source = root.join("source");
    copy_tree(&fixture_world("prototype-neutral"), &source);
    // A scatter palette in the source catalog, so a scatter step can be
    // made.
    let catalog_path = source.join("preview.jsonc");
    let mut catalog: Value =
        serde_json::from_slice(&std::fs::read(&catalog_path).unwrap()).unwrap();
    catalog["editing"]["palettes"] = json!([{"name": "speckle", "grid": "floor",
        "entries": [{"value": "grass", "weight": 3}, {"value": "sand", "weight": 1}]}]);
    std::fs::write(&catalog_path, serde_json::to_vec_pretty(&catalog).unwrap()).unwrap();
    let original = tree(&source);
    let parent = root.join("sandboxes");
    std::fs::create_dir(&parent).unwrap();

    let mut runner = Runner::start(&source, &parent);
    let status = runner.simple("status");
    assert_eq!(status["actor"], AGENT);
    assert_eq!(status["client"], LABEL);
    let base = status["state"]["revision"].as_str().unwrap().to_owned();
    runner.step(json!({"kind": "move", "uid": "marker_1", "x": 4, "y": 2}));
    // A hostile label is published like any other value (the copy holds
    // it, checked below); the reply stays one escaped line.
    runner
        .step(json!({"kind": "set_field", "uid": "marker_1", "field": "label", "value": HOSTILE}));
    // A missing grant: stone is not a floor value the catalog grants.
    let refused = runner.edit(json!({"kind": "paint", "plane": "main", "layer": 0,
        "grid": "floor", "x": 0, "y": 0, "proto": "stone"}));
    assert_eq!(refused["code"], "grant.missing", "{refused}");
    runner.step(
        json!({"kind": "paint_stroke", "plane": "main", "layer": 0, "grid": "floor",
        "cells": [[0, 1], [1, 1]], "proto": "sand"}),
    );
    let placed = runner.step(
        json!({"kind": "place", "plane": "main", "layer": 0, "x": 2, "y": 2, "proto": "stone"}),
    );
    let assigned = placed["applied"]["placed"].as_str().unwrap().to_owned();
    runner.step(
        json!({"kind": "create_zone", "plane": "main", "zone": "camp", "name": "Camp",
        "parent": null}),
    );
    runner
        .step(json!({"kind": "create_anchor", "plane": "main", "anchor": "camp", "x": 2, "y": 2}));
    // An undo and a redo, each published at once; `cancel` and `accept`
    // are no requests any more.
    for gone in ["cancel", "accept", "review"] {
        let unknown = runner.send(&json!({ "request": gone }));
        assert_eq!(unknown["code"], "request.unknown", "{unknown}");
    }
    assert_eq!(runner.simple("undo")["state"]["undo"], 5);
    assert_eq!(runner.simple("redo")["state"]["undo"], 6);
    runner.step(json!({"kind": "set_portal", "uid": "gate_west",
        "target": {"kind": "anchor", "plane": "main", "anchor": "camp"}}));
    // A fill.
    runner.step(
        json!({"kind": "fill_terrain", "plane": "main", "layer": 0, "grid": "floor",
        "x": 2, "y": 0, "proto": "sand", "contiguous": true}),
    );
    // A scatter, with its palette name and seed.
    runner.step(
        json!({"kind": "scatter_terrain", "plane": "main", "layer": 0, "grid": "floor",
        "cells": [[0, 0], [0, 1], [1, 0], [1, 1], [2, 0], [2, 1]], "palette": "speckle", "seed": 1234}),
    );
    // The status the run ends with: every published step, the operator's
    // label, the receipt's digest and the binary's own version.
    let status = runner.simple("status");
    assert_eq!(status["state"]["undo"], 9);
    assert_ne!(status["state"]["revision"], base.as_str());
    assert!(status.get("proposals").is_none(), "{status}");
    let receipt_digest = status["receipt"].as_str().unwrap().to_owned();
    let editor = status["editor"].as_str().unwrap().to_owned();
    // `submit` is no request any more.
    let unknown = runner.send(&json!({"request": "submit"}));
    assert_eq!(unknown["code"], "request.unknown", "{unknown}");
    runner.simple("quit");
    drop(runner.input);
    let status = runner.child.wait().unwrap();
    let mut stderr = String::new();
    std::io::Read::read_to_string(&mut runner.child.stderr.take().unwrap(), &mut stderr).unwrap();
    assert!(status.success(), "{stderr}");
    // The provisioner's notice and the runner's ready line, escaped.
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{stderr}");
    assert!(!stderr.contains('\u{1b}'));
    let notice: Value =
        serde_json::from_str(lines[0].strip_prefix("tilewright sandbox: ").unwrap()).unwrap();
    assert!(lines[1].starts_with("tilewright-editor sandbox: ready actor=agent:e2e revision="));
    let sandbox = PathBuf::from(notice["sandbox"].as_str().unwrap());
    assert_eq!(sandbox.parent().unwrap(), parent);
    let receipt = std::fs::read(sandbox.join("provision.json")).unwrap();
    let digest = tilewright_editor_document::revision_hex(&sha256(&receipt));
    assert_eq!(status_receipt(&notice), digest);
    assert_eq!(receipt_digest, digest);
    // The version the binary reports for itself, as `version` prints it.
    let version = Command::new(env!("CARGO_BIN_EXE_tilewright-editor"))
        .arg("version")
        .output()
        .unwrap()
        .stdout;
    let version = String::from_utf8(version).unwrap();
    assert_eq!(Some(editor.as_str()), version.split_whitespace().nth(1));

    // The sandbox holds its receipt and its two directories. What the agent
    // published stays in its world copy, for a person to review as a
    // difference against the source; recovery holds one inverse per
    // published change, Undo and Redo included.
    let entries: Vec<String> = tree(&sandbox)
        .into_keys()
        .filter(|path| !path.contains('/'))
        .collect();
    assert_eq!(entries, ["provision.json", "recovery", "world"]);
    assert_eq!(tree(&sandbox.join("recovery")).len(), 11);
    // The source was copied, never written.
    assert_eq!(tree(&source), original);
    let edited = tree(&sandbox.join("world"));
    assert_ne!(edited, original);
    let placed_in = edited
        .iter()
        .filter_map(|(path, bytes)| Some((path, String::from_utf8(bytes.clone()?).ok()?)))
        .filter(|(_, text)| text.contains(assigned.as_str()))
        .count();
    assert_eq!(placed_in, 1, "the placed object is in the copy once");
    assert!(
        edited
            .values()
            .filter_map(|bytes| String::from_utf8(bytes.clone()?).ok())
            .any(|text| text.contains("desrever")),
        "the hostile label is in the copy"
    );
    // The fixture itself was never touched.
    assert_eq!(tree(&fixture_world("prototype-neutral")), fixture);
}

/// git for the test's own repository: none of the person's configuration.
fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(arguments)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_worktree_sandbox_run_leaves_its_change_in_git() {
    let scratch = scratch();
    let root = scratch.path();
    // A content repository made here: the neutral fixture at
    // content/world, and a file beside it.
    let content = root.join("content-repository");
    let world = content.join("content/world");
    copy_tree(&fixture_world("prototype-neutral"), &world);
    std::fs::write(content.join("README"), "readme\n").unwrap();
    git(
        root,
        &["init", "-q", "-b", "main", content.to_str().unwrap()],
    );
    git(&content, &["add", "-A"]);
    git(&content, &["commit", "-q", "-m", "fixture"]);
    let base = git(&content, &["rev-parse", "HEAD"]).trim().to_owned();
    let refs = git(
        &content,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    );
    let original = tree(&content.join("content"));
    let parent = root.join("sandboxes");
    std::fs::create_dir(&parent).unwrap();

    let mut runner = Runner::start_with(
        &[
            OsStr::new("--repository"),
            content.as_os_str(),
            OsStr::new("--base"),
            OsStr::new("main"),
            OsStr::new("--world-path"),
            OsStr::new("content/world"),
        ],
        &parent,
    );
    runner.step(json!({"kind": "move", "uid": "marker_1", "x": 4, "y": 2}));
    let placed = runner.step(
        json!({"kind": "place", "plane": "main", "layer": 0, "x": 2, "y": 2, "proto": "stone"}),
    );
    let assigned = placed["applied"]["placed"].as_str().unwrap().to_owned();
    runner
        .step(json!({"kind": "create_anchor", "plane": "main", "anchor": "camp", "x": 2, "y": 2}));
    assert_eq!(runner.simple("undo")["state"]["undo"], 2);
    let status = runner.simple("status");
    assert_eq!(status["state"]["undo"], 2);
    runner.simple("quit");
    drop(runner.input);
    let exit = runner.child.wait().unwrap();
    let mut stderr = String::new();
    std::io::Read::read_to_string(&mut runner.child.stderr.take().unwrap(), &mut stderr).unwrap();
    assert!(exit.success(), "{stderr}");
    let notice: Value = serde_json::from_str(
        stderr
            .lines()
            .next()
            .unwrap()
            .strip_prefix("tilewright sandbox: ")
            .unwrap(),
    )
    .unwrap();
    let sandbox = PathBuf::from(notice["sandbox"].as_str().unwrap());
    let receipt: Value =
        serde_json::from_slice(&std::fs::read(sandbox.join("provision.json")).unwrap()).unwrap();
    assert_eq!(receipt["format"], "tilewright.sandbox-provision/2");
    assert_eq!(receipt["git"]["base"], base.as_str());
    assert_eq!(receipt["git"]["world_path"], "content/world");
    let branch = receipt["git"]["branch"].as_str().unwrap().to_owned();
    assert!(branch.starts_with("agent/e2e/"), "{branch}");
    let entries: Vec<String> = tree(&sandbox)
        .into_keys()
        .filter(|path| !path.contains('/'))
        .collect();
    assert_eq!(entries, ["checkout", "provision.json", "recovery"]);

    // git shows what was published, and only that: modified files in the
    // world, nothing untracked, nothing outside it, nothing committed.
    let checkout = sandbox.join("checkout");
    assert_eq!(git(&checkout, &["rev-parse", "HEAD"]).trim(), base);
    let changed = git(
        &checkout,
        &["status", "--porcelain", "--untracked-files=all"],
    );
    assert!(!changed.is_empty());
    for line in changed.lines() {
        assert!(line.starts_with(" M content/world/"), "{changed}");
    }
    // The index is the base commit's: nothing is staged.
    assert_eq!(git(&checkout, &["diff", "--cached", "--name-only"]), "");
    let diff = git(&checkout, &["diff", "--no-ext-diff", "--no-color"]);
    assert_eq!(
        diff.lines()
            .filter(|line| line.starts_with('+') && line.contains(assigned.as_str()))
            .count(),
        1,
        "{diff}"
    );
    assert!(
        !diff.contains("\"camp\""),
        "the undone anchor is not in the diff: {diff}"
    );

    // The source repository: its files, its branch and its other refs are
    // as they were; it gained the sandbox's branch at the base.
    assert_eq!(tree(&content.join("content")), original);
    assert_eq!(
        git(
            &content,
            &["status", "--porcelain", "--untracked-files=all"]
        ),
        ""
    );
    assert_eq!(
        git(&content, &["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/main"
    );
    let mut expected: Vec<String> = refs.lines().map(str::to_owned).collect();
    expected.push(format!("refs/heads/{branch} {base}"));
    expected.sort();
    let mut now: Vec<String> = git(
        &content,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    )
    .lines()
    .map(str::to_owned)
    .collect();
    now.sort();
    assert_eq!(now, expected);
}

fn status_receipt(notice: &Value) -> String {
    notice["receipt_sha256"].as_str().unwrap().to_owned()
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes).into()
}
