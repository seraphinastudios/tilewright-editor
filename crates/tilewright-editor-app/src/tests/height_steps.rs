// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Height changes (`adjust_heights`, `flatten_heights`, `smooth_heights`)
//! whose result cannot be drawn at the current zoom: refused before they
//! are saved, with advice the person can follow, never saved with editing
//! paused.
use super::fixtures::{edit_json, person_application};
use serde_json::json;
use std::path::Path;
use tilewright_editor_ui::Action;

#[test]
fn the_advice_for_an_undrawable_smooth_is_to_zoom_out() {
    use crate::prototype::undrawable_advice;
    let smooth = Action::SmoothHeights {
        plane: "main".into(),
        layer: 0,
        cells: vec![[0, 0]],
        kernel: 1,
        walkable: false,
        expected: [0; 32],
    };
    // A person's own smooth has no amount to lessen.
    assert_eq!(undrawable_advice(Some(&smooth)), "Zoom out.");
}

/// The neutral sample made isometric (32 × 16 diamond, its 32 × 32 art
/// unchanged), with the range -512 to 512 and, around tile (2, 2), the
/// reviewer's worst pattern for tall art half built: the "low" tiles at
/// -512, the "high" ones still at 0.
pub(super) fn steep(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["heights"] = json!({"min": -512, "max": 512});
    });
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["projection"] = json!({"kind": "isometric", "tile_width": 32, "tile_height": 16});
    });
    let rows: Vec<Vec<i32>> = (0..32_usize)
        .map(|y| {
            (0..32_usize)
                .map(|x| {
                    let low =
                        (1..4).contains(&x) && (1..4).contains(&y) && STEEP_HIGH[y - 1][x - 1] == 0;
                    if low { -512 } else { 0 }
                })
                .collect()
        })
        .collect();
    edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
        chunk["terrain"]["height"] = json!({ "rows": rows });
    });
}
/// 1 where the pattern is high (rows are y = 1..3, columns x = 1..3).
pub(super) const STEEP_HIGH: [[u8; 3]; 3] = [[1, 1, 0], [1, 0, 0], [0, 0, 1]];

#[test]
fn a_change_that_cannot_be_drawn_at_this_zoom_is_refused_not_blocking() {
    let (_person, mut app) = person_application(steep);
    let high: Vec<[i64; 2]> = (1..4_i64)
        .flat_map(|x| (1..4_i64).map(move |y| [x, y]))
        .filter(|&[x, y]| {
            STEEP_HIGH[usize::try_from(y - 1).unwrap()][usize::try_from(x - 1).unwrap()] == 1
        })
        .collect();
    let raise = |app: &crate::prototype::Application| Action::AdjustHeights {
        plane: "main".into(),
        layer: 0,
        cells: high.clone(),
        amount: 512,
        walkable: false,
        expected: super::fixtures::revision(&app.session),
    };
    // Drawable at zoom 8 before the change.
    app.view.camera.zoom = 8.0;
    app.rebuild().unwrap();
    let error = app.action(raise(&app)).unwrap_err();
    // The neutral first sentence, the height advice, the renderer's reason.
    let notice = format!(
        "{} Zoom out, or raise or lower by less. Renderer: invalid world view",
        crate::prototype::UNDRAWABLE_CHANGE
    );
    assert_eq!(error, notice);
    assert_eq!(app.notice.as_deref(), Some(notice.as_str()));
    // The refusal is what the status line and details show, not the
    // "view can be drawn again" note of a pause ending.
    assert!(app.view_note.is_none());
    assert_eq!(app.status_label(), "Input not applied. Details below.");
    // Rows may break inside a word: compare without white space.
    let bare = |text: &str| text.split_whitespace().collect::<String>();
    let details = bare(&app.details_lines(620).join(" "));
    assert!(details.contains(&bare(&notice)), "{details}");
    assert!(!details.contains(&bare("can be drawn again")), "{details}");
    // Nothing was saved: no step, no recovery record.
    assert!(app.session.history().pending().is_none());
    assert_eq!(app.session.history().depths(), (0, 0));
    assert!(app.recovery.records().is_empty());
    assert!(app.blocked.is_none());
    // Zoomed out, the same change is drawn and saved at once.
    app.view.camera.zoom = 1.0;
    app.rebuild().unwrap();
    app.action(raise(&app)).unwrap();
    assert!(app.session.history().pending().is_none());
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(app.recovery.records().len(), 1);
    assert!(app.blocked.is_none());
}

#[test]
fn a_flatten_that_cannot_be_drawn_at_this_zoom_says_to_flatten_nearer() {
    let (_person, mut app) = person_application(steep);
    // The high tiles of the half-built pattern flattened to 512, beside
    // the low ones at -512.
    let high: Vec<[i64; 2]> = (1..4_i64)
        .flat_map(|x| (1..4_i64).map(move |y| [x, y]))
        .filter(|&[x, y]| {
            STEEP_HIGH[usize::try_from(y - 1).unwrap()][usize::try_from(x - 1).unwrap()] == 1
        })
        .collect();
    let flatten = |app: &crate::prototype::Application| Action::FlattenHeights {
        plane: "main".into(),
        layer: 0,
        cells: high.clone(),
        target: 512,
        walkable: false,
        expected: super::fixtures::revision(&app.session),
    };
    app.view.camera.zoom = 8.0;
    app.rebuild().unwrap();
    let error = app.action(flatten(&app)).unwrap_err();
    let notice = format!(
        "{} Zoom out, or flatten to a height nearer the tiles around it. Renderer: invalid world view",
        crate::prototype::UNDRAWABLE_CHANGE
    );
    assert_eq!(error, notice);
    assert_eq!(app.notice.as_deref(), Some(notice.as_str()));
    assert_eq!(app.session.history().depths(), (0, 0));
    assert!(app.blocked.is_none());
    app.view.camera.zoom = 1.0;
    app.rebuild().unwrap();
    app.action(flatten(&app)).unwrap();
    assert_eq!(app.session.history().depths(), (1, 0));
}

#[test]
fn another_change_that_cannot_be_drawn_gets_no_height_advice() {
    // Grass painted onto the empty tile (6, 4), whose ground then bends
    // over the reviewer's ±512 pattern: a Paint, not a height change.
    let (_person, mut app) = person_application(|root| {
        edit_json(root, "profile/profile.jsonc", |profile| {
            profile["projection"] =
                json!({"kind": "isometric", "tile_width": 32, "tile_height": 16});
        });
        let pattern = [[1, 1, -1], [1, -1, -1], [-1, -1, 1]];
        let rows: Vec<Vec<i32>> = (0..32_usize)
            .map(|y| {
                (0..32_usize)
                    .map(|x| {
                        if (5..8).contains(&x) && (3..6).contains(&y) {
                            pattern[y - 3][x - 5] * 512
                        } else {
                            0
                        }
                    })
                    .collect()
            })
            .collect();
        edit_json(root, "planes/main/layers/0/0_0.jsonc", |chunk| {
            chunk["terrain"]["height"] = json!({ "rows": rows });
        });
    });
    app.view.camera.zoom = 8.0;
    app.rebuild().unwrap();
    let paint = Action::Paint {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x: 6,
        y: 4,
        proto: Some("grass".into()),
        expected: super::fixtures::revision(&app.session),
    };
    let error = app.action(paint).unwrap_err();
    let notice = format!(
        "{} Zoom out or pan and try again. Renderer: invalid world view",
        crate::prototype::UNDRAWABLE_CHANGE
    );
    assert_eq!(error, notice);
    assert_eq!(app.notice.as_deref(), Some(notice.as_str()));
    assert_eq!(app.status_label(), "Input not applied. Details below.");
    assert_eq!(app.session.history().depths(), (0, 0));
    assert!(app.blocked.is_none());
}
