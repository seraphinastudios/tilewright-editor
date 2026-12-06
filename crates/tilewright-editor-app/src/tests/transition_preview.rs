// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The result preview of a terrain edit through real SDL pointer and key
//! events: while a brush stroke, a fill or a replace on the transitions'
//! terrain layer is previewed, the derived tiles it would change are
//! exactly those World's resolver changes once the edit is saved, for a
//! paint, a fill, a replace and an erase; they are ghosted and marked,
//! stale hand overrides are marked, a frame that cannot hold the ghosts
//! keeps the marks and says so, and the plan is built once per plan. Every
//! world is a temporary copy of the MIT neutral sample, changed as each
//! test says.
// Colours are copied, never computed, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::fixtures::edit_json;
use super::sculpt_mode::{drag, release};
use super::zones::{button, key, route};
use super::{BRUSH_WINDOW, acknowledge_ui, application_with_source, cell_pixel};
use crate::prototype::Application;
use crate::prototype::transition_view::{GHOSTS_OMITTED, transition_ghosts};
use crate::workspace_render::{
    OVERRIDE_MARK, TRANSITION_GHOST_TINT, TRANSITION_MARK, TRANSITION_REMOVED_TINT,
};
use crate::workspace_ui::Control;
use sdl3::{event::Event, keyboard::Keycode};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::Arc};
use tilewright_editor_preview::DerivedChange;
use tilewright_editor_ui::tools::TerrainRule;
use tilewright_scene::Quad;
use tilewright_source::World;

/// Pointer motion with no button held, as SDL reports a hover.
fn hover(at: [f32; 2]) -> Event {
    Event::MouseMotion {
        timestamp: 0,
        window_id: 7,
        which: 0,
        mousestate: sdl3::mouse::MouseState::from_sdl_state(0),
        x: at[0],
        y: at[1],
        xrel: 0.0,
        yrel: 0.0,
    }
}

/// The 1280x800 workspace on the sample changed by `prepare`, in Terrain
/// mode with a one-cell brush and `value` chosen on `floor`.
pub(super) fn terrain_application(
    prepare: impl FnOnce(&Path),
    value: &str,
) -> (tempfile::TempDir, Application) {
    use crate::workspace_ui::WorkspaceUi;
    let (temporary, mut app) = application_with_source(prepare);
    app.ui = WorkspaceUi::new(BRUSH_WINDOW, BRUSH_WINDOW);
    app.view.camera.width = BRUSH_WINDOW.0;
    app.view.camera.height = BRUSH_WINDOW.1;
    app.rebuild().unwrap();
    app.control(Control::Terrain).unwrap();
    choose(&mut app, value);
    app.tools
        .set_brush(tilewright_editor_ui::brush::Brush::default());
    acknowledge_ui(&mut app);
    (temporary, app)
}

/// Choose `value` on `floor`: a palette value, or `None` for the Empty row.
fn choose(app: &mut Application, value: &str) {
    if value.is_empty() {
        app.control(Control::ErasePalette("floor".into())).unwrap();
    } else {
        app.control(Control::Palette {
            grid: "floor".into(),
            prototype: value.into(),
        })
        .unwrap();
    }
}

/// Grant erasing on `floor`.
fn erasing(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["terrain"] =
            json!([{"grid": "floor", "values": ["grass", "sand"], "erase": true}]);
    });
}

/// Store a hand-placed `grass_edge_15` on `edge` at `(4, 1)`, beside the
/// sample's grass, where the rules draw a grass edge of their own.
fn with_override(root: &Path) {
    edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
        let mut rows = vec![".".repeat(32); 32];
        rows[1].replace_range(4..5, "o");
        chunk["terrain"]["edge"] = json!({"palette": {"o": "grass_edge_15"}, "rows": rows});
    });
}

/// The committed World.
fn committed(app: &Application) -> Arc<World> {
    app.session.history().document().world().clone()
}

/// Every ground layer's resolved tiles of one chunk.
type Resolved = Vec<Vec<Option<String>>>;

/// The derived tiles inside the view whose resolved tile differs between
/// `before` and the committed World now, in the preview's order.
fn differences(app: &Application, before: &World) -> Vec<DerivedChange> {
    let after = committed(app);
    let profile = before.profile();
    let transitions = profile.transitions.as_deref().unwrap();
    let terrain = transitions.terrain_layer();
    let bounds = app.view.bounds;
    let mut cache: BTreeMap<(bool, i64, i64), Resolved> = BTreeMap::new();
    let mut resolved = |world: &World, late: bool, cx: i64, cy: i64| {
        cache
            .entry((late, cx, cy))
            .or_insert_with(|| {
                let chunk = transitions.resolve_chunk(&world.planes()["main"], 0, cx, cy);
                (0..chunk.ground_layers())
                    .map(|g| {
                        (0..1024)
                            .map(|i| chunk.value(g, i).map(str::to_owned))
                            .collect()
                    })
                    .collect()
            })
            .clone()
    };
    let mut changes = Vec::new();
    for y in bounds[1]..bounds[1] + bounds[3] {
        for x in bounds[0]..bounds[0] + bounds[2] {
            let (cx, cy) = (x.div_euclid(32), y.div_euclid(32));
            let index = usize::try_from(y.rem_euclid(32) * 32 + x.rem_euclid(32)).unwrap();
            let old = resolved(before, false, cx, cy);
            let new = resolved(&after, true, cx, cy);
            for g in (0..profile.ground_layers.len()).filter(|&g| g != terrain) {
                if old[g][index] != new[g][index] {
                    changes.push(DerivedChange {
                        grid: profile.ground_layers[g].clone(),
                        at: [x, y],
                        before: old[g][index].clone(),
                        after: new[g][index].clone(),
                    });
                }
            }
        }
    }
    changes
}

/// The derived tiles the shown result preview changes.
fn previewed(app: &Application) -> Vec<DerivedChange> {
    app.transition_plan()
        .expect("a result preview")
        .preview
        .changes
        .clone()
}

/// The overlay quads of the frame the native loop would present now.
fn presented(app: &mut Application) -> Vec<Quad> {
    app.refresh_ui();
    let presentation = crate::prototype::workspace_presentation(app).unwrap();
    presentation
        .scene
        .quads()
        .iter()
        .filter(|quad| !quad.pickable && quad.layer == tilewright_scene::Layer::World)
        .copied()
        .collect()
}

fn count(quads: &[Quad], color: [f32; 4]) -> usize {
    quads.iter().filter(|quad| quad.color == color).count()
}

/// Brush `cells` with `value` (`""` erases), check the preview mid-stroke
/// and that it equals what the release saves.
fn brush(
    prepare: impl FnOnce(&Path),
    value: &str,
    cells: &[[i64; 2]],
) -> (tempfile::TempDir, Application, Vec<DerivedChange>) {
    let (temporary, mut app) = terrain_application(prepare, value);
    drag(&mut app, cells[0], &cells[1..]);
    let shown = presented(&mut app);
    let preview = previewed(&app);
    assert!(!preview.is_empty(), "the stroke changes derived tiles");
    let plan = app.transition_plan().unwrap();
    let (drawn, removed) = plan.counts();
    assert!(count(&shown, TRANSITION_GHOST_TINT) > 0 || drawn == 0);
    assert!(count(&shown, TRANSITION_REMOVED_TINT) > 0 || removed == 0);
    assert!(count(&shown, TRANSITION_MARK) > 0);
    let before = committed(&app);
    release(&mut app, *cells.last().unwrap()).unwrap();
    assert!(app.session.history().pending().is_none());
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(preview, differences(&app, &before));
    (temporary, app, preview)
}

#[test]
fn a_paint_stroke_previews_exactly_the_derived_tiles_its_release_changes() {
    // Sand across the grass: edges appear on the new sand and go from
    // the sand that loses its grass neighbour.
    let (_temporary, _app, preview) = brush(|_| {}, "sand", &[[3, 1], [3, 2], [3, 3]]);
    assert!(preview.iter().any(|change| change.after.is_some()));
    assert!(preview.iter().any(|change| change.after.is_none()));
    // Grass into the sand.
    let (_temporary, _app, preview) = brush(|_| {}, "grass", &[[5, 2], [6, 2]]);
    assert!(preview.iter().any(|change| change.after.is_some()));
}

#[test]
fn an_erase_previews_the_edges_that_disappear() {
    let (_temporary, mut app, preview) = brush(erasing, "", &[[3, 1], [3, 2], [3, 3]]);
    assert!(preview.iter().any(|change| change.after.is_none()));
    // One undo restores the World; the edges are back.
    let before = committed(&app);
    app.action(tilewright_editor_ui::Action::Undo).unwrap();
    assert_eq!(differences(&app, &before).len(), preview.len());
}

/// Hover `at` with `rule` and `value`, check the preview, click and check
/// it equals what the click saves.
fn fill(rule: TerrainRule, value: &str, at: [i64; 2]) -> Vec<DerivedChange> {
    let (_temporary, mut app) = terrain_application(|_| {}, value);
    app.control(Control::TerrainRule(rule)).unwrap();
    acknowledge_ui(&mut app);
    let pixel = cell_pixel(&mut app, at[0], at[1]);
    route(&mut app, &hover(pixel)).unwrap();
    let shown = presented(&mut app);
    let preview = previewed(&app);
    assert!(!preview.is_empty());
    assert!(count(&shown, TRANSITION_MARK) > 0);
    let before = committed(&app);
    route(&mut app, &button(true, pixel)).unwrap();
    route(&mut app, &button(false, pixel)).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(preview, differences(&app, &before));
    preview
}

#[test]
fn a_fill_and_a_replace_preview_exactly_the_derived_tiles_their_click_changes() {
    // The grass filled with sand: every grass edge goes.
    let preview = fill(TerrainRule::Fill, "sand", [1, 1]);
    assert!(preview.iter().all(|change| change.after.is_none()));
    // The sand replaced with grass.
    let preview = fill(TerrainRule::Replace, "grass", [5, 1]);
    assert!(preview.iter().any(|change| change.before.is_some()));
}

#[test]
fn a_stale_hand_override_in_the_area_is_marked() {
    // Sand beside it takes its grass neighbour away: the rules draw nothing
    // there after the edit, and the hand tile stays.
    let (_temporary, mut app) = terrain_application(with_override, "sand");
    drag(&mut app, [3, 0], &[[3, 1], [3, 2]]);
    let shown = presented(&mut app);
    let plan = app.transition_plan().unwrap();
    assert_eq!(plan.preview.overrides.len(), 1);
    assert_eq!(plan.preview.overrides[0].at, [4, 1]);
    assert!(count(&shown, OVERRIDE_MARK) > 0);
    let record = app.transition_frame().unwrap();
    assert_eq!(record["overrides"], 1);
    // Away from it, nothing is marked.
    route(&mut app, &key(Keycode::Escape)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 4], &[[1, 5]]);
    let shown = presented(&mut app);
    assert_eq!(count(&shown, OVERRIDE_MARK), 0);
}

/// Vertical stripes of grass and sand over the whole of chunk `[0, 0]`
/// and a 32 x 32 view: every sand tile draws a grass edge.
pub(super) fn stripes(root: &Path) {
    edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
        chunk["terrain"]["floor"] = json!({
            "palette": {"g": "grass", "s": "sand"},
            "rows": vec!["gs".repeat(16); 32],
        });
    });
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!([0, 0, 32, 32]);
    });
}

/// A 17 x 17 sand stroke pressed at (8, 8) on [`stripes`]: well over a
/// hundred ghost quads.
pub(super) fn striped_stroke() -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = terrain_application(stripes, "sand");
    app.tools.set_brush(tilewright_editor_ui::brush::Brush {
        shape: tilewright_editor_ui::brush::BrushShape::Square,
        radius: 8,
    });
    acknowledge_ui(&mut app);
    drag(&mut app, [8, 8], &[]);
    (temporary, app)
}

#[test]
fn a_frame_that_cannot_hold_the_ghosts_keeps_the_marks_and_says_so() {
    let (_temporary, mut app) = striped_stroke();
    let ghosts = transition_ghosts(&app).len();
    assert!(ghosts > 100, "{ghosts} ghost quads");
    let whole = presented_count(&mut app);
    assert!(!app.transitions.ghosts_omitted);
    assert!(!app.status_label().contains(GHOSTS_OMITTED));
    // Lower the limit until the ghosts give way: the marks and the cell
    // tint stay, and the status line says so. The words take room of
    // their own, so just below the whole frame every overlay gives way
    // first; the first limit that keeps the marks is lower.
    let mut found = None;
    for limit in (whole - ghosts..whole).rev() {
        app.frame_limits.maximum_quads = limit;
        let shown = presented(&mut app);
        if app.transitions.ghosts_omitted {
            found = Some(shown);
            break;
        }
    }
    let shown = found.expect("a limit that leaves out only the ghosts");
    assert!(!app.preview_omitted);
    assert_eq!(count(&shown, TRANSITION_GHOST_TINT), 0);
    assert_eq!(count(&shown, TRANSITION_REMOVED_TINT), 0);
    assert!(count(&shown, TRANSITION_MARK) > 0);
    assert!(count(&shown, crate::workspace_render::STROKE_PREVIEW_TINT) > 0);
    assert!(
        app.status_label().ends_with(GHOSTS_OMITTED),
        "{}",
        app.status_label()
    );
    assert_eq!(app.transition_frame().unwrap()["shown"], "marks");
    assert_eq!(app.transition_frame().unwrap()["reason"], "scene limits");
    // Room again: the ghosts are back.
    app.frame_limits = tilewright_scene::SceneLimits::default();
    let shown = presented(&mut app);
    assert!(!app.transitions.ghosts_omitted);
    assert!(count(&shown, TRANSITION_REMOVED_TINT) > 0);
    assert_eq!(app.transition_frame().unwrap()["shown"], "ghosts");
    assert!(app.transition_frame().unwrap().get("reason").is_none());
}

/// How many quads the frame the native loop would present now holds.
fn presented_count(app: &mut Application) -> usize {
    app.refresh_ui();
    crate::prototype::workspace_presentation(app)
        .unwrap()
        .scene
        .quads()
        .len()
}

#[test]
fn the_plan_is_built_once_per_plan() {
    let (_temporary, mut app) = terrain_application(|_| {}, "sand");
    drag(&mut app, [3, 1], &[[3, 2]]);
    presented(&mut app);
    app.status_label();
    // The press planned one cell, the drag two.
    let built = app.transitions.built.get();
    assert!(built >= 1);
    // Frames, the status line and a pointer move within the same cell
    // reuse it.
    presented(&mut app);
    app.status_label();
    let same = cell_pixel(&mut app, 3, 2);
    crate::prototype::native_stroke_motion(&mut app, same, true, BRUSH_WINDOW, BRUSH_WINDOW)
        .unwrap();
    presented(&mut app);
    assert_eq!(app.transitions.built.get(), built);
    // A cell that changes the plan builds one more.
    drag_on(&mut app, [3, 3]);
    presented(&mut app);
    assert_eq!(app.transitions.built.get(), built + 1);
}

/// Drag on to `cell` with the button held.
fn drag_on(app: &mut Application, cell: [i64; 2]) {
    let at = cell_pixel(app, cell[0], cell[1]);
    crate::prototype::native_stroke_motion(app, at, true, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
}

#[test]
fn no_result_preview_off_the_terrain_layer_or_without_transitions() {
    // Without transitions in the profile.
    let (_temporary, mut app) = terrain_application(
        |root| {
            edit_json(root, "profile/profile.jsonc", |profile| {
                profile.as_object_mut().unwrap().remove("transitions");
            });
        },
        "sand",
    );
    drag(&mut app, [3, 1], &[[3, 2]]);
    presented(&mut app);
    assert!(app.transition_plan().is_none());
    assert!(app.transition_frame().is_none());
    // On the grid transitions draw into.
    let (_temporary, mut app) = terrain_application(
        |root| {
            edit_json(root, "preview.jsonc", |catalog| {
                catalog["editing"]["terrain"] = json!([
                    {"grid": "floor", "values": ["grass", "sand"]},
                    {"grid": "edge", "values": ["grass_edge_15"]},
                ]);
            });
        },
        "sand",
    );
    app.control(Control::Palette {
        grid: "edge".into(),
        prototype: "grass_edge_15".into(),
    })
    .unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 1], &[[5, 2]]);
    presented(&mut app);
    assert!(app.tools.stroke().is_some());
    assert!(app.transition_plan().is_none());
}

#[test]
fn a_resize_rebuilds_the_plan_from_the_new_scene() {
    use crate::workspace_ui::WorkspaceUi;
    let (_temporary, mut app) = terrain_application(|_| {}, "sand");
    app.control(Control::TerrainRule(TerrainRule::Fill))
        .unwrap();
    acknowledge_ui(&mut app);
    let pixel = cell_pixel(&mut app, 1, 1);
    route(&mut app, &hover(pixel)).unwrap();
    presented(&mut app);
    let built = app.transitions.built.get();
    let before = app.transition_plan().unwrap().marks.clone();
    // A resize prepares the scene again at the same frame generation.
    let frame = app.view.frame_revision;
    app.ui = WorkspaceUi::new((720, 480), (720, 480));
    app.view.camera.width = 720;
    app.view.camera.height = 480;
    app.reflow().unwrap();
    assert_eq!(frame, app.view.frame_revision);
    acknowledge_ui(&mut app);
    let moved = cell_pixel(&mut app, 1, 1);
    route(&mut app, &hover(moved)).unwrap();
    presented(&mut app);
    assert_eq!(app.transitions.built.get(), built + 1);
    let plan = app.transition_plan().unwrap();
    let overrides = plan
        .preview
        .overrides
        .iter()
        .map(|stale| stale.at)
        .collect();
    let fresh = crate::workspace_render::transition_marks(
        &app.prepared,
        &plan.preview.changed_tiles(),
        &overrides,
        crate::prototype::cell_shape(&app),
    );
    assert_eq!(plan.marks, fresh);
    assert_ne!(plan.marks, before, "the marks moved with the view");
}

#[test]
fn longer_status_words_never_leave_a_false_status_line() {
    use super::compose_candidates::laid_out;
    let (_temporary, mut app) = striped_stroke();
    // The marks-only frame (candidate 1) with the plain status line, and
    // with the words that say the ghosts are left out.
    let (plain, reserved, _) = laid_out(&mut app, (false, false));
    let (worded, _, _) = laid_out(&mut app, (false, true));
    let marks_plain = plain[1].0.scene.quads().len();
    let marks_worded = worded[1].0.scene.quads().len();
    assert!(marks_worded > marks_plain, "the words take quads");
    assert!(plain[0].0.scene.quads().len() > marks_plain);
    // At a limit the marks-only frame meets with the plain line but not
    // with its words, the frame falls to the bare one, and the status line
    // and the evidence say so, not that the tiles are marked.
    laid_out(&mut app, (false, false));
    let limit = marks_plain + reserved;
    app.frame_limits.maximum_quads = limit;
    let shown = crate::prototype::workspace_presentation(&mut app).unwrap();
    assert!(app.preview_omitted);
    assert!(!app.transitions.ghosts_omitted);
    let status = app.status_label();
    assert!(!status.contains(GHOSTS_OMITTED), "{status}");
    assert!(status.ends_with(" Too many cells to preview."), "{status}");
    let record = app.transition_frame().unwrap();
    assert_eq!(record["shown"], "none");
    assert_eq!(record["reason"], "scene limits");
    // The presented frame itself is the bare one laid out with that line,
    // not one whose status line still says the tiles are marked.
    let (bare, _, laid) = laid_out(&mut app, (true, false));
    assert_eq!(laid, status);
    let bare = bare.last().unwrap().0.scene.quads().to_vec();
    assert_eq!(shown.scene.quads(), bare.as_slice());
    // The next frame at the same limit is the same: the line is stable.
    app.frame_limits.maximum_quads = limit;
    let again = crate::prototype::workspace_presentation(&mut app).unwrap();
    assert!(app.preview_omitted);
    assert_eq!(app.status_label(), status);
    assert_eq!(again.scene.quads(), bare.as_slice());
}
