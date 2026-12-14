// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Animation playback in the view (ADR 0023), through real SDL pointer
//! events on the CPU scene path: the playback rows after the View row,
//! the timed redraw (playing by default, never while paused or still, at
//! most about 60 a second), pause, single-step and scrub. The world is a
//! temporary copy of the MIT neutral sample whose grass alternates with
//! sand and whose lamp runs through lamp, gate and marker art. Playback
//! is view state only: nothing is ever written.
use super::acknowledge_ui;
use super::fixtures::edit_json;
use super::stamps::press_widget;
use super::zones::{button, route, sidebar_texts, zone_application};
use crate::prototype::Application;
use crate::prototype::animation_view::{
    Playback, STEP_NONE, STEP_ROW, play_row, playback_status, scrub_row, seconds,
};
use crate::workspace_ui::Control;
use std::path::Path;
use std::time::{Duration, Instant};
use tilewright_editor_preview::MINIMUM_REDRAW_MILLIS;

/// Grass and sand for 100 ms each, every cell in step; the lamp's own art
/// for 300 ms, then gate and marker for 50 ms each, ping-ponging: 400 ms
/// per pass through, 450 per turn.
fn animated(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        for entry in catalog["prototypes"].as_array_mut().unwrap() {
            if entry["proto"] == "grass" {
                entry["animation"] =
                    serde_json::json!({"frames": ["grass", "sand"], "millis": 100, "sync": true});
            }
            if entry["proto"] == "lamp" {
                entry["animation"] = serde_json::json!({"frames": [
                    {"resource": "lamp", "millis": 300}, "gate", "marker"],
                    "millis": 50, "mode": "ping_pong"});
            }
        }
    });
}

fn files(root: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            } else {
                found.push((entry.path(), std::fs::read(entry.path()).unwrap()));
            }
        }
    }
    found.sort();
    found
}

/// A real press and release at physical pixel `point`.
fn press_at(app: &mut Application, point: [f32; 2]) -> Result<(), String> {
    acknowledge_ui(app);
    let down = route(app, &button(true, point));
    route(app, &button(false, point)).unwrap();
    down
}

/// The scrub row's bounds, `[x, y, width, height]` in physical pixels.
fn scrub_bounds(app: &mut Application) -> [u32; 4] {
    app.refresh_ui();
    let bounds = app
        .ui
        .widgets
        .iter()
        .find(|widget| widget.control == Some(Control::AnimationScrub))
        .unwrap()
        .bounds;
    [bounds.x, bounds.y, bounds.width, bounds.height]
}

#[test]
fn the_playback_rows_follow_the_view_row_only_while_something_animates() {
    // The sample animates nothing: no playback rows.
    let (_still, mut still) = zone_application(|_| {});
    assert!(
        !sidebar_texts(&mut still)
            .iter()
            .any(|text| text.starts_with("Animation:"))
    );
    assert!(!still.tick_playback(Instant::now() + Duration::from_secs(5)));

    let (temporary, mut app) = zone_application(animated);
    let before = files(temporary.path());
    let texts = sidebar_texts(&mut app);
    // A top-down view has no View row: right after the Layers row.
    let layers = texts
        .iter()
        .position(|text| text.starts_with("Layers:"))
        .unwrap();
    assert_eq!(texts[layers + 1], play_row(true, 0));
    assert_eq!(texts[layers + 2], STEP_ROW);
    // The span is the longest period, the lamp's ping-pong turn.
    assert_eq!(texts[layers + 3], scrub_row(0, 450));
    assert_eq!(play_row(true, 1_250), "Animation: playing, 1.25 s");
    assert_eq!(play_row(false, 50), "Animation: paused at 0.05 s");
    assert_eq!(scrub_row(500, 450), "Scrub: 0.05 s of 0.45 s (click along)");
    assert_eq!(seconds(61_009), "61.00 s");
    assert_eq!(files(temporary.path()), before);
}

#[test]
fn a_playing_view_is_drawn_again_when_its_next_frame_is_due() {
    let (temporary, mut app) = zone_application(animated);
    let before = files(temporary.path());
    let prepared = app.prepared_scenes;
    let start = Instant::now();
    let after = |millis: u64| start + Duration::from_millis(millis);
    // The first turn starts the clock; nothing is due before the first
    // frame change of the view (the grass's at 100 ms at the latest), nor
    // before the rate cap.
    assert!(!app.tick_playback(start));
    let first = app.prepared.next_change(0).unwrap();
    assert!(first <= 100);
    let due = first.max(MINIMUM_REDRAW_MILLIS);
    assert!(!app.tick_playback(after(due - 1)));
    assert_eq!(app.prepared.clock_millis(), 0);
    assert!(app.tick_playback(after(due)));
    assert_eq!(
        (app.prepared.clock_millis(), app.view.clock_millis),
        (due, due)
    );
    // Never sooner than the rate cap after the last redraw.
    let drawn = due;
    let next = app.prepared.next_change(drawn).unwrap();
    let due = next.max(drawn + MINIMUM_REDRAW_MILLIS);
    assert!(!app.tick_playback(after(due - 1)));
    assert!(app.tick_playback(after(due + 3)));
    assert_eq!(app.prepared.clock_millis(), due + 3);
    // The rows say the clock drawn.
    assert!(sidebar_texts(&mut app).contains(&play_row(true, due + 3)));
    // Redraws compile the view again; they never prepare it.
    assert_eq!(app.prepared_scenes, prepared);
    // Paused, never.
    let paused = due + 10;
    app.toggle_playback(after(paused)).unwrap();
    assert_eq!(app.status_label(), playback_status(false, paused));
    assert_eq!(app.prepared.clock_millis(), paused);
    for millis in [paused + 1, paused + 500, 10_000] {
        assert!(!app.tick_playback(after(millis)));
    }
    // Playing again from where it paused, whatever time passed.
    app.toggle_playback(after(20_000)).unwrap();
    assert_eq!(app.status_label(), playback_status(true, paused));
    let next = app.prepared.next_change(paused).unwrap();
    let due = next.max(paused + MINIMUM_REDRAW_MILLIS);
    assert!(app.tick_playback(after(20_000 + due - paused)));
    assert_eq!(app.prepared.clock_millis(), due);
    assert_eq!(files(temporary.path()), before);
}

#[test]
fn the_rows_pause_step_and_scrub_and_write_nothing() {
    let (temporary, mut app) = zone_application(animated);
    let before = files(temporary.path());
    // Pause.
    press_widget(&mut app, &Control::AnimationPlay).unwrap();
    assert!(!app.playback.playing);
    assert!(sidebar_texts(&mut app).contains(&play_row(false, 0)));
    // Each step goes to the next frame change of the animations drawn.
    let mut clock = 0;
    for _ in 0..4 {
        let next = app.prepared.next_change(clock).unwrap();
        press_widget(&mut app, &Control::AnimationStep).unwrap();
        assert_eq!(app.prepared.clock_millis(), next);
        assert_eq!(app.status_label(), playback_status(false, next));
        clock = next;
    }
    assert!(!app.playback.playing);
    // A step while playing pauses too.
    press_widget(&mut app, &Control::AnimationPlay).unwrap();
    assert!(app.playback.playing);
    press_widget(&mut app, &Control::AnimationStep).unwrap();
    assert!(!app.playback.playing);
    // Scrub: a click along the row sets that fraction of 450 ms.
    let [x, y, width, height] = scrub_bounds(&mut app);
    #[allow(clippy::cast_precision_loss)]
    let at = |fraction: f32| [x as f32 + fraction * width as f32, (y + height / 2) as f32];
    press_at(&mut app, at(0.0)).unwrap();
    assert_eq!(app.prepared.clock_millis(), 0);
    press_at(&mut app, at(0.5)).unwrap();
    let half = app.prepared.clock_millis();
    assert!((220..=230).contains(&half), "{half}");
    assert_eq!(app.status_label(), playback_status(false, half));
    assert!(sidebar_texts(&mut app).contains(&scrub_row(half, 450)));
    // The frame drawn is the one at that clock: the same scene a fresh
    // preparation at that clock gives.
    let fresh = tilewright_editor_preview::prepare(
        app.session.world(),
        app.session.catalog(),
        app.session.resources(),
        &app.view,
        tilewright_editor_preview::PreviewLimits::default(),
    )
    .unwrap();
    assert_eq!(fresh.scene, app.prepared.scene);
    assert_eq!(files(temporary.path()), before);
}

#[test]
fn a_step_with_nothing_left_to_change_says_so() {
    // Grass that plays once, then holds on sand; nothing else animates.
    let (_temporary, mut app) = zone_application(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            for entry in catalog["prototypes"].as_array_mut().unwrap() {
                if entry["proto"] == "grass" {
                    entry["animation"] = serde_json::json!({"frames": ["grass", "sand"],
                        "millis": 40, "mode": "once"});
                }
            }
        });
    });
    press_widget(&mut app, &Control::AnimationStep).unwrap();
    assert_eq!(app.prepared.clock_millis(), 40);
    press_widget(&mut app, &Control::AnimationStep).unwrap();
    assert_eq!(app.status_label(), STEP_NONE);
    assert_eq!(app.prepared.clock_millis(), 40);
    // Held on its last frame, a playing view has nothing to draw again.
    press_widget(&mut app, &Control::AnimationPlay).unwrap();
    let start = Instant::now();
    assert!(!app.tick_playback(start));
    assert!(!app.tick_playback(start + Duration::from_mins(1)));
}

#[test]
fn the_scripted_demonstration_starts_paused_at_0() {
    let paused = Playback::paused();
    assert!(!paused.playing);
    assert_eq!(paused.at(Instant::now() + Duration::from_secs(9)), 0);
    let playing = Playback::default();
    assert!(playing.playing);
    // Until the first turn of the loop, the clock has not started.
    assert_eq!(playing.at(Instant::now() + Duration::from_secs(9)), 0);
}

/// Starts the clock at `start` and ticks once a second later, when a
/// frame change is due: the view is retimed.
fn tick_a_second_later(app: &mut Application, start: Instant) {
    assert!(!app.tick_playback(start));
    let prepared = app.prepared_scenes;
    assert!(app.tick_playback(start + Duration::from_secs(1)));
    assert_eq!(app.prepared.clock_millis(), 1_000);
    assert_eq!(app.prepared_scenes, prepared);
}

#[test]
fn a_timed_redraw_keeps_a_running_stroke_a_draft_and_a_portal_step() {
    // A brush stroke in Terrain mode, pressed and not yet released.
    let (_brush, mut app) = super::brush_application_with(animated);
    let start = super::cell_pixel(&mut app, 0, 1);
    acknowledge_ui(&mut app);
    crate::prototype::native_pointer(&mut app, start, super::BRUSH_WINDOW, super::BRUSH_WINDOW)
        .unwrap();
    assert!(app.tools.stroke().is_some());
    tick_a_second_later(&mut app, Instant::now());
    assert!(app.tools.stroke().is_some());
    // A portal step, then a text draft.
    let (_temporary, mut app) = super::delete_application(animated);
    app.select_object("gate_west").unwrap();
    app.control(Control::PortalPick).unwrap();
    assert!(app.tools.portal_picking());
    let start = Instant::now();
    tick_a_second_later(&mut app, start);
    assert!(app.tools.portal_picking());
    app.control(Control::CancelDraft).unwrap();
    app.select_object("marker_1").unwrap();
    app.control(Control::Field("label".into())).unwrap();
    assert_eq!(app.tools.draft_text(), Some("Trail marker"));
    assert!(app.tick_playback(start + Duration::from_secs(2)));
    assert_eq!(app.prepared.clock_millis(), 2_000);
    assert_eq!(app.tools.draft_text(), Some("Trail marker"));
}

#[test]
fn a_timed_redraw_rebuilds_the_terrain_preview_only_when_the_drawn_quads_change() {
    // Grass and sand every 100 ms; a marker of stone art for a second,
    // then its own taller art for a second, every marker in step.
    let (_temporary, mut app) = super::brush_application_with(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            for entry in catalog["prototypes"].as_array_mut().unwrap() {
                if entry["proto"] == "grass" {
                    entry["animation"] = serde_json::json!({"frames": ["grass", "sand"],
                        "millis": 100, "sync": true});
                }
                if entry["proto"] == "marker" {
                    entry["animation"] = serde_json::json!({"frames": ["stone", "marker"],
                        "millis": 1000, "sync": true});
                }
            }
        });
    });
    // Zoomed in, with the camera where the viewport's edge cuts the
    // marker's taller frame and leaves its shorter one wholly outside: the
    // marker's frame then decides which quads are drawn.
    let identities = |prepared: &tilewright_editor_preview::PreparedPreview| -> Vec<_> {
        prepared
            .scene
            .quads()
            .iter()
            .map(|quad| (quad.semantic_id, quad.part))
            .collect()
    };
    app.view.camera.zoom = 8.0;
    let found = (0..240).find_map(|step| {
        let mut view = app.view.clone();
        #[allow(clippy::cast_precision_loss)]
        let centre = [
            1.0 + f64::from(step % 12) * 0.5,
            f64::from(step / 12) * 0.25,
        ];
        view.camera.center = centre;
        let at = |clock: u64| {
            let mut view = view.clone();
            view.clock_millis = clock;
            tilewright_editor_preview::prepare(
                app.session.world(),
                app.session.catalog(),
                app.session.resources(),
                &view,
                tilewright_editor_preview::PreviewLimits::default(),
            )
            .ok()
        };
        let (short, tall) = (at(0)?, at(1_000)?);
        (identities(&short) != identities(&tall)).then_some(centre)
    });
    app.view.camera.center =
        found.expect("a camera where the marker's frame changes the drawn quads");
    app.rebuild().unwrap();
    acknowledge_ui(&mut app);
    // A terrain stroke held on the cell under the middle of the view.
    let generation = app.view.frame_revision;
    let Some(tilewright_editor_preview::SelectionKey::Cell { x, y, .. }) =
        app.prepared.pick(generation, 640, 400, true).unwrap()
    else {
        panic!("no cell under the middle of the view");
    };
    let pixel = super::cell_pixel(&mut app, x, y);
    acknowledge_ui(&mut app);
    crate::prototype::native_pointer(&mut app, pixel, super::BRUSH_WINDOW, super::BRUSH_WINDOW)
        .unwrap();
    assert!(app.tools.stroke().is_some());
    assert!(app.transition_plan().is_some());
    let counts = |app: &Application| (app.transitions.built.get(), app.transitions.planned.get());
    let (built, planned) = counts(&app);
    let start = Instant::now();
    assert!(!app.tick_playback(start));
    // The grass changes frame; no quad comes or goes: nothing is rebuilt.
    let epoch = app.prepared.scene_epoch();
    assert!(app.tick_playback(start + Duration::from_millis(100)));
    assert_eq!(app.prepared.scene_epoch(), epoch);
    assert!(app.transition_plan().is_some());
    assert_eq!(counts(&app), (built, planned));
    // The marker grows into the view: the ghosts and marks are made again,
    // once, from the same planner result.
    assert!(app.tick_playback(start + Duration::from_secs(1)));
    assert_eq!(app.prepared.scene_epoch(), epoch + 1);
    assert!(app.transition_plan().is_some());
    assert!(app.transition_plan().is_some());
    assert_eq!(counts(&app), (built + 1, planned));
    assert!(app.tools.stroke().is_some());
}

#[test]
fn a_taken_away_tile_s_copy_follows_its_animation_between_epochs() {
    // Stripes of grass and sand, whose derived grass edges each alternate
    // with sand every 100 ms; a sand stroke takes edges away, and the
    // preview draws tinted copies of them.
    let (_temporary, mut app) = super::transition_preview::terrain_application(
        |root| {
            super::transition_preview::stripes(root);
            edit_json(root, "preview.jsonc", |catalog| {
                for entry in catalog["prototypes"].as_array_mut().unwrap() {
                    let proto = entry["proto"].as_str().unwrap().to_owned();
                    if proto.starts_with("grass_edge_") {
                        entry["animation"] = serde_json::json!({"frames": [proto, "sand"],
                            "millis": 100, "sync": true});
                    }
                }
            });
        },
        "sand",
    );
    app.tools.set_brush(tilewright_editor_ui::brush::Brush {
        shape: tilewright_editor_ui::brush::BrushShape::Square,
        radius: 8,
    });
    acknowledge_ui(&mut app);
    super::sculpt_mode::drag(&mut app, [8, 8], &[]);
    let copies = |app: &Application| -> Vec<_> {
        crate::prototype::transition_view::transition_ghosts(app)
            .iter()
            .filter(|quad| quad.color == crate::workspace_render::TRANSITION_REMOVED_TINT)
            .map(|quad| (quad.semantic_id, quad.resource_id))
            .collect()
    };
    let before = copies(&app);
    assert!(!before.is_empty());
    let built = app.transitions.built.get();
    let epoch = app.prepared.scene_epoch();
    let start = Instant::now();
    assert!(!app.tick_playback(start));
    assert!(app.tick_playback(start + Duration::from_millis(100)));
    // The same quads are drawn, so the plan is kept, but each copy is of
    // the frame now drawn: sand.
    assert_eq!(app.prepared.scene_epoch(), epoch);
    let after = copies(&app);
    assert_eq!(app.transitions.built.get(), built);
    assert_eq!(after.len(), before.len());
    let sand = app
        .session
        .resources()
        .prototype_texture(app.session.catalog(), "sand")
        .map(|(texture, _)| texture.id);
    for ((id, was), (same, now)) in before.iter().zip(&after) {
        assert_eq!(id, same);
        assert_ne!(was, now);
        assert_eq!(Some(*now), sand);
    }
}
