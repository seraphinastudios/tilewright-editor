// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Road styles in Terrain mode's Road rule through real SDL pointer and
//! key events, on the CPU scene path: the style rows, choosing one and
//! going back, Enter into one `draw_road` with heights sampled at each
//! click (grade and carve), a carve that continues the last one, the
//! sampling refusals, J and G, the seed, the preview against what Enter
//! saves, one Undo step, Backspace and Esc, and the brush keys. Every
//! world is a temporary copy of the MIT neutral sample with a height
//! grant, movement limits and three styles.
// Colours are copied, never computed, so they compare exactly.
#![allow(clippy::float_cmp)]
use super::fixtures::edit_json;
use super::road::{Lines, click, points, press, road_application, with_speckle};
use super::sculpt_mode::{heights, wide_isometric};
use super::zones::sidebar_texts;
use super::{acknowledge_ui, terrain_value};
use crate::prototype::{Application, ROAD_IN_PROGRESS};
use crate::workspace_ui::Control;
use sdl3::keyboard::Keycode;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::draw_road::StyledRoad;
use tilewright_editor_ui::tools::{TerrainRule, ToolMode};

const MAIN: &str = "world/planes/main/layers/0/0_0.jsonc";

/// The ground height of tile `[x, y]`: `x - y`, except (6, 0) at 20,
/// outside the range -8 to 8, and (7, 5) at -7, whose bed under a carve
/// of 2 is below it.
fn ground(x: i64, y: i64) -> i64 {
    match [x, y] {
        [6, 0] => 20,
        [7, 5] => -7,
        _ => x - y,
    }
}

/// The sample with the range -8 to 8 over [`ground`], movement limits,
/// the palette speckle and three styles on floor: `lane` (sand, radius 0,
/// grade), `brook` (sand, radius 0, a speckle bank 1 wide, carve 2) and
/// `trail` (sand, radius 1, no heights). Then `prepare`.
fn styled(prepare: fn(&Path)) -> impl FnOnce(&Path) {
    move |root: &Path| {
        heights(root, -8, 8, ground);
        with_speckle(root);
        edit_json(root, "profile/profile.jsonc", |profile| {
            profile["movement"] = serde_json::json!({"max_step": 8, "fall_unit": 4});
        });
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["road_styles"] = serde_json::json!([
                {"name": "lane", "grid": "floor", "center": {"value": "sand"}, "radius": 0,
                    "heights": "grade"},
                {"name": "brook", "grid": "floor", "center": {"value": "sand"}, "radius": 0,
                    "bank": {"palette": "speckle", "width": 1}, "heights": {"carve": 2}},
                {"name": "trail", "grid": "floor", "center": {"value": "sand"}, "radius": 1},
            ]);
        });
        prepare(root);
    }
}

/// The road application on [`styled`], with style `style` chosen.
fn style_application(style: &str, prepare: fn(&Path)) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = road_application(3, styled(prepare));
    app.control(Control::RoadStyle(style.into())).unwrap();
    acknowledge_ui(&mut app);
    (temporary, app)
}

fn height(app: &Application, x: i64, y: i64) -> i32 {
    let plane = &app.session.world().planes()["main"];
    tilewright_editor_ui::heights::cell_height(plane, 0, x, y).unwrap()
}

/// The action of the last applied step.
fn last_step(app: &Application) -> Action {
    app.session
        .applied_steps()
        .last()
        .and_then(|step| step.origin)
        .map(|origin| origin.action().clone())
        .unwrap()
}

/// The heights of the last saved step, a `draw_road`.
fn recorded_heights(app: &Application) -> Vec<i32> {
    match last_step(app) {
        Action::DrawRoad {
            heights: Some(heights),
            ..
        } => heights,
        other => panic!("not a draw_road with heights: {other:?}"),
    }
}

/// The road the tools record now.
fn recorded(app: &Application) -> StyledRoad {
    app.tools
        .styled_road(
            app.session.history().document().world(),
            app.session.catalog(),
        )
        .unwrap()
        .unwrap()
}

/// The cells the ground preview marks, in the stroke preview's white, and
/// the tiles the height marks sit on, read back through the cell picks.
fn marked(app: &mut Application) -> (BTreeSet<[i64; 2]>, BTreeSet<[i64; 2]>) {
    app.refresh_ui();
    let picked = |app: &Application, quads: Vec<tilewright_scene::Quad>| {
        quads
            .iter()
            .map(|quad| {
                assert!(!quad.pickable);
                match app.prepared.cell_picks.get(&quad.semantic_id) {
                    Some(SelectionKey::Cell { x, y, .. }) => [*x, *y],
                    _ => panic!("a mark of no cell"),
                }
            })
            .collect::<BTreeSet<_>>()
    };
    let ground = crate::prototype::stroke_overlay(app);
    assert!(
        ground
            .iter()
            .all(|quad| quad.color == crate::workspace_render::STROKE_PREVIEW_TINT)
    );
    let heights = crate::prototype::road_style_view::styled_height_marks(app);
    assert!(
        heights
            .iter()
            .any(|quad| quad.color == crate::workspace_render::SCULPT_MARK)
            || heights.is_empty()
    );
    (picked(app, ground), picked(app, heights))
}

/// Every height and terrain value of the 8 x 6 view.
fn view_state(app: &Application) -> BTreeMap<[i64; 2], (i32, Option<String>)> {
    (0..6)
        .flat_map(|y| (0..8).map(move |x| [x, y]))
        .map(|[x, y]| ([x, y], (height(app, x, y), terrain_value(app, x, y))))
        .collect()
}

fn changed(
    before: &BTreeMap<[i64; 2], (i32, Option<String>)>,
    after: &BTreeMap<[i64; 2], (i32, Option<String>)>,
) -> (BTreeSet<[i64; 2]>, BTreeSet<[i64; 2]>) {
    let ground = before
        .iter()
        .filter(|(at, (_, value))| &after[*at].1 != value)
        .map(|(at, _)| *at)
        .collect();
    let heights = before
        .iter()
        .filter(|(at, (height, _))| after[*at].0 != *height)
        .map(|(at, _)| *at)
        .collect();
    (ground, heights)
}

#[test]
fn the_road_rule_lists_the_styles_and_a_terrain_or_palette_goes_back() {
    let (_temporary, mut app) = road_application(1, styled(|_| {}));
    let texts = sidebar_texts(&mut app);
    let road = texts
        .iter()
        .position(|text| text == "Road: click points, Enter builds")
        .unwrap();
    assert_eq!(
        texts[road + 1..road + 4],
        [
            "Road style: brook".to_owned(),
            "Road style: lane".to_owned(),
            "Road style: trail".to_owned(),
        ]
    );
    // Only with the Road rule.
    press(&mut app, Keycode::F).unwrap();
    assert_eq!(app.tools.terrain_rule(), TerrainRule::Brush);
    assert!(
        !sidebar_texts(&mut app)
            .iter()
            .any(|text| text.starts_with("Road style"))
    );
    let refused = app.control(Control::RoadStyle("lane".into())).unwrap_err();
    assert!(refused.contains("Road rule"), "{refused}");
    for _ in 0..3 {
        press(&mut app, Keycode::F).unwrap();
    }
    // Choosing one marks it and nothing else; the brush rows say whose
    // width it is and are laid out disabled.
    app.control(Control::RoadStyle("lane".into())).unwrap();
    app.refresh_ui();
    let active: Vec<_> = app
        .ui
        .widgets
        .iter()
        .filter(|widget| widget.active && widget.control.is_some())
        .filter_map(|widget| widget.control.clone())
        .collect();
    assert!(active.contains(&Control::RoadStyle("lane".into())));
    assert!(!active.iter().any(|control| matches!(
        control,
        Control::Palette { .. } | Control::ScatterPalette(_)
    )));
    let texts = sidebar_texts(&mut app);
    assert!(
        texts.contains(&"Brush: style lane, square 1x1".to_owned()),
        "{texts:?}"
    );
    assert!(
        app.ui
            .widgets
            .iter()
            .filter(|widget| matches!(
                widget.control,
                Some(Control::BrushSize(_) | Control::BrushShape)
            ))
            .all(|widget| !widget.enabled)
    );
    assert!(app.status_label().starts_with("Ready."));
    // A road drawn with the style keeps its points when sand is chosen
    // again, which makes it a plain road.
    click(&mut app, [0, 1]).unwrap();
    click(&mut app, [4, 1]).unwrap();
    assert!(
        app.status_label()
            .starts_with("Road style lane by terrain, kept walkable: 2 points")
    );
    app.control(Control::Palette {
        grid: "floor".into(),
        prototype: "sand".into(),
    })
    .unwrap();
    assert_eq!(app.tools.road_style_choice(), None);
    assert_eq!(points(&app), [[0, 1], [4, 1]]);
    assert!(
        app.status_label()
            .starts_with("Road of sand by terrain: 2 points")
    );
    app.control(Control::RoadStyle("trail".into())).unwrap();
    assert_eq!(points(&app), [[0, 1], [4, 1]]);
    app.control(Control::ScatterPalette("speckle".into()))
        .unwrap();
    assert_eq!(app.tools.road_style_choice(), None);
    assert!(
        app.status_label()
            .starts_with("Road from palette speckle (seed ")
    );
    // F ends the road and the style with it.
    press(&mut app, Keycode::F).unwrap();
    assert!(app.tools.road().is_none());
    assert_eq!(
        app.status_label(),
        "Road dropped: the rule changed; nothing was prepared."
    );
}

/// For a fixed set of random roads with each style, top-down or
/// isometric: the white marks are exactly the ground cells the engine
/// plans and Enter paints, the magenta marks exactly the heights it plans
/// and changes, the recorded heights are those sampled at the clicks,
/// and one Undo puts the World back byte for byte.
#[allow(clippy::too_many_lines)]
fn previews_what_enter_saves(prepare: fn(&Path)) {
    let (temporary, mut app) = style_application("lane", prepare);
    // Without the slope check a radius-0 road may run diagonally.
    press(&mut app, Keycode::J).unwrap();
    let mut lines = Lines(0x0a0d);
    let mut built = BTreeMap::<&str, usize>::new();
    // The last point and recorded bed of the brook saved last, while it
    // is the last change saved: what a brook begun there continues.
    let mut last_brook: Option<([i64; 2], i32)> = None;
    for case in 0..15 {
        let style = ["lane", "brook", "trail"][case % 3];
        app.control(Control::RoadStyle(style.into())).unwrap();
        let count = 2 + lines.next(3);
        let mut clicked = Vec::new();
        for _ in 0..count {
            let at = [lines.next(8), lines.next(6)];
            // The two tiles whose height is refused are left out here;
            // they are tested on their own.
            if at == [6, 0] || at == [7, 5] {
                continue;
            }
            click(&mut app, at).unwrap();
            if clicked.last() != Some(&at) {
                clicked.push(at);
            }
        }
        if clicked.len() < 2 {
            press(&mut app, Keycode::Escape).unwrap();
            continue;
        }
        assert_eq!(points(&app), clicked, "case {case}");
        let road = recorded(&app);
        let expected: Option<Vec<i32>> = match style {
            "lane" => Some(clicked.iter().map(|&[x, y]| height(&app, x, y)).collect()),
            "brook" => Some(
                clicked
                    .iter()
                    .enumerate()
                    .map(|(index, &[x, y])| {
                        // A brook begun where the last one ended continues
                        // its bed.
                        match last_brook {
                            Some((end, bed)) if index == 0 && end == [x, y] => bed,
                            _ => height(&app, x, y) - 2,
                        }
                    })
                    .collect(),
            ),
            _ => None,
        };
        assert_eq!(road.heights, expected, "case {case}");
        let (ground_marks, height_marks) = marked(&mut app);
        let plan = app.session.draw_road_changes(
            "main",
            0,
            &road,
            app.session.history().document().revision(),
        );
        let label = app.status_label();
        let Ok(plan) = plan else {
            assert!(label.contains("Enter prepares nothing: "), "{label}");
            assert!(ground_marks.is_empty() && height_marks.is_empty());
            assert!(press(&mut app, Keycode::Return).is_err());
            press(&mut app, Keycode::Escape).unwrap();
            continue;
        };
        let planned_ground: BTreeSet<_> = plan.ground.iter().map(|(at, _, _)| *at).collect();
        let planned_heights: BTreeSet<_> = plan.heights.iter().map(|(at, _, _)| *at).collect();
        assert_eq!(ground_marks, planned_ground, "case {case}");
        assert_eq!(height_marks, planned_heights, "case {case}");
        assert!(
            label.contains(&format!(
                "{} points, {} ground cell",
                clicked.len(),
                planned_ground.len()
            )),
            "{label}"
        );
        assert!(label.starts_with(&format!("Road style {style}")), "{label}");
        let before = view_state(&app);
        let written = fs::read(temporary.path().join(MAIN)).unwrap();
        let (undo, _) = app.session.history().depths();
        press(&mut app, Keycode::Return).unwrap();
        assert!(app.tools.road().is_none());
        assert_eq!(app.session.history().depths(), (undo + 1, 0));
        // What was saved is the very action the tools recorded.
        let Action::DrawRoad {
            points: saved,
            heights: saved_heights,
            style: saved_style,
            radius,
            seed,
            ..
        } = last_step(&app)
        else {
            panic!("a styled road saves one draw_road");
        };
        assert_eq!(
            (saved, saved_heights, saved_style, radius, seed),
            (road.points, road.heights, road.style, None, road.seed)
        );
        assert_eq!(
            changed(&before, &view_state(&app)),
            (planned_ground, planned_heights),
            "case {case}"
        );
        *built.entry(style).or_default() += 1;
        last_brook = (style == "brook").then(|| {
            let heights = recorded_heights(&app);
            (*clicked.last().unwrap(), *heights.last().unwrap())
        });
        // Every other road is undone: one step puts the World back, and
        // forgets the brook's end.
        if case % 2 == 0 {
            last_brook = None;
            press(&mut app, Keycode::Z).unwrap();
            assert_eq!(view_state(&app), before, "case {case}");
            assert_eq!(fs::read(temporary.path().join(MAIN)).unwrap(), written);
        }
    }
    assert!(built.values().all(|&count| count >= 1), "{built:?}");
    assert_eq!(built.len(), 3, "{built:?}");
}

#[test]
fn a_top_down_styled_road_previews_exactly_what_enter_saves() {
    previews_what_enter_saves(|_| {});
}

#[test]
fn an_isometric_styled_road_previews_exactly_what_enter_saves() {
    previews_what_enter_saves(wide_isometric);
}

#[test]
fn a_continued_brook_starts_on_the_bed_it_left() {
    let (_temporary, mut app) = style_application("brook", |_| {});
    click(&mut app, [0, 2]).unwrap();
    click(&mut app, [4, 2]).unwrap();
    // Ground 2 at (4, 2): the bed is 0; at (0, 2) -4.
    assert_eq!(recorded(&app).heights, Some(vec![-4, 0]));
    press(&mut app, Keycode::Return).unwrap();
    assert_eq!(height(&app, 4, 2), 0);
    // From the end, the same style: the recorded bed, not 0 - 2.
    click(&mut app, [4, 2]).unwrap();
    click(&mut app, [4, 5]).unwrap();
    assert_eq!(recorded(&app).heights, Some(vec![0, -3]));
    press(&mut app, Keycode::Return).unwrap();
    assert_eq!(height(&app, 4, 2), 0);
    // Clicking the second brook's end begins a road that continues it.
    click(&mut app, [4, 5]).unwrap();
    assert_eq!(
        app.tools.road().unwrap().continues().map(|end| end.bed),
        Some(-3)
    );
    press(&mut app, Keycode::Escape).unwrap();
    // An Undo forgets the end: the same tile begins a road that continues
    // nothing, and the first brook's joint reads its ground again.
    press(&mut app, Keycode::Z).unwrap();
    click(&mut app, [4, 5]).unwrap();
    assert!(app.tools.road().unwrap().continues().is_none());
    press(&mut app, Keycode::Escape).unwrap();
    click(&mut app, [4, 2]).unwrap();
    click(&mut app, [7, 2]).unwrap();
    assert_eq!(recorded(&app).heights, Some(vec![-2, 3]));
    press(&mut app, Keycode::Escape).unwrap();
    // A brook begun where a lane ended reads the ground there.
    app.control(Control::RoadStyle("lane".into())).unwrap();
    click(&mut app, [0, 0]).unwrap();
    click(&mut app, [3, 0]).unwrap();
    press(&mut app, Keycode::Return).unwrap();
    app.control(Control::RoadStyle("brook".into())).unwrap();
    click(&mut app, [3, 0]).unwrap();
    click(&mut app, [3, 3]).unwrap();
    assert_eq!(
        app.tools
            .road()
            .unwrap()
            .continues()
            .map(|end| end.style.as_str()),
        Some("lane")
    );
    assert_eq!(recorded(&app).heights, Some(vec![1, -2]));
}

#[test]
fn a_click_whose_height_would_be_refused_adds_no_point() {
    let (_temporary, mut app) = style_application("brook", |_| {});
    // A carve checks its bed: 20 less 2 is 18, outside.
    let refused = click(&mut app, [6, 0]).unwrap_err();
    assert_eq!(
        refused,
        "Road refused: the bed under tile (6, 0) would be at height 18, its ground 20 less style brook's depth 2, outside the granted range -8 to 8; click a tile whose ground is from -6 to 10."
    );
    assert!(app.tools.road().is_none());
    click(&mut app, [0, 0]).unwrap();
    let refused = click(&mut app, [7, 5]).unwrap_err();
    assert!(
        refused.starts_with("Road refused: the bed under tile (7, 5) would be at height -9"),
        "{refused}"
    );
    assert_eq!(points(&app), [[0, 0]]);
    // A grade takes (7, 5) at -7; a style without heights takes any tile.
    app.control(Control::RoadStyle("lane".into())).unwrap();
    click(&mut app, [7, 5]).unwrap();
    app.control(Control::RoadStyle("trail".into())).unwrap();
    click(&mut app, [6, 0]).unwrap();
    assert_eq!(points(&app), [[0, 0], [7, 5], [6, 0]]);
    // Back to a style with heights: the point is refused at Enter.
    app.control(Control::RoadStyle("lane".into())).unwrap();
    let label = app.status_label();
    assert_eq!(
        label,
        "Road style lane: 3 points; Enter prepares nothing: Road refused: tile (6, 0) has height 20, outside the granted range -8 to 8; click on a tile inside it."
    );
    assert!(press(&mut app, Keycode::Return).is_err());
    press(&mut app, Keycode::Backspace).unwrap();
    // A diagonal radius-0 road cannot be checked for slope: J off.
    press(&mut app, Keycode::J).unwrap();
    press(&mut app, Keycode::Return).unwrap();
    assert!(matches!(last_step(&app), Action::DrawRoad { .. }));
}

#[test]
fn j_and_g_set_what_the_road_records() {
    let (_temporary, mut app) = style_application("lane", |_| {});
    click(&mut app, [0, 1]).unwrap();
    click(&mut app, [3, 1]).unwrap();
    let road = recorded(&app);
    assert!(road.check_walkable && road.by_terrain);
    press(&mut app, Keycode::J).unwrap();
    press(&mut app, Keycode::G).unwrap();
    let road = recorded(&app);
    assert!(!road.check_walkable && !road.by_terrain);
    assert!(app.status_label().starts_with("Road style lane: 2 points"));
    press(&mut app, Keycode::Return).unwrap();
    let Action::DrawRoad {
        check_walkable,
        by_terrain,
        ..
    } = last_step(&app)
    else {
        panic!("a styled road saves one draw_road");
    };
    assert!(!check_walkable && !by_terrain);
    press(&mut app, Keycode::J).unwrap();
    press(&mut app, Keycode::G).unwrap();
    // A style without heights: the row says so, J is refused and the
    // toggle stays.
    app.control(Control::RoadStyle("trail".into())).unwrap();
    // The walkable row is the sidebar's last: scroll to it.
    app.sidebar_scroll = usize::MAX;
    let texts = sidebar_texts(&mut app);
    app.sidebar_scroll = 0;
    assert!(
        texts.contains(&"Keep walkable: not for this style".to_owned()),
        "{texts:?}"
    );
    let refused = press(&mut app, Keycode::J).unwrap_err();
    assert_eq!(
        refused,
        "Keep walkable is not for road style trail: it changes no heights, so there is no slope to check."
    );
    assert!(app.tools.keep_walkable());
    click(&mut app, [0, 1]).unwrap();
    click(&mut app, [3, 1]).unwrap();
    let road = recorded(&app);
    assert!(!road.check_walkable && road.by_terrain && road.heights.is_none());
    assert!(
        app.status_label()
            .starts_with("Road style trail by terrain: 2 points")
    );
}

#[test]
fn a_palette_style_draws_its_seed_at_the_first_point() {
    let (temporary, mut app) = style_application("brook", |_| {});
    click(&mut app, [0, 1]).unwrap();
    let seed = app.tools.road().unwrap().seed().unwrap();
    click(&mut app, [5, 1]).unwrap();
    assert_eq!(app.tools.road().unwrap().seed(), Some(seed));
    assert!(
        app.status_label()
            .starts_with(&format!("Road style brook (seed {seed}) by terrain"))
    );
    app.capture("styled").unwrap();
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(temporary.path().join("evidence/styled.json")).unwrap())
            .unwrap();
    let road = &record["road"];
    assert_eq!(road["style"], "brook");
    assert_eq!(road["seed"], seed);
    assert_eq!(road["heights"], serde_json::json!([-3, 2]));
    assert_eq!(road["radius"], serde_json::Value::Null);
    assert_eq!(road["check_walkable"], true);
    assert_eq!(road["by_terrain"], true);
    assert!(road["ground"].as_u64().unwrap() > 0, "{road}");
    press(&mut app, Keycode::Return).unwrap();
    let Action::DrawRoad {
        seed: recorded_seed,
        ..
    } = last_step(&app)
    else {
        panic!("a styled road saves one draw_road");
    };
    assert_eq!(recorded_seed, Some(seed));
    // A style without a palette records none.
    app.control(Control::RoadStyle("lane".into())).unwrap();
    click(&mut app, [0, 4]).unwrap();
    click(&mut app, [5, 4]).unwrap();
    assert_eq!(recorded(&app).seed, None);
}

#[test]
fn backspace_esc_and_the_brush_keys_with_a_style() {
    let (_temporary, mut app) = style_application("lane", |_| {});
    let brush = app.tools.brush();
    let refused = press(&mut app, Keycode::RightBracket).unwrap_err();
    assert_eq!(
        refused,
        "Road style lane draws its own width, square 1x1: [, ] and B shape the brush for terrain and palette roads."
    );
    assert!(press(&mut app, Keycode::B).is_err());
    assert_eq!(app.tools.brush(), brush);
    click(&mut app, [0, 0]).unwrap();
    assert_eq!(
        app.status_label(),
        "Road style lane by terrain, kept walkable: 1 point; click the next point, Backspace removes it, Esc drops it."
    );
    let (ground, heights) = marked(&mut app);
    assert!(ground.is_empty() && heights.is_empty());
    let refused = press(&mut app, Keycode::Return).unwrap_err();
    assert!(refused.contains("A road needs two points"), "{refused}");
    click(&mut app, [3, 0]).unwrap();
    click(&mut app, [3, 3]).unwrap();
    press(&mut app, Keycode::Backspace).unwrap();
    assert_eq!(points(&app), [[0, 0], [3, 0]]);
    assert_eq!(recorded(&app).heights, Some(vec![0, 3]));
    // The road fence holds as for a plain road.
    assert_eq!(press(&mut app, Keycode::Z).unwrap_err(), ROAD_IN_PROGRESS);
    press(&mut app, Keycode::Escape).unwrap();
    assert!(app.tools.road().is_none());
    assert_eq!(app.session.history().depths(), (0, 0));
    assert_eq!(app.tools.mode(), ToolMode::Terrain);
    assert_eq!(
        app.tools
            .road_style_choice()
            .map(|style| style.name.as_str()),
        Some("lane")
    );
    assert_eq!(app.status_label(), "Road dropped; nothing was prepared.");
}

/// The by-hand walkthrough of docs/OFFLINE-PROTOTYPE.md, "Drawing a road
/// style", step by step on the same copy.
#[test]
fn the_documented_walkthrough_holds() {
    let (_temporary, mut app) = road_application(1, |root| {
        heights(root, -8, 8, |x, y| x - y);
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["road_styles"] = serde_json::json!([
                {"name": "river", "grid": "floor", "center": {"value": "sand"}, "radius": 0,
                    "bank": {"palette": "speckle", "width": 1}, "heights": {"carve": 2}},
                {"name": "lane", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
                    "heights": "grade"},
            ]);
        });
    });
    app.control(Control::RoadStyle("river".into())).unwrap();
    let refused = press(&mut app, Keycode::RightBracket).unwrap_err();
    assert!(refused.starts_with("Road style river draws its own width"));
    click(&mut app, [0, 1]).unwrap();
    click(&mut app, [5, 1]).unwrap();
    let seed = app.tools.road().unwrap().seed().unwrap();
    let (ground, heights) = marked(&mut app);
    assert_eq!((ground.len(), heights.len()), (12, 6));
    assert_eq!(
        app.status_label(),
        format!(
            "Road style river (seed {seed}) by terrain: 2 points, 12 ground cells and 6 heights to change; Enter builds it, Backspace removes a point, Esc drops it."
        )
    );
    press(&mut app, Keycode::Return).unwrap();
    assert_eq!(height(&app, 3, 1), 0);
    click(&mut app, [5, 1]).unwrap();
    click(&mut app, [5, 4]).unwrap();
    assert_eq!(recorded(&app).heights, Some(vec![2, -1]));
    press(&mut app, Keycode::Return).unwrap();
    assert_eq!(height(&app, 5, 1), 2);
    assert_eq!(app.session.history().depths(), (2, 0));
    press(&mut app, Keycode::Z).unwrap();
    press(&mut app, Keycode::Z).unwrap();
    assert_eq!(app.session.history().depths(), (0, 2));
    assert_eq!(height(&app, 3, 1), 2);
    app.control(Control::RoadStyle("lane".into())).unwrap();
    click(&mut app, [0, 4]).unwrap();
    click(&mut app, [6, 4]).unwrap();
    assert_eq!(recorded(&app).heights, Some(vec![-4, 2]));
    press(&mut app, Keycode::Return).unwrap();
    for x in 0..7 {
        assert_eq!(terrain_value(&app, x, 4).as_deref(), Some("sand"));
    }
}

#[test]
fn the_star_row_says_a_road_style_cannot_be_a_favourite() {
    use crate::prototype::favourites_view::{Personal, STAR, STYLE_CHOSEN};
    let (temporary, mut app) = style_application("lane", |_| {});
    let file = format!(
        r#"{{"format": "{}", "terrain": [{{"grid": "floor", "value": "sand"}}]}}"#,
        tilewright_editor_ui::favourites::FORMAT
    );
    let directory = super::favourites::palettes_directory(temporary.path(), file.as_bytes());
    app.favourites = Some(Personal::open(tilewright_source::SourceRoot::new(&directory)).unwrap());
    let star = |app: &mut Application| {
        app.refresh_ui();
        app.ui
            .widgets
            .iter()
            .find(|widget| widget.control == Some(Control::FavouriteStar))
            .map(|widget| (widget.text.clone(), widget.enabled))
    };
    assert_eq!(star(&mut app), Some((STYLE_CHOSEN.into(), false)));
    assert_eq!(
        app.control(Control::FavouriteStar).unwrap_err(),
        "Favourites not saved: road styles cannot be favourites; choose a terrain value or palette first"
    );
    app.control(Control::Palette {
        grid: "floor".into(),
        prototype: "grass".into(),
    })
    .unwrap();
    assert_eq!(star(&mut app), Some((STAR.into(), true)));
}

/// The bounds of the sidebar list's row of each of `controls`, laid out
/// now (scrolled to the top).
fn bounds_of(app: &mut Application, controls: &[Control]) -> Vec<crate::workspace_ui::Rect> {
    app.refresh_ui();
    controls
        .iter()
        .map(|control| {
            app.ui
                .widgets
                .iter()
                // The rule row above the scrolled rows ("Rule: Road  F")
                // carries a rule control too; the list's own rows follow.
                .find(|widget| {
                    widget.control.as_ref() == Some(control) && !widget.text.starts_with("Rule:")
                })
                .unwrap_or_else(|| panic!("no row for {control:?}"))
                .bounds
        })
        .collect()
}

#[test]
fn choosing_and_leaving_road_moves_no_rule_row() {
    let (_temporary, mut app) = road_application(1, styled(|_| {}));
    let rules: Vec<Control> = TerrainRule::ALL
        .into_iter()
        .map(Control::TerrainRule)
        .collect();
    // From Brush, through each rule, by the rows themselves: the rule
    // rows, the Road row among them, keep their bounds while the three
    // style rows come and go below them.
    app.control(Control::TerrainRule(TerrainRule::Brush))
        .unwrap();
    let before = bounds_of(&mut app, &rules);
    assert!(
        !sidebar_texts(&mut app)
            .iter()
            .any(|text| text.starts_with("Road style"))
    );
    app.control(Control::TerrainRule(TerrainRule::Road))
        .unwrap();
    assert_eq!(bounds_of(&mut app, &rules), before);
    assert_eq!(
        sidebar_texts(&mut app)
            .iter()
            .filter(|text| text.starts_with("Road style"))
            .count(),
        3
    );
    app.control(Control::RoadStyle("lane".into())).unwrap();
    assert_eq!(bounds_of(&mut app, &rules), before);
    app.control(Control::TerrainRule(TerrainRule::Fill))
        .unwrap();
    assert_eq!(bounds_of(&mut app, &rules), before);
    app.control(Control::TerrainRule(TerrainRule::Road))
        .unwrap();
    assert_eq!(bounds_of(&mut app, &rules), before);
}

#[test]
fn the_plan_is_made_once_per_road_and_world() {
    let (_temporary, mut app) = style_application("brook", |_| {});
    click(&mut app, [0, 1]).unwrap();
    click(&mut app, [5, 1]).unwrap();
    let _ = marked(&mut app);
    let made = app.styled_plans.built.get();
    for _ in 0..3 {
        let _ = marked(&mut app);
        let _ = app.status_label();
        crate::prototype::workspace_presentation(&mut app).unwrap();
    }
    assert_eq!(app.styled_plans.built.get(), made);
    // Another point, or another flag, is another road.
    click(&mut app, [5, 4]).unwrap();
    let _ = app.status_label();
    let _ = app.status_label();
    assert_eq!(app.styled_plans.built.get(), made + 1);
    press(&mut app, Keycode::J).unwrap();
    let _ = app.status_label();
    assert_eq!(app.styled_plans.built.get(), made + 2);
}

/// The wall table: a run along x a lamp, along y a bush, an east end
/// (joined only to the west, mask 8) a stone, every other mask a crate.
fn wall_pieces() -> serde_json::Value {
    serde_json::Value::Object(
        (1..=15u8)
            .map(|mask| {
                let proto = match mask {
                    10 => "lamp",
                    5 => "bush",
                    8 => "stone",
                    _ => "crate",
                };
                (mask.to_string(), serde_json::json!(proto))
            })
            .collect(),
    )
}

/// The sample with the style `fence`: centre sand, radius 1, walls
/// [`wall_pieces`], no heights.
fn fenced(root: &Path) {
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["road_styles"] = serde_json::json!([
            {"name": "fence", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
                "walls": {"pieces": wall_pieces()}},
        ]);
    });
}

/// The prototypes of the top-level objects on plane tile `at`, bottom
/// first.
fn stack(app: &Application, at: [i64; 2]) -> Vec<String> {
    app.session.world().planes()["main"].chunks[&(0, 0, 0)]
        .objects
        .iter()
        .filter(|object| object.at.map(|[x, y]| [i64::from(x), i64::from(y)]) == Some(at))
        .map(|object| object.proto.clone())
        .collect()
}

/// The tiles the wall marks sit on, green (new pieces) and blue (turned
/// pieces), read back through the cell picks.
fn wall_marked(app: &mut Application) -> (BTreeSet<[i64; 2]>, BTreeSet<[i64; 2]>) {
    app.refresh_ui();
    let marks = crate::prototype::road_style_view::styled_wall_marks(app);
    let tiles = |color| {
        marks
            .iter()
            .filter(|quad| quad.color == color)
            .map(
                |quad| match app.prepared.cell_picks.get(&quad.semantic_id) {
                    Some(SelectionKey::Cell { x, y, .. }) => [*x, *y],
                    _ => panic!("a mark of no cell"),
                },
            )
            .collect::<BTreeSet<_>>()
    };
    (
        tiles(crate::workspace_render::WALL_PIECE_MARK),
        tiles(crate::workspace_render::WALL_TURN_MARK),
    )
}

/// The wall pieces and turned pieces of the engine's plan for the road
/// being drawn, as (tile, prototype).
type Walls = (Vec<([i64; 2], String)>, Vec<([i64; 2], String)>);
fn planned_walls(app: &Application) -> Walls {
    let plan = app
        .session
        .draw_road_changes(
            "main",
            0,
            &recorded(app),
            app.session.history().document().revision(),
        )
        .unwrap();
    (
        plan.walls
            .pieces
            .iter()
            .map(|piece| (piece.at, piece.proto.to_owned()))
            .collect(),
        plan.walls
            .reoriented
            .iter()
            .map(|piece| (piece.at, piece.to.to_owned()))
            .collect(),
    )
}

#[test]
fn a_walled_style_previews_its_pieces_and_turns_as_enter_saves_them() {
    let (temporary, mut app) = road_application(1, fenced);
    app.control(Control::RoadStyle("fence".into())).unwrap();
    click(&mut app, [1, 1]).unwrap();
    click(&mut app, [5, 1]).unwrap();
    let (pieces, turned) = planned_walls(&app);
    assert_eq!(
        pieces,
        [
            ([1, 1], "crate".to_owned()),
            ([2, 1], "lamp".to_owned()),
            ([3, 1], "lamp".to_owned()),
            ([4, 1], "lamp".to_owned()),
            ([5, 1], "stone".to_owned()),
        ]
    );
    assert!(turned.is_empty());
    let (green, blue) = wall_marked(&mut app);
    assert_eq!(green, pieces.iter().map(|(at, _)| *at).collect());
    assert!(blue.is_empty());
    let label = app.status_label();
    assert!(
        label.contains(", 0 heights, 5 wall pieces and 0 turned pieces to change; Enter builds it"),
        "{label}"
    );
    press(&mut app, Keycode::Return).unwrap();
    for (at, proto) in &pieces {
        assert_eq!(stack(&app, *at), std::slice::from_ref(proto), "{at:?}");
    }
    // A wall begun beside its east end, (5, 1), joins it: the new first piece
    // and the old end piece, turned, as planned.
    let written = fs::read(temporary.path().join(MAIN)).unwrap();
    click(&mut app, [5, 2]).unwrap();
    click(&mut app, [5, 4]).unwrap();
    let (pieces, turned) = planned_walls(&app);
    assert_eq!(turned, [([5, 1], "crate".to_owned())]);
    assert_eq!(pieces.len(), 3);
    let (green, blue) = wall_marked(&mut app);
    assert_eq!(green, pieces.iter().map(|(at, _)| *at).collect());
    assert_eq!(blue, BTreeSet::from([[5, 1]]));
    let label = app.status_label();
    assert!(
        label.contains("3 wall pieces and 1 turned piece to change"),
        "{label}"
    );
    let road = recorded(&app);
    app.capture("walled").unwrap();
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(temporary.path().join("evidence/walled.json")).unwrap())
            .unwrap();
    assert_eq!(record["road"]["wall_pieces"], 3);
    assert_eq!(record["road"]["turned_pieces"], 1);
    assert_eq!(record["road"]["turned"], serde_json::json!([[5, 1]]));
    press(&mut app, Keycode::Return).unwrap();
    let Action::DrawRoad { points, .. } = last_step(&app) else {
        panic!("a styled road saves one draw_road");
    };
    assert_eq!(points, road.points);
    for (at, proto) in &pieces {
        assert_eq!(stack(&app, *at), std::slice::from_ref(proto), "{at:?}");
    }
    assert_eq!(stack(&app, [5, 1]), ["crate".to_owned()]);
    // One Undo takes the joined wall away and turns the end back.
    press(&mut app, Keycode::Z).unwrap();
    assert_eq!(fs::read(temporary.path().join(MAIN)).unwrap(), written);
    assert_eq!(stack(&app, [5, 1]), ["stone".to_owned()]);
    // Drawn again over itself it skips the tiles, and a piece on another
    // object is said so.
    click(&mut app, [1, 2]).unwrap();
    click(&mut app, [4, 2]).unwrap();
    let label = app.status_label();
    assert!(
        label.contains(" 1 piece goes on top of other objects."),
        "{label}"
    );
    press(&mut app, Keycode::Escape).unwrap();
    click(&mut app, [1, 1]).unwrap();
    click(&mut app, [4, 1]).unwrap();
    let label = app.status_label();
    assert!(
        label.ends_with(
            "Enter prepares nothing: road changes nothing: every covered cell already holds its value, 0 graded cells are already at their height and 0 in map chunks that do not exist, and all 4 wall tiles already hold a piece of this style"
        ),
        "{label}"
    );
    press(&mut app, Keycode::Escape).unwrap();
    // Begun on a piece of the wall, that tile is skipped and said so.
    click(&mut app, [3, 1]).unwrap();
    click(&mut app, [3, 4]).unwrap();
    let label = app.status_label();
    // It also turns one existing piece to join it, and puts a piece on
    // the sample's marker at (3, 2).
    assert_eq!(
        label,
        "Road style fence by terrain: 2 points, 6 ground cells, 0 heights, 3 wall pieces and 1 turned piece to change; Enter builds it, Backspace removes a point, Esc drops it. 1 wall tile already holds a piece of the style. 1 piece goes on top of other objects."
    );
}
