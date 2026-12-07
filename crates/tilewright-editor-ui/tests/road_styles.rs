// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The desktop's road style picker, headless
//! (`docs/OFFLINE-PROTOTYPE.md`, "Road styles"): choosing a style with the
//! Road rule and going back to a plain road; the `draw_road` a road drawn
//! with a style records (its points, heights sampled at each click, the
//! style by name, the style's own radius, its seed, the slope check and
//! matching by terrain); the sampling refusals; and a carve that
//! continues the last one. The fixture is a temporary copy of the neutral
//! sample with grants, styles and generated heights, and a view that
//! reaches past the only chunk.
use serde_json::{Value, json};
use std::{fs, path::Path};
use tilewright_editor_commands::History;
use tilewright_editor_document::WorldDocument;
use tilewright_editor_preview::{PreviewLimits, SelectionKey, loader};
use tilewright_editor_testkit::fixture_world;
use tilewright_editor_ui::road::StyledEnd;
use tilewright_editor_ui::tools::{ROAD_NEEDS_TWO, TerrainRule, ToolMode, ToolState};
use tilewright_editor_ui::{Action, Actor, Session};

const CHUNK: &str = "planes/main/layers/0/0_0.jsonc";

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
fn edit_json(root: &Path, path: &str, change: impl FnOnce(&mut Value)) {
    let path = root.join(path);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

/// The ground height of plane cell `[x, y]` of chunk `0_0`: from -6 to 6,
/// except (5, 5) at 20, outside the range, (8, 8) at 18, outside it with
/// a bed of 15 inside it under a carve of 3, and (6, 6) at -14, whose bed
/// under a carve of 3 is below it.
fn ground([x, y]: [i64; 2]) -> i32 {
    match [x, y] {
        [5, 5] => 20,
        [8, 8] => 18,
        [6, 6] => -14,
        _ => i32::try_from((x * 5 + y * 3) % 13).unwrap() - 6,
    }
}

/// The neutral sample with the view `[0, 0, 40, 32]` (chunk `0_0` and
/// eight columns with no chunk), the range -16 to 16, movement limits,
/// `grass`, `sand` and `stone` granted on `floor`, the palette `speckle`
/// and the styles `cobble` (sand, grade), `river` (stone, a speckle bank,
/// carve 3), `path` (sand, no heights) and `canal` (stone, carve 3).
fn open() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    copy_tree(&fixture_world("prototype-neutral"), root);
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile["movement"] = json!({"max_step": 4, "fall_unit": 4});
    });
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["view"]["bounds"] = json!([0, 0, 40, 32]);
        catalog["editing"]["terrain"] =
            json!([{"grid": "floor", "values": ["grass", "sand", "stone"]}]);
        catalog["editing"]["heights"] = json!({"min": -16, "max": 16});
        catalog["editing"]["palettes"] = json!([{"name": "speckle", "grid": "floor",
            "entries": [{"value": "grass", "weight": 3}, {"value": "sand", "weight": 1}]}]);
        catalog["editing"]["road_styles"] = json!([
            {"name": "cobble", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
                "heights": "grade"},
            {"name": "river", "grid": "floor", "center": {"value": "stone"}, "radius": 1,
                "bank": {"palette": "speckle", "width": 2}, "heights": {"carve": 3}},
            {"name": "path", "grid": "floor", "center": {"value": "sand"}, "radius": 0},
            {"name": "canal", "grid": "floor", "center": {"value": "stone"}, "radius": 2,
                "heights": {"carve": 3}},
        ]);
    });
    let rows: Vec<Vec<i32>> = (0..32)
        .map(|y| (0..32).map(|x| ground([x, y])).collect())
        .collect();
    edit_json(root, CHUNK, |chunk| {
        chunk["terrain"]["height"] = json!({ "rows": rows });
    });
    let document = WorldDocument::open(root).unwrap();
    let (catalog, resources) = loader::load(
        document.source(),
        document.world(),
        PreviewLimits::default(),
    )
    .unwrap();
    let session = Session::new(
        History::new(document),
        catalog,
        resources,
        Actor::new("human:road").unwrap(),
    );
    (dir, session)
}

fn cell([x, y]: [i64; 2]) -> SelectionKey {
    SelectionKey::Cell {
        plane: "main".into(),
        layer: 0,
        grid: "floor".into(),
        x,
        y,
    }
}

/// Tools in Terrain mode with the Road rule.
fn road_tools() -> ToolState {
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Terrain);
    tools.set_terrain_rule(TerrainRule::Road);
    tools
}

fn click(
    tools: &mut ToolState,
    session: &Session,
    at: [i64; 2],
    end: Option<&StyledEnd>,
) -> Result<bool, String> {
    tools.add_road_point(
        session.history().document().world(),
        session.catalog(),
        &cell(at),
        false,
        end,
    )
}

fn finish(tools: &ToolState, session: &Session) -> Result<Action, String> {
    tools.road_action(
        session.history().document().world(),
        session.catalog(),
        session.history().document().revision(),
        1,
        false,
    )
}

/// The recorded `draw_road`'s heights, seed, slope check and matching.
type Recorded = (Option<Vec<i32>>, Option<u32>, bool, bool);
fn recorded(action: &Action) -> Recorded {
    let Action::DrawRoad {
        plane,
        layer,
        radius,
        heights,
        seed,
        check_walkable,
        by_terrain,
        ..
    } = action
    else {
        panic!("a styled road records one draw_road: {action:?}");
    };
    assert_eq!((plane.as_str(), *layer, *radius), ("main", 0, None));
    (heights.clone(), *seed, *check_walkable, *by_terrain)
}

#[test]
fn a_style_is_chosen_with_the_road_rule_and_a_terrain_or_palette_goes_back() {
    let (_dir, session) = open();
    let catalog = session.catalog();
    let mut tools = ToolState::default();
    tools.set_mode(ToolMode::Terrain);
    // Only with the Road rule.
    assert!(tools.choose_road_style(catalog, "cobble").is_err());
    tools.set_terrain_rule(TerrainRule::Road);
    assert!(tools.choose_road_style(catalog, "nowhere").is_err());
    tools.choose_terrain(catalog, "floor", "sand").unwrap();
    tools.choose_road_style(catalog, "cobble").unwrap();
    assert_eq!(tools.road_style_choice().unwrap().name, "cobble");
    assert!(tools.styled_road_rule());
    assert_eq!(tools.terrain_choice(), None);
    assert_eq!(tools.terrain_grid(), Some("floor"));
    // A plain road drawn with sand keeps its points when a style of its
    // grid is chosen, and the other way round.
    tools.choose_terrain(catalog, "floor", "sand").unwrap();
    assert_eq!(tools.road_style_choice(), None);
    click(&mut tools, &session, [1, 1], None).unwrap();
    click(&mut tools, &session, [4, 1], None).unwrap();
    assert!(matches!(
        finish(&tools, &session).unwrap(),
        Action::PaintStroke { .. }
    ));
    tools.choose_road_style(catalog, "cobble").unwrap();
    assert_eq!(tools.road().unwrap().points(), [[1, 1], [4, 1]]);
    assert!(matches!(
        finish(&tools, &session).unwrap(),
        Action::DrawRoad { .. }
    ));
    tools.choose_scatter(catalog, "speckle").unwrap();
    assert_eq!(tools.road_style_choice(), None);
    // A plain scatter road again: it waits for its seed.
    assert!(tools.road_needs_seed(catalog));
    assert_eq!(
        finish(&tools, &session).unwrap_err(),
        "The road's scatter seed could not be drawn"
    );
    // Another rule ends the style with the road.
    tools.choose_road_style(catalog, "path").unwrap();
    tools.set_terrain_rule(TerrainRule::Brush);
    assert_eq!(tools.road_style_choice(), None);
    assert!(tools.road().is_none());
    assert!(!tools.styled_road_rule());
}

#[test]
fn a_grade_records_the_ground_and_a_carve_the_bed_below_it() {
    let (_dir, session) = open();
    let world = session.history().document().world();
    let points = [[1, 1], [7, 2], [7, 9]];
    for (style, expected) in [
        ("cobble", points.map(ground).to_vec()),
        ("canal", points.map(|at| ground(at) - 3).to_vec()),
    ] {
        let mut tools = road_tools();
        tools.choose_road_style(session.catalog(), style).unwrap();
        for at in points {
            assert!(click(&mut tools, &session, at, None).unwrap());
        }
        let action = finish(&tools, &session).unwrap();
        let Action::DrawRoad {
            points: recorded_points,
            style: recorded_style,
            ..
        } = &action
        else {
            panic!("a styled road records one draw_road");
        };
        assert_eq!(recorded_points, &points);
        assert_eq!(recorded_style, style);
        // Keep walkable is on by default and the profile has movement;
        // the sample's floor is the transitions' terrain layer.
        assert_eq!(
            recorded(&action),
            (
                Some(expected),
                None,
                true,
                tools.by_terrain_in(world, "floor")
            )
        );
        assert!(tools.by_terrain_in(world, "floor"));
    }
    // A style without heights records none, and no slope check, whatever
    // the toggle says.
    let mut tools = road_tools();
    tools.choose_road_style(session.catalog(), "path").unwrap();
    click(&mut tools, &session, [1, 1], None).unwrap();
    // Without heights a tile out of range or chunk is a point like any.
    click(&mut tools, &session, [5, 5], None).unwrap();
    click(&mut tools, &session, [35, 5], None).unwrap();
    assert_eq!(
        recorded(&finish(&tools, &session).unwrap()),
        (None, None, false, true)
    );
}

#[test]
fn j_and_g_record_the_slope_check_and_matching_by_terrain() {
    let (_dir, session) = open();
    let mut tools = road_tools();
    tools
        .choose_road_style(session.catalog(), "cobble")
        .unwrap();
    click(&mut tools, &session, [1, 1], None).unwrap();
    click(&mut tools, &session, [6, 1], None).unwrap();
    assert!(recorded(&finish(&tools, &session).unwrap()).2);
    tools.set_keep_walkable(false);
    assert!(!recorded(&finish(&tools, &session).unwrap()).2);
    assert!(recorded(&finish(&tools, &session).unwrap()).3);
    tools.set_match_terrain(false);
    assert!(!recorded(&finish(&tools, &session).unwrap()).3);
}

#[test]
fn a_palette_style_draws_its_seed_once_at_the_first_point() {
    let (_dir, session) = open();
    let catalog = session.catalog();
    let mut tools = road_tools();
    tools.choose_road_style(catalog, "river").unwrap();
    assert!(!tools.road_needs_seed(catalog));
    click(&mut tools, &session, [1, 1], None).unwrap();
    assert!(tools.road_needs_seed(catalog));
    click(&mut tools, &session, [6, 1], None).unwrap();
    assert_eq!(
        finish(&tools, &session).unwrap_err(),
        "The road's scatter seed could not be drawn"
    );
    tools.seed_road(77);
    tools.seed_road(78);
    assert!(!tools.road_needs_seed(catalog));
    assert_eq!(recorded(&finish(&tools, &session).unwrap()).1, Some(77));
    // A style without a palette needs no seed, and records none even when
    // the road has one.
    tools.choose_road_style(catalog, "canal").unwrap();
    assert!(!tools.road_needs_seed(catalog));
    assert_eq!(recorded(&finish(&tools, &session).unwrap()).1, None);
}

#[test]
fn a_point_whose_height_would_be_refused_is_not_added() {
    let (_dir, session) = open();
    let mut tools = road_tools();
    tools.choose_road_style(session.catalog(), "canal").unwrap();
    assert_eq!(
        click(&mut tools, &session, [34, 3], None).unwrap_err(),
        "Road needs a point with ground: tile (34, 3) has no map chunk."
    );
    assert!(tools.road().is_none());
    click(&mut tools, &session, [1, 1], None).unwrap();
    // A carve checks only the bed, as the engine does: ground 20 gives a
    // bed of 17, outside, and ground -14 one of -17, outside too.
    assert_eq!(
        click(&mut tools, &session, [5, 5], None).unwrap_err(),
        "Road refused: the bed under tile (5, 5) would be at height 17, its ground 20 less style canal's depth 3, outside the granted range -16 to 16; click a tile whose ground is from -13 to 19."
    );
    assert_eq!(
        click(&mut tools, &session, [6, 6], None).unwrap_err(),
        "Road refused: the bed under tile (6, 6) would be at height -17, its ground -14 less style canal's depth 3, outside the granted range -16 to 16; click a tile whose ground is from -13 to 19."
    );
    assert_eq!(tools.road().unwrap().points(), [[1, 1]]);
    // Ground 18 is outside the range, but its bed, 15, is inside.
    assert!(click(&mut tools, &session, [8, 8], None).unwrap());
    assert_eq!(
        recorded(&finish(&tools, &session).unwrap()).0,
        Some(vec![ground([1, 1]) - 3, 15])
    );
    assert!(tools.pop_road_point());
    // A grade checks the ground: 20 and 18 refuse in the Ramp tool's
    // words, and -14 is a height like any.
    tools
        .choose_road_style(session.catalog(), "cobble")
        .unwrap();
    assert_eq!(
        click(&mut tools, &session, [5, 5], None).unwrap_err(),
        "Road refused: tile (5, 5) has height 20, outside the granted range -16 to 16; click on a tile inside it."
    );
    assert!(click(&mut tools, &session, [8, 8], None).is_err());
    assert!(click(&mut tools, &session, [6, 6], None).unwrap());
    // One point prepares nothing.
    let mut one = road_tools();
    one.choose_road_style(session.catalog(), "cobble").unwrap();
    click(&mut one, &session, [1, 1], None).unwrap();
    assert_eq!(finish(&one, &session).unwrap_err(), ROAD_NEEDS_TWO);
}

#[test]
fn a_point_drawn_plain_is_refused_later_by_a_style_with_heights() {
    let (_dir, session) = open();
    let mut tools = road_tools();
    tools
        .choose_terrain(session.catalog(), "floor", "sand")
        .unwrap();
    click(&mut tools, &session, [1, 1], None).unwrap();
    click(&mut tools, &session, [34, 1], None).unwrap();
    tools
        .choose_road_style(session.catalog(), "cobble")
        .unwrap();
    let refused = tools
        .styled_road(session.history().document().world(), session.catalog())
        .unwrap()
        .unwrap_err();
    assert_eq!(
        refused,
        "Road needs a point with ground: tile (34, 1) has no map chunk."
    );
    // Backspace takes the point and its sample away.
    assert!(tools.pop_road_point());
    click(&mut tools, &session, [3, 4], None).unwrap();
    assert_eq!(
        recorded(&finish(&tools, &session).unwrap()).0,
        Some(vec![ground([1, 1]), ground([3, 4])])
    );
    assert!(tools.pop_road_point());
    assert!(!tools.pop_road_point());
    assert!(tools.road().is_none());
    // Esc drops a road, sample and all.
    click(&mut tools, &session, [1, 1], None).unwrap();
    assert!(tools.drop_road());
    assert!(tools.road().is_none());
}

#[test]
fn a_carve_begun_on_the_last_end_continues_its_bed() {
    let (_dir, session) = open();
    let end = StyledEnd {
        plane: "main".into(),
        layer: 0,
        style: "canal".into(),
        point: [4, 4],
        bed: -11,
    };
    let carve = |style: &str, first: [i64; 2], end: &StyledEnd| {
        let mut tools = road_tools();
        tools.choose_road_style(session.catalog(), style).unwrap();
        click(&mut tools, &session, first, Some(end)).unwrap();
        // A river's bank draws from a palette; a canal records no seed.
        tools.seed_road(1);
        // Later clicks pass the end too: only the first point reads it.
        click(&mut tools, &session, [9, 4], Some(end)).unwrap();
        recorded(&finish(&tools, &session).unwrap()).0.unwrap()
    };
    // The same style from the end: the recorded bed, not the ground less
    // the depth.
    assert_eq!(carve("canal", [4, 4], &end), [-11, ground([9, 4]) - 3]);
    // Another point, another style or another layer: ground less depth.
    assert_eq!(
        carve("canal", [3, 4], &end),
        [ground([3, 4]) - 3, ground([9, 4]) - 3]
    );
    assert_eq!(
        carve("river", [4, 4], &end)[0],
        ground([4, 4]) - 3,
        "a river does not continue a canal"
    );
    let other = StyledEnd {
        layer: 1,
        ..end.clone()
    };
    assert_eq!(carve("canal", [4, 4], &other)[0], ground([4, 4]) - 3);
    // A grade never reads the end: the ground there is the road's height.
    let graded = StyledEnd {
        style: "cobble".into(),
        ..end.clone()
    };
    assert_eq!(carve("cobble", [4, 4], &graded)[0], ground([4, 4]));
    // A recorded bed outside the range now is refused, not clamped.
    let deep = StyledEnd { bed: -20, ..end };
    let mut tools = road_tools();
    tools.choose_road_style(session.catalog(), "canal").unwrap();
    assert!(
        click(&mut tools, &session, [4, 4], Some(&deep))
            .unwrap_err()
            .contains("riverbed this road continues at (4, 4) is at height -20")
    );
}

#[test]
fn a_styled_end_is_read_from_a_draw_road_with_heights_only() {
    let (_dir, session) = open();
    let mut tools = road_tools();
    tools.choose_road_style(session.catalog(), "canal").unwrap();
    click(&mut tools, &session, [1, 1], None).unwrap();
    click(&mut tools, &session, [6, 2], None).unwrap();
    let action = finish(&tools, &session).unwrap();
    assert_eq!(
        StyledEnd::of(&action),
        Some(StyledEnd {
            plane: "main".into(),
            layer: 0,
            style: "canal".into(),
            point: [6, 2],
            bed: ground([6, 2]) - 3,
        })
    );
    tools.choose_road_style(session.catalog(), "path").unwrap();
    assert_eq!(StyledEnd::of(&finish(&tools, &session).unwrap()), None);
    assert_eq!(StyledEnd::of(&Action::Undo), None);
}
