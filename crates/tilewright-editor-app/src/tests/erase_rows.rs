// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Terrain mode's Empty rows and its Match by terrain toggle, through the
//! application object and real SDL pointer and key events: an Empty row
//! ("Clear override" on a grid transitions draw into) on each grid whose
//! catalog entry grants erasing, which makes the brush, Fill, Replace and
//! Road write the empty value; and Match by terrain (G), on by default on
//! the profile's transitions terrain layer and not offered elsewhere,
//! which the strokes, fills and roads record as `by_terrain`
//! (decisions/0014-erase.md, decisions/0016-by-terrain.md). Every world
//! is a temporary copy of the MIT neutral sample, changed as each test
//! says.
use super::fixtures::edit_json;
use super::road::{click, press};
use super::sculpt_mode::{drag, release};
use super::zones::{button, key, route, zone_application};
use super::{acknowledge_ui, cell_pixel, terrain_value};
use crate::prototype::{
    Application, MATCH_TERRAIN_MODE, MATCH_TERRAIN_NO_TRANSITIONS, match_terrain_elsewhere,
};
use crate::workspace_ui::Control;
use sdl3::{event::Event, keyboard::Keycode};
use serde_json::json;
use std::path::Path;
use tilewright_editor_ui::Action;
use tilewright_editor_ui::tools::{TerrainRule, ToolMode};

/// Grant erasing on `floor` (with `edge_erase`, on `edge` too, whose
/// value is `grass_edge_15`; without, `edge` grants that value alone).
fn erasing(edge_erase: bool) -> impl FnOnce(&Path) {
    move |root| {
        edit_json(root, "preview.jsonc", |catalog| {
            catalog["editing"]["terrain"] = json!([
                {"grid": "floor", "values": ["grass", "sand"], "erase": true},
                {"grid": "edge", "values": ["grass_edge_15"], "erase": edge_erase},
            ]);
        });
    }
}

/// Give the grass terrain the variant `grass_edge_15` and grant it on
/// `floor`.
fn with_variant(root: &Path) {
    edit_json(root, "profile/transitions.jsonc", |transitions| {
        transitions["terrains"][1]["protos"] = json!(["grass", "grass_edge_15"]);
    });
    edit_json(root, "preview.jsonc", |catalog| {
        catalog["editing"]["terrain"] =
            json!([{"grid": "floor", "values": ["grass", "sand", "grass_edge_15"]}]);
    });
}

/// The profile without terrain transitions.
fn without_transitions(root: &Path) {
    edit_json(root, "profile/profile.jsonc", |profile| {
        profile.as_object_mut().unwrap().remove("transitions");
    });
}

/// The 1280x800 application on the sample changed by `prepare`, in
/// Terrain mode entered with T, with a one-cell brush.
fn terrain_application(prepare: impl FnOnce(&Path)) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = zone_application(prepare);
    route(&mut app, &key(Keycode::T)).unwrap();
    assert_eq!(app.tools.mode(), ToolMode::Terrain);
    app.tools
        .set_brush(tilewright_editor_ui::brush::Brush::default());
    acknowledge_ui(&mut app);
    (temporary, app)
}

/// The sidebar's rows in full, before fitting: each text and control.
fn rows(app: &Application) -> Vec<(String, Option<Control>)> {
    app.inspector_rows()
        .0
        .into_iter()
        .map(|(text, control, ..)| (text, control))
        .collect()
}

/// The row whose control is `control`: its full text, whether it is
/// enabled and whether it is active.
fn row(app: &Application, control: &Control) -> Option<(String, bool, bool)> {
    app.inspector_rows()
        .0
        .into_iter()
        .find(|(_, row, ..)| row.as_ref() == Some(control))
        .map(|(text, _, enabled, active)| (text, enabled, active))
}

/// Press and release the sidebar row of `control`, scrolled into view.
fn press_row(app: &mut Application, control: &Control) {
    let index = app
        .inspector_rows()
        .0
        .iter()
        .position(|(_, row, ..)| row.as_ref() == Some(control))
        .unwrap_or_else(|| panic!("no row for {control:?}"));
    app.sidebar_scroll = index.saturating_sub(2);
    let at = super::widget_point(app, control);
    acknowledge_ui(app);
    route(app, &button(true, at)).unwrap();
    route(app, &button(false, at)).unwrap();
    app.sidebar_scroll = 0;
}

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

/// Hover tile `at` on a displayed frame.
fn hover_tile(app: &mut Application, at: [i64; 2]) {
    acknowledge_ui(app);
    let pixel = cell_pixel(app, at[0], at[1]);
    route(app, &hover(pixel)).unwrap();
}

/// A one-cell brush stroke on tile `at`, pressed and released.
fn stroke(app: &mut Application, at: [i64; 2]) -> Result<(), String> {
    acknowledge_ui(app);
    drag(app, at, &[]);
    release(app, at)
}

/// The action of the step the last change saved became.
fn accepted(app: &Application) -> Action {
    assert!(app.session.history().pending().is_none());
    app.session
        .applied_steps()
        .last()
        .and_then(|step| step.origin)
        .map(|origin| origin.action().clone())
        .unwrap()
}

/// The value of `grid` (0 floor, 1 edge) at tile `x, y` in the shown World.
fn ground(app: &Application, grid: usize, x: i64, y: i64) -> Option<String> {
    let chunk = &app.session.world().planes()["main"].chunks[&(0, 0, 0)];
    let local = usize::try_from(y * 32 + x).unwrap();
    chunk.ground[grid].value(local).map(str::to_owned)
}

fn erase(grid: &str) -> Control {
    Control::ErasePalette(grid.into())
}

fn palette(grid: &str, value: &str) -> Control {
    Control::Palette {
        grid: grid.into(),
        prototype: value.into(),
    }
}

#[test]
fn an_empty_row_follows_each_grid_that_grants_erasing_and_only_those() {
    // The sample grants no erasing: no Empty row.
    let (_temporary, app) = terrain_application(|_| {});
    assert!(
        rows(&app)
            .iter()
            .all(|(_, control)| !matches!(control, Some(Control::ErasePalette(_)))),
        "{:?}",
        rows(&app)
    );
    // Erasing granted on floor only: its row follows floor's values, and
    // edge, which grants a value but not erasing, has none.
    let (_temporary, app) = terrain_application(erasing(false));
    let texts: Vec<String> = rows(&app).into_iter().map(|(text, _)| text).collect();
    let sand = texts
        .iter()
        .position(|text| text == "floor / sand")
        .unwrap();
    assert_eq!(texts[sand + 1], "floor / Empty");
    // The grids in the catalog's order: edge first, with no Empty row.
    let edge = texts
        .iter()
        .position(|text| text == "edge / grass_edge_15")
        .unwrap();
    assert_eq!(texts[edge + 1], "floor / grass");
    assert_eq!(
        row(&app, &erase("floor")),
        Some(("floor / Empty".into(), true, false))
    );
    assert!(row(&app, &erase("edge")).is_none());
    // A press on the row chooses erasing floor, in place of a terrain.
    let (_temporary, mut app) = terrain_application(erasing(false));
    press_row(&mut app, &palette("floor", "sand"));
    assert!(app.tools.terrain_choice().is_some());
    press_row(&mut app, &erase("floor"));
    assert_eq!(app.tools.erase_choice(), Some("floor"));
    assert!(app.tools.terrain_choice().is_none());
    assert_eq!(
        row(&app, &erase("floor")),
        Some(("floor / Empty".into(), true, true))
    );
    // Choosing a terrain again ends it; an ungranted grid is refused.
    press_row(&mut app, &palette("floor", "grass"));
    assert_eq!(app.tools.erase_choice(), None);
    assert!(app.control(erase("edge")).is_err());
}

#[test]
fn a_grid_transitions_draw_into_labels_its_row_clear_override() {
    let (_temporary, mut app) = terrain_application(erasing(true));
    let texts: Vec<String> = rows(&app).into_iter().map(|(text, _)| text).collect();
    let edge = texts
        .iter()
        .position(|text| text == "edge / grass_edge_15")
        .unwrap();
    assert_eq!(texts[edge + 1], "edge / Clear override");
    assert!(texts.contains(&"floor / Empty".to_owned()));
    // Place a hand override on edge, then clear it with the row.
    press_row(&mut app, &palette("edge", "grass_edge_15"));
    stroke(&mut app, [1, 1]).unwrap();
    assert_eq!(ground(&app, 1, 1, 1).as_deref(), Some("grass_edge_15"));
    press_row(&mut app, &erase("edge"));
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[]);
    assert_eq!(
        app.status_label(),
        "Clearing overrides on 1 cells, 1 to change; release to apply."
    );
    release(&mut app, [1, 1]).unwrap();
    assert_eq!(ground(&app, 1, 1, 1), None);
    // Edge is not the terrain layer: no Match by terrain there.
    assert!(matches!(
        accepted(&app),
        Action::PaintStroke { ref grid, proto: None, by_terrain: false, .. } if grid == "edge"
    ));
    assert!(row(&app, &Control::MatchTerrain).is_none());
    assert_eq!(
        press(&mut app, Keycode::G).unwrap_err(),
        match_terrain_elsewhere("floor")
    );
    assert_eq!(
        match_terrain_elsewhere("floor"),
        "Match by terrain applies only on the terrain layer, grid floor: choose a terrain value or Empty row of floor first."
    );
    // Fill, Replace and Road say "clearing overrides" there, never "by
    // terrain". Put the override back first.
    press(&mut app, Keycode::Z).unwrap();
    press(&mut app, Keycode::F).unwrap();
    hover_tile(&mut app, [1, 1]);
    assert_eq!(
        app.status_label(),
        "Fill from (1, 1) clearing overrides: 1 cells to change; click to apply."
    );
    press(&mut app, Keycode::F).unwrap();
    hover_tile(&mut app, [1, 1]);
    assert_eq!(
        app.status_label(),
        "Replace from (1, 1) clearing overrides: 1 cells to change; click to apply."
    );
    press(&mut app, Keycode::F).unwrap();
    click(&mut app, [0, 1]).unwrap();
    click(&mut app, [3, 1]).unwrap();
    assert!(
        app.status_label()
            .starts_with("Road clearing overrides: 2 points, 4 cells, 1 to change;"),
        "{}",
        app.status_label()
    );
}

#[test]
fn the_empty_row_erases_with_the_brush_fill_replace_and_road() {
    let (_temporary, mut app) = terrain_application(erasing(false));
    press_row(&mut app, &erase("floor"));
    // Brush: the status line says it erases; the release records null.
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[]);
    assert_eq!(
        app.status_label(),
        "Erasing 1 cells by terrain, 1 to change; release to apply."
    );
    release(&mut app, [1, 1]).unwrap();
    assert_eq!(terrain_value(&app, 1, 1), None);
    assert!(matches!(
        accepted(&app),
        Action::PaintStroke {
            proto: None,
            by_terrain: true,
            ..
        }
    ));
    press(&mut app, Keycode::Z).unwrap();
    assert_eq!(terrain_value(&app, 1, 1).as_deref(), Some("grass"));
    // Fill: the hover preview and the click.
    press(&mut app, Keycode::F).unwrap();
    assert_eq!(app.tools.terrain_rule(), TerrainRule::Fill);
    hover_tile(&mut app, [1, 1]);
    assert_eq!(
        app.status_label(),
        "Fill from (1, 1) erasing by terrain: 24 cells to change; click to apply."
    );
    let frame = app.fill_frame().unwrap();
    assert_eq!(frame["proto"], json!(null));
    assert_eq!(frame["by_terrain"], json!(true));
    click(&mut app, [1, 1]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::FillTerrain {
            proto: None,
            contiguous: true,
            by_terrain: true,
            ..
        }
    ));
    assert_eq!(terrain_value(&app, 0, 0), None);
    press(&mut app, Keycode::Z).unwrap();
    // Replace: every sand cell of the view.
    press(&mut app, Keycode::F).unwrap();
    assert_eq!(app.tools.terrain_rule(), TerrainRule::Replace);
    hover_tile(&mut app, [5, 1]);
    assert_eq!(
        app.status_label(),
        "Replace from (5, 1) erasing by terrain: 23 cells to change; click to apply."
    );
    click(&mut app, [5, 1]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::FillTerrain {
            proto: None,
            contiguous: false,
            by_terrain: true,
            ..
        }
    ));
    assert_eq!(terrain_value(&app, 7, 5), None);
    press(&mut app, Keycode::Z).unwrap();
    // Road: two points, Enter builds it.
    press(&mut app, Keycode::F).unwrap();
    assert_eq!(app.tools.terrain_rule(), TerrainRule::Road);
    click(&mut app, [0, 1]).unwrap();
    click(&mut app, [3, 1]).unwrap();
    assert!(
        app.status_label()
            .starts_with("Road erasing by terrain: 2 points, 4 cells, 4 to change;"),
        "{}",
        app.status_label()
    );
    let frame = app.road_frame().unwrap();
    assert_eq!(frame["proto"], json!(null));
    assert_eq!(frame["by_terrain"], json!(true));
    press(&mut app, Keycode::Return).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::PaintStroke {
            proto: None,
            by_terrain: true,
            ..
        }
    ));
    assert!((0..4).all(|x| terrain_value(&app, x, 1).is_none()));
}

#[test]
fn erasing_the_terrain_layer_says_which_hand_placed_tiles_remain() {
    let (_temporary, mut app) = terrain_application(erasing(true));
    press_row(&mut app, &palette("edge", "grass_edge_15"));
    stroke(&mut app, [1, 1]).unwrap();
    press_row(&mut app, &erase("floor"));
    stroke(&mut app, [1, 1]).unwrap();
    let note = "Erase: 1 erased tile of terrain layer floor still holds a hand-placed tile on grid edge, which stays drawn; erase it on edge to clear it.";
    assert!(
        app.session.notes().contains(&note.to_owned()),
        "{:?}",
        app.session.notes()
    );
    assert_eq!(
        app.status_label(),
        format!("Changes saved. {note} Z undoes it.")
    );
}

#[test]
fn match_by_terrain_is_on_by_default_on_the_terrain_layer_and_g_turns_it_off() {
    let (_temporary, mut app) = terrain_application(|_| {});
    // Nothing chosen: not offered, and G names the grid it applies to.
    assert!(row(&app, &Control::MatchTerrain).is_none());
    assert_eq!(
        press(&mut app, Keycode::G).unwrap_err(),
        match_terrain_elsewhere("floor")
    );
    press_row(&mut app, &palette("floor", "sand"));
    assert_eq!(
        row(&app, &Control::MatchTerrain),
        Some(("Match by terrain: on  G".into(), true, true))
    );
    // It follows the rule rows.
    let texts: Vec<String> = rows(&app).into_iter().map(|(text, _)| text).collect();
    let road = texts
        .iter()
        .position(|text| text == "Road: click points, Enter builds")
        .unwrap();
    assert_eq!(texts[road + 1], "Match by terrain: on  G");
    // The status lines say it while it applies.
    acknowledge_ui(&mut app);
    drag(&mut app, [1, 1], &[]);
    assert_eq!(
        app.status_label(),
        "Painting 1 cells with sand by terrain, 1 to change; release to apply."
    );
    release(&mut app, [1, 1]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::PaintStroke {
            by_terrain: true,
            ..
        }
    ));
    // G turns it off; strokes then match raw values, and say nothing of it.
    press(&mut app, Keycode::G).unwrap();
    assert!(!app.tools.match_terrain());
    assert_eq!(
        row(&app, &Control::MatchTerrain),
        Some(("Match by terrain: off  G".into(), true, false))
    );
    acknowledge_ui(&mut app);
    drag(&mut app, [2, 2], &[]);
    assert_eq!(
        app.status_label(),
        "Painting 1 cells with sand, 1 to change; release to apply."
    );
    release(&mut app, [2, 2]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::PaintStroke {
            by_terrain: false,
            ..
        }
    ));
    // The row turns it on again; it is kept across modes, and G does
    // nothing outside Terrain mode.
    press_row(&mut app, &Control::MatchTerrain);
    assert!(app.tools.match_terrain());
    press(&mut app, Keycode::P).unwrap();
    press(&mut app, Keycode::G).unwrap();
    assert!(app.tools.match_terrain());
    assert_eq!(
        app.control(Control::MatchTerrain).unwrap_err(),
        MATCH_TERRAIN_MODE
    );
    press(&mut app, Keycode::T).unwrap();
    assert_eq!(
        row(&app, &Control::MatchTerrain),
        Some(("Match by terrain: on  G".into(), true, true))
    );
}

#[test]
fn match_by_terrain_is_not_offered_without_transitions() {
    let (_temporary, mut app) = terrain_application(without_transitions);
    press_row(&mut app, &palette("floor", "sand"));
    assert!(row(&app, &Control::MatchTerrain).is_none());
    assert_eq!(
        press(&mut app, Keycode::G).unwrap_err(),
        MATCH_TERRAIN_NO_TRANSITIONS
    );
    // The toggle is still on, but nothing records it.
    assert!(app.tools.match_terrain());
    press(&mut app, Keycode::F).unwrap();
    hover_tile(&mut app, [1, 1]);
    assert!(app.fill_frame().unwrap().get("by_terrain").is_none());
    click(&mut app, [1, 1]).unwrap();
    assert!(matches!(
        accepted(&app),
        Action::FillTerrain {
            by_terrain: false,
            ..
        }
    ));
}

#[test]
fn a_variant_row_still_places_its_variant_and_the_preview_follows_the_toggle() {
    let (_temporary, mut app) = terrain_application(with_variant);
    // The variant row places the variant on grass, recording by_terrain,
    // which changes nothing for a variant.
    press_row(&mut app, &palette("floor", "grass_edge_15"));
    stroke(&mut app, [1, 1]).unwrap();
    assert_eq!(terrain_value(&app, 1, 1).as_deref(), Some("grass_edge_15"));
    assert!(matches!(
        accepted(&app),
        Action::PaintStroke { ref proto, by_terrain: true, .. }
            if proto.as_deref() == Some("grass_edge_15")
    ));
    // Grass by terrain keeps the variant: the stroke changes nothing.
    press_row(&mut app, &palette("floor", "grass"));
    let depths = app.session.history().depths();
    assert!(stroke(&mut app, [1, 1]).is_err());
    assert_eq!(app.session.history().depths(), depths);
    assert_eq!(terrain_value(&app, 1, 1).as_deref(), Some("grass_edge_15"));
    // A fill of sand from grass covers the variant by terrain (24 cells)
    // and stops at it by raw value (23); the hovered preview follows the
    // toggle without the pointer moving.
    press_row(&mut app, &palette("floor", "sand"));
    press(&mut app, Keycode::F).unwrap();
    hover_tile(&mut app, [0, 0]);
    app.refresh_ui();
    assert_eq!(app.fill_changes().map(<[_]>::len), Some(24));
    assert_eq!(
        app.status_label(),
        "Fill from (0, 0) with sand by terrain: 24 cells to change; click to apply."
    );
    press(&mut app, Keycode::G).unwrap();
    app.refresh_ui();
    assert_eq!(app.fill_changes().map(<[_]>::len), Some(23));
    assert_eq!(
        app.status_label(),
        "Fill from (0, 0) with sand: 23 cells to change; click to apply."
    );
    // Off, grass overwrites the variant.
    press(&mut app, Keycode::F).unwrap();
    press(&mut app, Keycode::F).unwrap();
    press(&mut app, Keycode::F).unwrap();
    assert_eq!(app.tools.terrain_rule(), TerrainRule::Brush);
    press_row(&mut app, &palette("floor", "grass"));
    stroke(&mut app, [1, 1]).unwrap();
    assert_eq!(terrain_value(&app, 1, 1).as_deref(), Some("grass"));
    assert!(matches!(
        accepted(&app),
        Action::PaintStroke {
            by_terrain: false,
            ..
        }
    ));
}

#[test]
fn the_star_row_says_erasing_cannot_be_a_favourite() {
    use crate::prototype::favourites_view::{ERASE_CHOSEN, Personal, STAR};
    let (temporary, mut app) = terrain_application(erasing(false));
    let file = format!(
        r#"{{"format": "{}", "terrain": [{{"grid": "floor", "value": "sand"}}]}}"#,
        tilewright_editor_ui::favourites::FORMAT
    );
    let directory = super::favourites::palettes_directory(temporary.path(), file.as_bytes());
    app.favourites = Some(Personal::open(tilewright_source::SourceRoot::new(&directory)).unwrap());
    press_row(&mut app, &palette("floor", "grass"));
    assert_eq!(
        row(&app, &Control::FavouriteStar),
        Some((STAR.into(), true, false))
    );
    press_row(&mut app, &erase("floor"));
    assert_eq!(
        row(&app, &Control::FavouriteStar),
        Some((ERASE_CHOSEN.into(), false, false))
    );
    assert_eq!(
        app.control(Control::FavouriteStar).unwrap_err(),
        "Favourites not saved: erasing cannot be a favourite; choose a terrain value or palette first"
    );
}
