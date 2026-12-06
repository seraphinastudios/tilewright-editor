// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Sculpt mode through real SDL pointer and key events, on the CPU scene
//! path: offered only with `editing.heights`, it shows the height tint and
//! puts it back, a drag previews with centre marks exactly the cells its
//! release changes, the release is one saved `adjust_heights` by the
//! signed step, and the status line says what is left out or why the
//! engine refuses. Every world is a temporary copy of the MIT neutral
//! sample with a grant and generated heights; the committed sample has
//! neither.
// Colours are copied, never computed, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::fixtures::edit_json;
use super::zones::{key, route, sidebar_texts, zone_application};
use super::{BRUSH_WINDOW, acknowledge_ui, cell_pixel};
use crate::prototype::Application;
use crate::workspace_render::{
    SCULPT_MARK, SCULPT_MARK_DARK, SCULPT_MARK_LIGHT, STROKE_PREVIEW_TINT,
};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use serde_json::json;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::brush::{Brush, BrushShape};
use tilewright_editor_ui::tools::{SculptTool, ToolMode};

pub(super) const MAIN: &str = "planes/main/layers/0/0_0.jsonc";

/// The range `min` to `max`, and `height(x, y)` in the main chunk.
pub(super) fn heights(root: &Path, min: i32, max: i32, height: impl Fn(i64, i64) -> i64) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": min, "max": max});
    });
    let rows: Vec<Vec<i64>> = (0..32)
        .map(|y| (0..32).map(|x| height(x, y)).collect())
        .collect();
    edit_json(root, MAIN, |chunk| {
        chunk["terrain"]["height"] = json!({ "rows": rows });
    });
}

/// The range -4 to 4 over heights `x - y` (-5 to 7 in the 8 x 6 view), so
/// some cells start at or beyond an end.
fn ramped(root: &Path) {
    heights(root, -4, 4, |x, y| x - y);
}

fn isometric(root: &Path) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["projection"] = json!({"kind": "isometric", "tile_width": 32, "tile_height": 16});
    });
}

/// Isometric with 64 x 32 diamonds, so the sample's 32 x 32 art does not
/// overhang them and every tile's mark shows.
pub(super) fn wide_isometric(root: &Path) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["projection"] = json!({"kind": "isometric", "tile_width": 64, "tile_height": 32});
    });
}

/// The 1280x800 application in Sculpt mode, entered by U, with a 3 x 3
/// square brush.
pub(super) fn sculpt_application(prepare: impl FnOnce(&Path)) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = zone_application(prepare);
    route(&mut app, &key(Keycode::U)).unwrap();
    assert_eq!(app.tools.mode(), ToolMode::Sculpt);
    app.tools.set_brush(Brush {
        shape: BrushShape::Square,
        radius: 1,
    });
    acknowledge_ui(&mut app);
    (temporary, app)
}

/// The shown height of tile `x, y`: the committed one.
pub(super) fn height(app: &Application, x: i64, y: i64) -> i32 {
    let plane = &app.session.world().planes()["main"];
    tilewright_editor_ui::heights::cell_height(plane, 0, x, y).unwrap()
}

/// Press at `from`, drag through `through`, keep the button down.
pub(super) fn drag(app: &mut Application, from: [i64; 2], through: &[[i64; 2]]) {
    let start = cell_pixel(app, from[0], from[1]);
    crate::prototype::native_pointer(app, start, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
    for &[x, y] in through {
        let at = cell_pixel(app, x, y);
        crate::prototype::native_stroke_motion(app, at, true, BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
    }
}

pub(super) fn release(app: &mut Application, at: [i64; 2]) -> Result<(), String> {
    let pixel = cell_pixel(app, at[0], at[1]);
    crate::prototype::native_stroke_release(app, pixel, BRUSH_WINDOW, BRUSH_WINDOW)
}

/// The sculpt overlay of the frame being shown.
pub(super) fn marks(app: &mut Application) -> Vec<tilewright_scene::Quad> {
    app.refresh_ui();
    crate::prototype::stroke_overlay(app)
}

/// The tiles the sculpt preview marks, read back through the cell picks.
pub(super) fn marked(app: &mut Application) -> BTreeSet<[i64; 2]> {
    marks(app)
        .iter()
        .map(
            |quad| match app.prepared.cell_picks.get(&quad.semantic_id) {
                Some(SelectionKey::Cell { x, y, .. }) => [*x, *y],
                _ => panic!("a mark of no cell"),
            },
        )
        .collect()
}

/// The engine's own answer for the running stroke.
pub(super) fn engine(app: &Application) -> BTreeSet<[i64; 2]> {
    app.session
        .stroke_changes(app.tools.stroke().unwrap())
        .unwrap()
        .into_iter()
        .collect()
}

#[test]
fn sculpt_is_offered_only_with_the_height_grant() {
    // The sample itself has no grant: no row, and U is refused in words.
    let (_temporary, mut app) = zone_application(|_| {});
    let texts = sidebar_texts(&mut app);
    assert!(texts.contains(&"Show heights  H".to_owned()), "{texts:?}");
    assert!(
        !texts.iter().any(|text| text.contains("Sculpt")),
        "{texts:?}"
    );
    assert_eq!(
        route(&mut app, &key(Keycode::U)).unwrap_err(),
        crate::prototype::NOTHING_TO_SCULPT
    );
    assert!(app.control(Control::Sculpt).is_err());
    assert_eq!(app.tools.mode(), ToolMode::Select);
    assert!(!app.tools.heights_visible());
    // With the grant: the row shows in every mode, after the height rows.
    let (_temporary, mut app) = zone_application(ramped);
    for mode in [Control::Select, Control::Terrain, Control::Zone] {
        app.control(mode).unwrap();
        let texts = sidebar_texts(&mut app);
        let toggle = texts.iter().position(|text| text == "Show heights  H");
        let row = texts.iter().position(|text| text == "Sculpt heights  U");
        assert!(toggle.is_some() && row > toggle, "{texts:?}");
    }
    // The toolbar is unchanged: no Sculpt button.
    app.refresh_ui();
    assert!(
        !app.ui
            .widgets
            .iter()
            .any(|widget| widget.layout.y == 8 && widget.text.contains("Sculpt"))
    );
}

#[test]
fn the_mode_shows_its_controls_and_keys_choose_the_tool_and_step() {
    let (_temporary, mut app) = sculpt_application(ramped);
    let texts = sidebar_texts(&mut app);
    for line in [
        "Sculpt: Raise by 1  F",
        "Hide heights  H",
        "Heights -5 to 7",
        "Sculpt heights  U",
        "Granted heights -4 to 4",
        "Brush: square 3x3",
        "Raise: drag lifts each cell once",
        "Lower: drag sinks each cell once",
        "Step 1  1",
        "Step 8  8",
    ] {
        assert!(texts.contains(&line.to_owned()), "{line}: {texts:?}");
    }
    // The pinned row comes before the scrolled ones.
    assert_eq!(
        texts
            .iter()
            .position(|text| text == "Sculpt: Raise by 1  F"),
        texts.iter().position(|text| text.starts_with("Sculpt")),
    );
    let active = |app: &mut Application, text: &str| {
        app.refresh_ui();
        app.ui
            .widgets
            .iter()
            .find(|widget| widget.text == text)
            .unwrap_or_else(|| panic!("{text}"))
            .active
    };
    assert!(active(&mut app, "Sculpt heights  U"));
    assert!(active(&mut app, "Sculpt: Raise by 1  F"));
    assert!(active(&mut app, "Raise: drag lifts each cell once"));
    assert!(active(&mut app, "Step 1  1"));
    assert_eq!(app.status_label(), "Ready. Drag to raise heights by 1.");
    route(&mut app, &key(Keycode::F)).unwrap();
    route(&mut app, &key(Keycode::_8)).unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Lower);
    assert_eq!(app.tools.sculpt_amount(), -8);
    assert!(active(&mut app, "Lower: drag sinks each cell once"));
    assert!(active(&mut app, "Step 8  8"));
    assert!(sidebar_texts(&mut app).contains(&"Sculpt: Lower by 8  F".to_owned()));
    assert_eq!(app.status_label(), "Ready. Drag to lower heights by 8.");
    // The pinned row and the rows choose too.
    app.control(Control::SculptTool(SculptTool::Lower.next()))
        .unwrap();
    app.control(Control::SculptStep(1)).unwrap();
    assert_eq!(app.tools.sculpt_amount(), 1);
    assert!(app.control(Control::SculptStep(4)).is_err());
    // The brush keys work here.
    route(&mut app, &key(Keycode::RightBracket)).unwrap();
    route(&mut app, &key(Keycode::B)).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Brush: circle 5x5".to_owned()));
    // Outside Sculpt mode F is Terrain's rule key, and 1 and 8 do nothing.
    app.control(Control::Select).unwrap();
    route(&mut app, &key(Keycode::F)).unwrap();
    route(&mut app, &key(Keycode::_8)).unwrap();
    assert_eq!(app.tools.sculpt_amount(), 1);
}

#[test]
fn entering_shows_the_height_tint_and_leaving_puts_it_back() {
    let (_temporary, mut app) = zone_application(ramped);
    assert!(!app.tools.heights_visible());
    route(&mut app, &key(Keycode::U)).unwrap();
    assert!(app.tools.heights_visible());
    app.refresh_ui();
    assert!(!crate::prototype::height_overlay(&app).is_empty());
    // H still hides it here, for the ground art.
    route(&mut app, &key(Keycode::H)).unwrap();
    assert!(!app.tools.heights_visible());
    route(&mut app, &key(Keycode::H)).unwrap();
    route(&mut app, &key(Keycode::T)).unwrap();
    assert!(!app.tools.heights_visible(), "the tint was off before");
    // Shown before: still shown after.
    route(&mut app, &key(Keycode::H)).unwrap();
    route(&mut app, &key(Keycode::U)).unwrap();
    route(&mut app, &key(Keycode::H)).unwrap();
    app.control(Control::Select).unwrap();
    assert!(app.tools.heights_visible(), "the tint was on before");
}

/// A drag of a 3 x 3 brush from (1, 2) to (3, 2), raising by 8, in the
/// projection `prepare` sets up: the marks are exactly the engine's
/// changes, the release saves exactly those at once.
fn raise_previews_and_applies(prepare: impl FnOnce(&Path)) {
    let (temporary, mut app) = sculpt_application(|root| {
        heights(root, -64, 64, |x, y| x - y);
        prepare(root);
    });
    let chunk = temporary.path().join("world").join(MAIN);
    let original = fs::read(&chunk).unwrap();
    route(&mut app, &key(Keycode::_8)).unwrap();
    acknowledge_ui(&mut app);
    // Back and forth: each covered cell is raised once.
    drag(&mut app, [1, 2], &[[3, 2], [1, 2], [3, 2]]);
    let covered: Vec<[i64; 2]> = app.tools.stroke().unwrap().cells().collect();
    assert_eq!(covered.len(), 15);
    let preview = marked(&mut app);
    assert_eq!(preview, engine(&app));
    assert_eq!(preview.len(), 15, "every covered cell moves");
    assert_eq!(
        marks(&mut app).len(),
        3 * preview.len(),
        "three quads a tile"
    );
    assert_eq!(
        app.status_label(),
        "Raising 15 cells by 8, 15 to change; release to apply."
    );
    assert_eq!(app.session.history().depths(), (0, 0));
    let before: Vec<i32> = covered.iter().map(|&[x, y]| height(&app, x, y)).collect();
    release(&mut app, [3, 2]).unwrap();
    // One saved change, written at once; the marks are gone.
    assert!(app.session.history().pending().is_none());
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(app.recovery.records().len(), 1);
    assert_ne!(fs::read(&chunk).unwrap(), original);
    assert!(marks(&mut app).is_empty());
    for (&[x, y], before) in covered.iter().zip(&before) {
        assert_eq!(height(&app, x, y), before + 8, "({x}, {y})");
    }
    // The tint shows the saved heights.
    assert!(
        sidebar_texts(&mut app).contains(&"Heights -5 to 11".to_owned()),
        "{:?}",
        sidebar_texts(&mut app)
    );
    // The inspector line follows.
    app.action(Action::Select {
        generation: app.view.frame_revision,
        key: SelectionKey::Cell {
            plane: "main".into(),
            layer: 0,
            grid: "floor".into(),
            x: 2,
            y: 2,
        },
    })
    .unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Height: 8".to_owned()));
    // Undo and redo, one saved step each.
    for (history, shown) in [(Keycode::Z, 0), (Keycode::Y, 8)] {
        acknowledge_ui(&mut app);
        route(&mut app, &key(history)).unwrap();
        assert!(app.session.history().pending().is_none());
        assert_eq!(height(&app, 2, 2), shown);
        assert!(sidebar_texts(&mut app).contains(&format!("Height: {shown}")));
    }
}

#[test]
fn a_top_down_raise_previews_exactly_what_its_release_saves() {
    raise_previews_and_applies(|_| {});
}

#[test]
fn an_isometric_raise_previews_exactly_what_its_release_saves() {
    raise_previews_and_applies(wide_isometric);
}

#[test]
fn a_lower_stroke_is_one_adjustment_by_the_negative_step() {
    let (_temporary, mut app) = sculpt_application(|root| heights(root, -64, 64, |_, _| 0));
    route(&mut app, &key(Keycode::F)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [4, 3], &[]);
    assert_eq!(
        app.status_label(),
        "Lowering 9 cells by 1, 9 to change; release to apply."
    );
    release(&mut app, [4, 3]).unwrap();
    assert_eq!(height(&app, 4, 3), -1);
    assert_eq!(height(&app, 5, 4), -1);
    assert_eq!(height(&app, 6, 3), 0);
}

/// CIE L* of a gamma-encoded sRGB colour.
fn lightness([r, g, b, _]: [f32; 4]) -> f64 {
    let linear = |c: f32| {
        let c = f64::from(c);
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let y = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    if y > 216.0 / 24_389.0 {
        116.0 * y.cbrt() - 16.0
    } else {
        y * 24_389.0 / 27.0
    }
}

/// The least lightness difference, in CIE L*, between the ring of a mark
/// (its better-contrasting line) and any height band.
const RING_CONTRAST: f64 = 40.0;

#[test]
fn the_ring_differs_from_every_band_in_lightness_and_the_mark_in_hue() {
    for band in tilewright_editor_ui::heights::RAMP {
        let band = [band[0], band[1], band[2], 1.0];
        let contrast = (lightness(SCULPT_MARK_DARK) - lightness(band))
            .abs()
            .max((lightness(SCULPT_MARK_LIGHT) - lightness(band)).abs());
        assert!(contrast >= RING_CONTRAST, "{band:?}: {contrast}");
    }
    let others: Vec<[f32; 3]> = tilewright_editor_ui::heights::RAMP
        .iter()
        .chain(tilewright_editor_ui::zones::TINTS.iter())
        .copied()
        .chain([
            [
                STROKE_PREVIEW_TINT[0],
                STROKE_PREVIEW_TINT[1],
                STROKE_PREVIEW_TINT[2],
            ],
            [0.0, 0.0, 0.0],
        ])
        .collect();
    for other in others {
        let distance: f32 = (0..3)
            .map(|c| (other[c] - SCULPT_MARK[c]).powi(2))
            .sum::<f32>()
            .sqrt();
        assert!(distance > 0.3, "{other:?}");
    }
}

/// Bent ground: heights that differ between neighbours, so isometric tiles
/// split into several parts.
fn bent(root: &Path) {
    heights(root, -64, 64, |x, y| (x * 7 + y * 13) % 5 * 3 - y + x);
}

/// Every marked tile has three flat quads, the dark ring, the light ring
/// and the mark, in that order, above every World quad; the mark is half
/// the tile's bounds about their centre and each ring encloses the next.
fn marks_are_ringed_centre_marks_above_the_world(prepare: impl FnOnce(&Path)) {
    let (_temporary, mut app) = sculpt_application(prepare);
    drag(&mut app, [3, 2], &[[4, 3]]);
    let overlay = marks(&mut app);
    let tiles = marked(&mut app);
    assert_eq!(tiles, engine(&app));
    assert_eq!(overlay.len(), 3 * tiles.len());
    let top = app
        .prepared
        .scene
        .quads()
        .iter()
        .filter(|quad| quad.layer == tilewright_scene::Layer::World)
        .map(|quad| (quad.depth, quad.painter_order))
        .max()
        .unwrap();
    let bounds = |quads: &[&tilewright_scene::Quad]| {
        let points = || quads.iter().flat_map(|quad| quad.positions);
        [
            points().map(|p| p[0]).fold(f32::MAX, f32::min),
            points().map(|p| p[1]).fold(f32::MAX, f32::min),
            points().map(|p| p[0]).fold(f32::MIN, f32::max),
            points().map(|p| p[1]).fold(f32::MIN, f32::max),
        ]
    };
    let mut parts = 0;
    for (index, triple) in overlay.chunks(3).enumerate() {
        let colours: Vec<[f32; 4]> = triple.iter().map(|quad| quad.color).collect();
        assert_eq!(
            colours,
            [SCULPT_MARK_DARK, SCULPT_MARK_LIGHT, SCULPT_MARK],
            "{index}"
        );
        for quad in triple {
            assert!((quad.depth, quad.painter_order) > top, "{index}");
            assert!(!quad.pickable);
        }
        let tile = match app.prepared.cell_picks.get(&triple[2].semantic_id) {
            Some(SelectionKey::Cell { x, y, .. }) => [*x, *y],
            _ => panic!("a mark of no cell"),
        };
        let cell: Vec<&tilewright_scene::Quad> = app
            .prepared
            .cell_scene
            .quads()
            .iter()
            .filter(|quad| {
                matches!(
                    app.prepared.cell_picks.get(&quad.semantic_id),
                    Some(SelectionKey::Cell { x, y, .. }) if [*x, *y] == tile
                )
            })
            .collect();
        parts = parts.max(cell.len());
        let [cl, ct, cr, cb] = bounds(&cell);
        let [dl, dt, dr, db] = bounds(&[&triple[0]]);
        let [ll, lt, lr, lb] = bounds(&[&triple[1]]);
        let [ml, mt, mr, mb] = bounds(&[&triple[2]]);
        assert!((mr - ml - (cr - cl) / 2.0).abs() < 0.01, "{tile:?}");
        assert!((mb - mt - (cb - ct) / 2.0).abs() < 0.01, "{tile:?}");
        assert!(((ml + mr) - (cl + cr)).abs() < 0.01, "{tile:?}");
        assert!(((mt + mb) - (ct + cb)).abs() < 0.01, "{tile:?}");
        assert!(ll < ml && lr > mr && lt < mt && lb > mb, "{tile:?}");
        assert!(dl < ll && dr > lr && dt < lt && db > lb, "{tile:?}");
        assert!(dl > cl && dr < cr, "{tile:?}");
    }
    assert!(parts >= 1);
}

#[test]
fn top_down_marks_are_ringed_centre_marks_above_the_world() {
    marks_are_ringed_centre_marks_above_the_world(bent);
}

#[test]
fn bent_isometric_marks_are_one_ringed_mark_per_tile_above_the_world() {
    marks_are_ringed_centre_marks_above_the_world(|root| {
        bent(root);
        wide_isometric(root);
    });
}

#[test]
fn cells_at_an_end_and_without_a_chunk_are_left_out_and_counted() {
    // At the top: raising 1 over x 0 to 2 of row 0 (heights 0, 1, 2) with
    // the range -4 to 1 leaves (1, 0) and (2, 0) out.
    let (_temporary, mut app) = sculpt_application(|root| heights(root, -4, 1, |x, y| x - y));
    app.tools.set_brush(Brush::default());
    drag(&mut app, [0, 0], &[[2, 0]]);
    assert_eq!(
        app.status_label(),
        "Raising 3 cells by 1, 1 to change, 2 at or above the top; release to apply."
    );
    assert_eq!(marked(&mut app), BTreeSet::from([[0, 0]]));
    release(&mut app, [2, 0]).unwrap();
    assert_eq!(
        [height(&app, 0, 0), height(&app, 1, 0), height(&app, 2, 0)],
        [1, 1, 2]
    );
    // At the bottom, lowering.
    route(&mut app, &key(Keycode::F)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [0, 5], &[[2, 5]]);
    assert_eq!(
        app.status_label(),
        "Lowering 3 cells by 1, 1 to change, 2 at or below the bottom; release to apply."
    );
    app.interrupt_stroke();
    // Without a chunk: the view straddles chunk 0_0 and the missing 1_0.
    let (_temporary, mut app) = sculpt_application(|root| {
        heights(root, -64, 64, |_, _| 0);
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([28, 0, 8, 6]);
        });
    });
    app.tools.set_brush(Brush::default());
    drag(&mut app, [30, 1], &[[33, 1]]);
    assert_eq!(
        app.status_label(),
        "Raising 4 cells by 1, 2 to change, 2 without a chunk; release to apply."
    );
    assert_eq!(marked(&mut app), BTreeSet::from([[30, 1], [31, 1]]));
    let frame = crate::prototype::Application::sculpt_frame(&app).unwrap();
    assert_eq!(
        frame,
        json!({"amount": 1, "cells": 4, "changes": 2, "at_end": 0, "missing": 2,
            "first": [[30, 1], [31, 1]]})
    );
    release(&mut app, [33, 1]).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
    // No chunk was created.
    assert!(
        !app.session.world().planes()["main"]
            .chunks
            .contains_key(&(0, 1, 0))
    );
}

#[test]
fn a_cell_the_step_cannot_bring_into_the_range_is_named_before_release() {
    // (6, 0) has height 6, above the range -4 to 4: lowering it by 1 does
    // not bring it in, by 8 does.
    let (_temporary, mut app) = sculpt_application(ramped);
    app.tools.set_brush(Brush::default());
    route(&mut app, &key(Keycode::F)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 0], &[[6, 0]]);
    let reason = "cell (6, 0) has height 6, above the granted range -4 to 4: lowering it into the range needs an amount of at least 2";
    assert_eq!(
        app.status_label(),
        format!("Lowering 2 cells by 1 refused: {reason}")
    );
    assert!(marks(&mut app).is_empty());
    // The details give it whole, however narrow the status line.
    let bare = |text: &str| text.split_whitespace().collect::<String>();
    assert!(
        bare(&app.details_lines(300).join(" "))
            .contains(&bare(&format!("Release prepares nothing: {reason}")))
    );
    // The frame evidence records the refusal.
    assert_eq!(
        crate::prototype::Application::sculpt_frame(&app).unwrap(),
        json!({"amount": -1, "cells": 2, "refused": reason})
    );
    // The release is refused by the engine, in its words.
    let error = release(&mut app, [6, 0]).unwrap_err();
    assert!(error.contains(reason), "{error}");
    assert_eq!(app.session.history().depths(), (0, 0));
    // Step 8 brings it in.
    route(&mut app, &key(Keycode::_8)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 0], &[[6, 0]]);
    assert_eq!(
        app.status_label(),
        "Lowering 2 cells by 8, 2 to change; release to apply."
    );
    release(&mut app, [6, 0]).unwrap();
    assert_eq!([height(&app, 5, 0), height(&app, 6, 0)], [-3, -2]);
}

#[test]
fn a_stroke_that_changes_nothing_says_why_and_prepares_nothing() {
    let (_temporary, mut app) = sculpt_application(|root| heights(root, -4, 4, |_, _| 4));
    drag(&mut app, [3, 3], &[]);
    let label = app.status_label();
    assert_eq!(
        label,
        "Raising 9 cells by 1 refused: height adjustment changes no cell: 9 covered cells already at or above the top of the range, 0 in map chunks that do not exist (painting terrain there creates them)"
    );
    let error = release(&mut app, [3, 3]).unwrap_err();
    assert!(label.ends_with(&error), "{error}");
    assert_eq!(app.session.history().depths(), (0, 0));
}

#[test]
fn a_running_sculpt_stroke_is_recorded_in_the_frame_evidence() {
    let (temporary, mut app) = sculpt_application(|root| heights(root, -64, 64, |_, _| 0));
    route(&mut app, &key(Keycode::_8)).unwrap();
    acknowledge_ui(&mut app);
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(
            &fs::read(temporary.path().join(format!("evidence/{name}.json"))).unwrap(),
        )
        .unwrap()
    };
    app.capture("before").unwrap();
    assert!(read("before").get("sculpt_preview").is_none());
    drag(&mut app, [1, 1], &[]);
    app.capture("during").unwrap();
    assert_eq!(
        read("during")["sculpt_preview"],
        json!({"amount": 8, "cells": 9, "changes": 9, "at_end": 0, "missing": 0,
            "first": [[0, 0], [0, 1], [0, 2], [1, 0], [1, 1], [1, 2], [2, 0], [2, 1]]})
    );
    release(&mut app, [1, 1]).unwrap();
    app.capture("after").unwrap();
    assert!(read("after").get("sculpt_preview").is_none());
}

#[test]
fn strokes_are_refused_in_the_pauses_words() {
    // A view that cannot be drawn pauses editing (#92).
    let (_temporary, mut app) = zone_application(steep);
    route(&mut app, &key(Keycode::U)).unwrap();
    let pixel = cell_pixel(&mut app, 5, 4);
    app.view.camera.zoom = 8.0;
    assert_eq!(app.rebuild().unwrap_err(), "invalid world view");
    acknowledge_ui(&mut app);
    let error =
        crate::prototype::native_pointer(&mut app, pixel, BRUSH_WINDOW, BRUSH_WINDOW).unwrap_err();
    assert_eq!(error, "rendering blocked editing: invalid world view");
    assert!(app.tools.stroke().is_none());
    assert_eq!(app.session.history().depths(), (0, 0));
    // Zoomed back out, the next stroke works.
    app.view.camera.zoom = 1.0;
    app.rebuild().unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 4], &[]);
    release(&mut app, [5, 4]).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
}

/// The isometric sample with the range -1024 to 1024 and the steep
/// pattern of the view tests at ±512 in the 3 x 3 tiles from `at`.
pub(super) fn steep_at(root: &Path, [ax, ay]: [i64; 2]) {
    let pattern = [[1, 1, -1], [1, -1, -1], [-1, -1, 1]];
    heights(root, -1024, 1024, |x, y| {
        if (ax..ax + 3).contains(&x) && (ay..ay + 3).contains(&y) {
            let (Ok(row), Ok(column)) = (usize::try_from(y - ay), usize::try_from(x - ax)) else {
                return 0;
            };
            pattern[row][column] * 512
        } else {
            0
        }
    });
    isometric(root);
}
pub(super) fn steep(root: &Path) {
    steep_at(root, [1, 1]);
}

#[test]
fn a_release_that_cannot_be_drawn_is_refused_and_the_next_stroke_works() {
    // High tiles at (3, 2), (4, 2), (3, 3) and (5, 4), near the view's
    // centre, so (4, 2) and (3, 3) stay in the window at a high zoom.
    let (_temporary, mut app) = sculpt_application(|root| steep_at(root, [3, 2]));
    app.tools.set_brush(Brush::default());
    route(&mut app, &key(Keycode::_8)).unwrap();
    // The highest zoom at which the committed World still draws, to a part
    // in ten thousand.
    let draws = |app: &mut Application, zoom: f32| {
        app.view.camera.zoom = zoom;
        app.rebuild().is_ok()
    };
    let (mut low, mut high) = (1.0_f32, 64.0_f32);
    assert!(draws(&mut app, low) && !draws(&mut app, high));
    while high - low > low * 1e-4 {
        let middle = f32::midpoint(low, high);
        if draws(&mut app, middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    assert!(draws(&mut app, low));
    acknowledge_ui(&mut app);
    // Raising two high tiles by 8 makes the slope steeper than this zoom
    // can draw.
    drag(&mut app, [4, 2], &[[3, 3]]);
    assert_eq!(
        app.status_label(),
        "Raising 2 cells by 8, 2 to change; release to apply."
    );
    let error = release(&mut app, [3, 3]).unwrap_err();
    let notice = format!(
        "{} Zoom out, or raise or lower by less. Renderer: invalid world view",
        crate::prototype::UNDRAWABLE_CHANGE
    );
    assert_eq!(error, notice);
    assert!(app.session.history().pending().is_none());
    assert_eq!(app.session.history().depths(), (0, 0));
    assert!(app.recovery.records().is_empty());
    assert!(app.blocked.is_none());
    assert_eq!(height(&app, 4, 2), 512);
    // Still in Sculpt mode; the next stroke, lowering, works here.
    assert_eq!(app.tools.mode(), ToolMode::Sculpt);
    route(&mut app, &key(Keycode::F)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [4, 2], &[]);
    release(&mut app, [4, 2]).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(height(&app, 4, 2), 504);
}

#[test]
#[allow(clippy::too_many_lines)]
fn the_guides_hand_test_reads_as_written() {
    // docs/OFFLINE-PROTOTYPE.md, "Sculpt mode": the sample with only the
    // range added, so every height is 0.
    let (_temporary, mut app) = zone_application(|root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["heights"] = json!({"min": -8, "max": 8});
        });
    });
    // 1.
    route(&mut app, &key(Keycode::U)).unwrap();
    let texts = sidebar_texts(&mut app);
    assert!(texts.contains(&"Sculpt: Raise by 1  F".to_owned()));
    assert!(texts.contains(&"Granted heights -8 to 8".to_owned()));
    // The flat sample has no tint until the first saved change.
    assert!(texts.contains(&"Heights: all 0, no tint".to_owned()));
    assert_eq!(app.status_label(), "Ready. Drag to raise heights by 1.");
    route(&mut app, &key(Keycode::_8)).unwrap();
    acknowledge_ui(&mut app);
    // 2.
    drag(&mut app, [1, 1], &[[3, 1]]);
    assert_eq!(marked(&mut app), BTreeSet::from([[1, 1], [2, 1], [3, 1]]));
    assert_eq!(
        app.status_label(),
        "Raising 3 cells by 8, 3 to change; release to apply."
    );
    release(&mut app, [3, 1]).unwrap();
    assert!(app.session.history().pending().is_none());
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(app.status_label(), "Changes saved. Ready to edit.");
    let texts = sidebar_texts(&mut app);
    assert!(texts.contains(&"Heights 0 to 8".to_owned()), "{texts:?}");
    // The press selected (1, 1), where the drag began.
    assert!(texts.contains(&"Cell 1,1 / floor".to_owned()), "{texts:?}");
    assert!(texts.contains(&"Height: 8".to_owned()), "{texts:?}");
    // 3.
    acknowledge_ui(&mut app);
    drag(&mut app, [2, 1], &[[4, 1]]);
    assert_eq!(marked(&mut app), BTreeSet::from([[4, 1]]));
    assert_eq!(
        app.status_label(),
        "Raising 3 cells by 8, 1 to change, 2 at or above the top; release to apply."
    );
    route(&mut app, &key(Keycode::Escape)).unwrap();
    release(&mut app, [4, 1]).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
    // 4.
    route(&mut app, &key(Keycode::F)).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Sculpt: Lower by 8  F".to_owned()));
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[]);
    release(&mut app, [1, 1]).unwrap();
    assert_eq!(app.session.history().depths(), (2, 0));
    assert_eq!(height(&app, 1, 1), 0);
    assert_eq!(height(&app, 2, 1), 8);
    // Z undoes it.
    acknowledge_ui(&mut app);
    route(&mut app, &key(Keycode::Z)).unwrap();
    assert_eq!(app.session.history().depths(), (1, 1));
    assert_eq!(height(&app, 1, 1), 8);
    // 5.
    route(&mut app, &key(Keycode::F)).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Sculpt: Flatten  F".to_owned()));
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[[1, 3]]);
    assert!(sidebar_texts(&mut app).contains(&"Sculpt: Flatten to 8  F".to_owned()));
    assert_eq!(marked(&mut app), BTreeSet::from([[1, 2], [1, 3]]));
    assert_eq!(
        app.status_label(),
        "Flattening 3 cells to 8, 2 to change, 1 already there; release to apply."
    );
    release(&mut app, [1, 3]).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Height: 8".to_owned()));
    assert_eq!(height(&app, 1, 3), 8);
    // 6.
    route(&mut app, &key(Keycode::F)).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Sculpt: Smooth  F".to_owned()));
    acknowledge_ui(&mut app);
    drag(&mut app, [2, 2], &[[4, 2]]);
    assert_eq!(marked(&mut app), BTreeSet::from([[2, 2], [3, 2], [4, 2]]));
    assert_eq!(
        app.status_label(),
        "Smoothing 3 cells, 3 to change; release to apply."
    );
    release(&mut app, [4, 2]).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Height: 3".to_owned()));
    assert_eq!(height(&app, 3, 2), 2);
    assert_eq!(height(&app, 4, 2), 1);
    // 7.
    route(&mut app, &key(Keycode::F)).unwrap();
    assert!(sidebar_texts(&mut app).contains(&"Sculpt: Ramp  F".to_owned()));
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[[6, 1]]);
    assert_eq!(
        marked(&mut app),
        BTreeSet::from([[2, 1], [3, 1], [4, 1], [5, 1]])
    );
    assert_eq!(
        app.status_label(),
        "Ramp from (1, 1) at 8 to (6, 1) at 0, radius 0, 4 to change; release to apply."
    );
    release(&mut app, [6, 1]).unwrap();
    assert_eq!(
        (1..=6).map(|x| height(&app, x, 1)).collect::<Vec<_>>(),
        [8, 6, 5, 3, 2, 0]
    );
    // 8.
    route(&mut app, &key(Keycode::F)).unwrap();
    let texts = sidebar_texts(&mut app);
    assert!(texts.contains(&"Sculpt: Cliff drop 8  F".to_owned()));
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 4], &[[6, 4]]);
    let radius = "a cliff needs a radius of at least 1 so both shelves are drawn";
    assert_eq!(
        app.status_label(),
        format!(
            "Cliff from (1, 4) to (6, 4), top 0, bottom -8, low side left of the drag, radius 0 refused: {radius}"
        )
    );
    assert!(release(&mut app, [6, 4]).unwrap_err().contains(radius));
    route(&mut app, &key(Keycode::RightBracket)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 4], &[[6, 4]]);
    assert_eq!(
        marked(&mut app),
        (1..=6).map(|x| [x, 3]).collect::<BTreeSet<_>>()
    );
    assert_eq!(
        app.status_label(),
        "Cliff from (1, 4) to (6, 4), top 0, bottom -8, low side left of the drag, radius 1, 6 to change; release to apply."
    );
    release(&mut app, [6, 4]).unwrap();
    assert_eq!(height(&app, 3, 3), -8);
    assert_eq!(height(&app, 3, 5), 0);
    route(&mut app, &key(Keycode::I)).unwrap();
    assert_eq!(
        app.tools.cliff_drop(),
        tilewright_editor_ui::cliff::Side::Right
    );
    route(&mut app, &key(Keycode::F)).unwrap();
    assert_eq!(app.tools.sculpt_tool(), SculptTool::Raise);
    assert!(app.tools.heights_visible());
    route(&mut app, &key(Keycode::T)).unwrap();
    assert!(!app.tools.heights_visible(), "it was off before U");
}

#[test]
fn keys_during_a_drag_change_nothing_and_the_amount_is_fixed_at_the_press() {
    let (_temporary, mut app) = sculpt_application(|root| heights(root, -64, 64, |_, _| 0));
    app.tools.set_brush(Brush::default());
    drag(&mut app, [2, 2], &[]);
    for pressed in [
        Keycode::F,
        Keycode::_8,
        Keycode::_1,
        Keycode::U,
        Keycode::T,
        Keycode::H,
    ] {
        route(&mut app, &key(pressed)).unwrap();
        assert!(app.tools.stroke().is_some(), "{pressed:?} ended the stroke");
    }
    assert_eq!(app.tools.mode(), ToolMode::Sculpt);
    assert_eq!(app.tools.sculpt_amount(), 1);
    assert!(app.tools.heights_visible());
    // Changed behind the stroke's back, the tool and step do not reach it.
    app.tools.set_sculpt_tool(SculptTool::Lower);
    app.tools.set_sculpt_step(8).unwrap();
    assert_eq!(
        app.status_label(),
        "Raising 1 cell by 1, 1 to change; release to apply."
    );
    release(&mut app, [2, 2]).unwrap();
    assert_eq!(height(&app, 2, 2), 1);
}

#[test]
fn a_draft_opened_in_sculpt_mode_takes_the_sculpt_keys_as_text() {
    use super::zone_manage::type_text;
    let (_temporary, mut app) = zone_application(ramped);
    app.select_visible_object(crate::prototype::Capability::Field)
        .unwrap();
    route(&mut app, &key(Keycode::U)).unwrap();
    assert_eq!(app.tools.mode(), ToolMode::Sculpt);
    app.control(Control::Field("label".into())).unwrap();
    let before = app.tools.draft_text().unwrap().to_owned();
    for (pressed, text) in [
        (Keycode::U, "u"),
        (Keycode::F, "f"),
        (Keycode::_1, "1"),
        (Keycode::_8, "8"),
    ] {
        route(&mut app, &key(pressed)).unwrap();
        acknowledge_ui(&mut app);
        type_text(&mut app, text);
    }
    assert_eq!(app.tools.draft_text().unwrap(), format!("{before}uf18"));
    assert_eq!(app.tools.mode(), ToolMode::Sculpt);
    assert_eq!(app.tools.sculpt_amount(), 1);
}

/// A world pixel of every cell the exact cell mask shows outside the
/// panels, from one frame.
fn cell_pixels(app: &mut Application) -> std::collections::BTreeMap<[i64; 2], [f32; 2]> {
    app.refresh_ui();
    let frame = app.frame(true).unwrap();
    let ids: std::collections::BTreeMap<u32, [i64; 2]> = app
        .prepared
        .cell_picks
        .iter()
        .filter_map(|(id, key)| match key {
            SelectionKey::Cell { x, y, .. } => Some((id.0, [*x, *y])),
            SelectionKey::Object { .. } => None,
        })
        .collect();
    let width = usize::try_from(frame.width).unwrap();
    let mut pixels = std::collections::BTreeMap::new();
    for (index, sample) in frame.semantic_ids.iter().enumerate() {
        let (px, py) = (
            u32::try_from(index % width).unwrap(),
            u32::try_from(index / width).unwrap(),
        );
        if let Some(cell) = ids.get(sample)
            && app.ui.hit(px, py) == crate::workspace_ui::Hit::World(px, py)
        {
            #[allow(clippy::cast_precision_loss)]
            pixels
                .entry(*cell)
                .or_insert([px as f32 + 0.5, py as f32 + 0.5]);
        }
    }
    pixels
}

/// #89's benchmark view: 64 x 64 tiles over four chunks of bent isometric
/// 64 x 32 ground at zoom 0.25, in Sculpt mode with zones shown and the
/// 1x1 brush.
fn benchmark_application() -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = zone_application(|root| {
        for (from, to) in [("0_0", [0, 1]), ("-1_0", [-1, 1])] {
            let path = |name: &str| root.join(format!("planes/main/layers/0/{name}.jsonc"));
            let mut chunk: serde_json::Value =
                serde_json::from_slice(&fs::read(path(from)).unwrap()).unwrap();
            chunk["chunk"] = json!(to);
            chunk.as_object_mut().unwrap().remove("objects");
            let name = format!("{}_{}", to[0], to[1]);
            fs::write(path(&name), serde_json::to_vec_pretty(&chunk).unwrap()).unwrap();
            // Private like the copied files beside them, or World refuses
            // to save into a tree other users could reach.
            fs::set_permissions(
                path(&name),
                std::os::unix::fs::PermissionsExt::from_mode(0o600),
            )
            .unwrap();
        }
        wide_isometric(root);
        heights(root, -1000, 1000, |x, y| {
            (x * 7 + y * 13) % 5 * 6 - 3 * y + x
        });
        let rows: Vec<Vec<i64>> = (0..32_i64)
            .map(|y| {
                (0..32_i64)
                    .map(|x| (x * 7 + y * 13) % 5 * 6 - 3 * y + x)
                    .collect()
            })
            .collect();
        edit_json(root, "planes/main/layers/0/-1_0.jsonc", |chunk| {
            chunk["terrain"]["height"] = json!({ "rows": rows });
        });
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["view"]["bounds"] = json!([-32, 0, 64, 64]);
        });
    });
    app.view.camera.zoom = 0.25;
    app.rebuild().unwrap();
    route(&mut app, &key(Keycode::U)).unwrap();
    route(&mut app, &key(Keycode::O)).unwrap();
    app.tools.set_brush(Brush::default());
    acknowledge_ui(&mut app);
    (temporary, app)
}

/// Press on the first of `cells` and drag through the next ones until the
/// stroke covers 3,400 cells.
fn sweep(app: &mut Application, pixels: &std::collections::BTreeMap<[i64; 2], [f32; 2]>) {
    let cells: Vec<[i64; 2]> = pixels.keys().copied().collect();
    crate::prototype::native_pointer(app, pixels[&cells[0]], BRUSH_WINDOW, BRUSH_WINDOW).unwrap();
    for cell in &cells[1..] {
        crate::prototype::native_stroke_motion(app, pixels[cell], true, BRUSH_WINDOW, BRUSH_WINDOW)
            .unwrap();
        if app.tools.stroke().unwrap().len() >= 3400 {
            break;
        }
    }
}

#[test]
fn a_large_stroke_on_bent_ground_keeps_the_tint_zones_and_marks() {
    let (_temporary, mut app) = benchmark_application();
    let pixels = cell_pixels(&mut app);
    sweep(&mut app, &pixels);
    let covered = app.tools.stroke().unwrap().len();
    assert!(covered >= 3400, "{covered}");
    // Laid out for the stroke as it is now, as every presented frame is
    // (`native_present`), so both compositions below share one layout.
    app.refresh_ui();
    let presentation = crate::prototype::workspace_presentation(&mut app).unwrap();
    assert!(!app.preview_omitted, "overlays dropped at {covered} cells");
    let marks = marks(&mut app);
    // One mark per changed tile; at this zoom most marks are too small for
    // a ring.
    let changed = engine(&app).len();
    assert_eq!(
        marks
            .iter()
            .filter(|quad| quad.color == SCULPT_MARK)
            .count(),
        changed
    );
    assert!(marks.len() < 3 * changed);
    assert!(!crate::prototype::height_overlay(&app).is_empty());
    assert!(!crate::prototype::zone_overlay(&app).is_empty());
    assert!(!app.status_label().contains("Too many cells"));
    // Past the budget everything the person shows is left out for the
    // frame, and the sculpt status says so.
    let count = |presentation: &crate::workspace_render::Presentation| {
        presentation
            .scene
            .quads()
            .iter()
            .filter(|quad| quad.color == SCULPT_MARK)
            .count()
    };
    assert_eq!(count(&presentation), changed);
    app.frame_limits.maximum_quads = presentation.scene.quads().len() - 1;
    let bare = crate::prototype::workspace_presentation(&mut app).unwrap();
    assert!(app.preview_omitted);
    assert_eq!(count(&bare), 0);
    let status = app.status_label();
    assert!(
        status.starts_with("Raising ")
            && status.ends_with("; release to apply. Too many cells to preview."),
        "{status}"
    );
    // Released and saved, the suffix goes with the stroke.
    app.finish_stroke().unwrap();
    assert!(app.tools.stroke().is_none());
    crate::prototype::workspace_presentation(&mut app).unwrap();
    assert!(
        !app.status_label().contains("Too many cells to preview"),
        "{}",
        app.status_label()
    );
    app.action(Action::Undo).unwrap();
    // With the zones off the same stroke's marks fit the same budget.
    route(&mut app, &key(Keycode::O)).unwrap();
    acknowledge_ui(&mut app);
    sweep(&mut app, &pixels);
    let shown = crate::prototype::workspace_presentation(&mut app).unwrap();
    assert!(!app.preview_omitted);
    assert_eq!(count(&shown), engine(&app).len());
    assert!(!app.status_label().contains("Too many"));
    app.frame_limits = tilewright_scene::SceneLimits::default();
    route(&mut app, &key(Keycode::Escape)).unwrap();
}

#[test]
fn rings_keep_their_width_and_stay_inside_their_tile_at_every_zoom() {
    use crate::workspace_render::{CellShape, SCULPT_RING, sculpt_ring};
    type Fixture = (&'static str, fn(&Path), CellShape);
    let fixtures: [Fixture; 3] = [
        ("top-down 32", |_| {}, CellShape::Square),
        ("isometric 32x16", isometric, CellShape::Diamond),
        ("isometric 64x32", wide_isometric, CellShape::Diamond),
    ];
    let bounds = |quads: &[&tilewright_scene::Quad]| {
        let points = || quads.iter().flat_map(|quad| quad.positions);
        [
            points().map(|p| p[0]).fold(f32::MAX, f32::min),
            points().map(|p| p[1]).fold(f32::MAX, f32::min),
            points().map(|p| p[0]).fold(f32::MIN, f32::max),
            points().map(|p| p[1]).fold(f32::MIN, f32::max),
        ]
    };
    for (name, projection, shape) in fixtures {
        for zoom in [0.25_f32, 0.4, 0.8, 1.0, 8.0] {
            let (_temporary, mut app) = sculpt_application(|root| {
                heights(root, -64, 64, |_, _| 0);
                projection(root);
            });
            app.view.camera.zoom = zoom;
            app.rebuild().unwrap();
            acknowledge_ui(&mut app);
            drag(&mut app, [4, 3], &[]);
            let overlay = marks(&mut app);
            let tiles = marked(&mut app);
            assert!(!tiles.is_empty(), "{name} at {zoom}");
            let (mut ringed, mut bare) = (0, 0);
            for tile in tiles {
                let of_tile = |quad: &&tilewright_scene::Quad| {
                    matches!(
                        app.prepared.cell_picks.get(&quad.semantic_id),
                        Some(SelectionKey::Cell { x, y, .. }) if [*x, *y] == tile
                    )
                };
                let quads: Vec<&tilewright_scene::Quad> = overlay.iter().filter(of_tile).collect();
                let cell: Vec<&tilewright_scene::Quad> = app
                    .prepared
                    .cell_scene
                    .quads()
                    .iter()
                    .filter(of_tile)
                    .collect();
                let [cl, ct, cr, cb] = bounds(&cell);
                let mark = quads.iter().find(|quad| quad.color == SCULPT_MARK).unwrap();
                let [ml, mt, mr, mb] = bounds(&[*mark]);
                let half = [(mr - ml) / 2.0, (mb - mt) / 2.0];
                let Some(line) = sculpt_ring(half[0], half[1], shape) else {
                    assert_eq!(quads.len(), 1, "{name} at {zoom}: {tile:?}");
                    assert!(half[0].min(half[1]) < 3.0);
                    bare += 1;
                    continue;
                };
                ringed += 1;
                assert_eq!(quads.len(), 3, "{name} at {zoom}: {tile:?}");
                assert!(line > 0.0 && line <= SCULPT_RING);
                let nearest = match shape {
                    CellShape::Square => half[0].min(half[1]),
                    CellShape::Diamond => half[0] * half[1] / half[0].hypot(half[1]),
                };
                // Each ring is the mark grown by its width across every edge.
                for (quad, width) in [(quads[0], 2.0 * line), (quads[1], line)] {
                    let [left, top, right, bottom] = bounds(&[quad]);
                    let grown = ((right - left) / 2.0 / half[0] - 1.0) * nearest;
                    let _ = (top, bottom);
                    assert!(
                        (grown - width).abs() < 0.01,
                        "{name} at {zoom}: {grown} {width}"
                    );
                    // Inside the tile.
                    let [l, t, r, w] = bounds(&[quad]);
                    assert!(
                        l > cl && r < cr && t > ct && w < cb,
                        "{name} at {zoom}: {tile:?}"
                    );
                }
            }
            match (name, zoom) {
                // Too small for rings at the smallest zoom.
                (_, 0.25) => assert!(ringed == 0 && bare > 0, "{name}"),
                // Large marks keep the full width.
                ("top-down 32", 1.0 | 8.0) | ("isometric 64x32", 8.0) => {
                    assert!(bare == 0 && ringed > 0, "{name} at {zoom}");
                    let quads: Vec<_> = overlay.iter().take(3).collect();
                    let [ml, _, mr, _] = bounds(&[quads[2]]);
                    let [ll, _, lr, _] = bounds(&[quads[1]]);
                    if shape == CellShape::Square {
                        assert!(((lr - ll) - (mr - ml) - 2.0 * 1.5).abs() < 0.01);
                    }
                }
                // Where only the cap keeps the ring in the tile.
                ("isometric 64x32" | "top-down 32", 0.4) | ("isometric 32x16", 0.8) => {
                    assert!(ringed > 0, "{name} at {zoom}");
                }
                (_, 1.0) => assert!(ringed > 0, "{name} at {zoom}"),
                _ => assert!(ringed + bare > 0, "{name} at {zoom}"),
            }
        }
    }
}

#[test]
fn badges_draw_over_the_marks() {
    let (_temporary, mut app) = sculpt_application(|root| heights(root, -64, 64, |_, _| 0));
    route(&mut app, &key(Keycode::O)).unwrap();
    app.tools.set_brush(Brush::default());
    acknowledge_ui(&mut app);
    let badges = crate::prototype::badge_overlay(&app);
    assert!(!badges.is_empty());
    drag(&mut app, [7, 3], &[]);
    let presentation = crate::prototype::workspace_presentation(&mut app).unwrap();
    let quads = presentation.scene.quads();
    let last_mark = quads
        .iter()
        .rposition(|quad| quad.color == SCULPT_MARK)
        .unwrap();
    // Everything after the last mark is a badge, and every badge is there.
    let after: Vec<_> = quads[last_mark + 1..]
        .iter()
        .filter(|quad| quad.layer == tilewright_scene::Layer::World)
        .collect();
    assert_eq!(after.len(), badges.len());
    for (quad, badge) in after.iter().zip(&badges) {
        assert_eq!(quad.positions, badge.positions);
        assert_eq!(quad.color, badge.color);
    }
}

#[test]
fn marks_draw_without_cell_slots() {
    let (_temporary, mut app) = sculpt_application(|root| heights(root, -64, 64, |x, _| x % 8));
    drag(&mut app, [3, 3], &[]);
    assert!(app.prepared.withhold_cell_slots());
    let presentation = crate::prototype::workspace_presentation(&mut app).unwrap();
    assert_eq!(marks(&mut app).len(), 27);
    assert_eq!(
        presentation
            .scene
            .quads()
            .iter()
            .filter(|quad| quad.color == SCULPT_MARK)
            .count(),
        9
    );
    assert!(crate::prototype::height_overlay(&app).is_empty());
    assert_eq!(
        app.status_label(),
        "Raising 9 cells by 1, 9 to change; release to apply."
    );
    route(&mut app, &key(Keycode::Escape)).unwrap();
    app.notice = None;
    assert_eq!(app.status_label(), "Height tint unavailable for this view.");
    route(&mut app, &key(Keycode::O)).unwrap();
    assert_eq!(
        app.status_label(),
        "Height tint and zone overlay unavailable for this view."
    );
}

#[test]
fn a_refused_stroke_says_nothing_about_the_budget() {
    let (_temporary, mut app) = sculpt_application(ramped);
    app.tools.set_brush(Brush::default());
    route(&mut app, &key(Keycode::F)).unwrap();
    acknowledge_ui(&mut app);
    drag(&mut app, [5, 0], &[[6, 0]]);
    // Whatever the last frame left out, a refused stroke's status line is
    // the engine's refusal alone.
    for omitted in [true, false] {
        app.preview_omitted = omitted;
        let status = app.status_label();
        assert!(
            status.starts_with("Lowering 2 cells by 1 refused: "),
            "{status}"
        );
        assert!(status.ends_with("at least 2"), "{status}");
    }
}
