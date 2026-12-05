// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The shared field on the coordinates, a new anchor's id and a portal's
//! typed location: the frame budget, the road fence, the pause, the portal
//! pick step and the hand test's steps. Then how every text draft, the
//! inspector's fields included, is applied and saved at once: by Enter, by
//! a press anywhere else, or restored by Esc, and kept open when refused.
use super::shared_string_field::{arrows_walk_the_draft, field_drawn, raster_samples, route};
use super::{acknowledge_ui, input_key};
use crate::prototype::Application;
use crate::shared_field::SHARED_FIRST_SEMANTIC;
use crate::workspace_ui::{Control, WorkspaceUi};
use sdl3::keyboard::Keycode;
use tilewright_editor_preview::SelectionKey;
use tilewright_editor_ui::Action;

/// The drafts typed as text and applied as something other than a field
/// value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Typed {
    /// "Edit position (x,y)" for `marker_1`.
    Move,
    /// "New anchor at (3, 3)" in Anchor mode.
    Anchor,
    /// "Type a location" for `gate_west`.
    Location,
}

impl Typed {
    const ALL: [Self; 3] = [Self::Move, Self::Anchor, Self::Location];

    fn control(self) -> Control {
        match self {
            Self::Move => Control::Coordinates,
            Self::Anchor => Control::AnchorCreate,
            Self::Location => Control::PortalLocation,
        }
    }

    fn mode(self) -> Control {
        match self {
            Self::Anchor => Control::Anchor,
            Self::Move | Self::Location => Control::Select,
        }
    }

    fn selection(self) -> SelectionKey {
        match self {
            Self::Move => SelectionKey::Object {
                uid: "marker_1".into(),
            },
            Self::Anchor => SelectionKey::Cell {
                plane: "main".into(),
                layer: 0,
                grid: "floor".into(),
                x: 3,
                y: 3,
            },
            Self::Location => SelectionKey::Object {
                uid: "gate_west".into(),
            },
        }
    }

    /// The hint below the draft's row, where the sidebar is wide enough.
    fn hint(self) -> &'static str {
        match self {
            Self::Move => "Ctrl+A selects / Enter applies",
            Self::Anchor => "New anchor id at (3, 3); Enter applies",
            Self::Location => "Portal of gate_west: [plane] layer x y",
        }
    }

    /// Text a person types into the draft: applied, refused by each
    /// check, and in between.
    fn texts(self) -> &'static [&'static str] {
        match self {
            Self::Move => &[
                "4,4", " 5 , 6 ", "-3,-2", "4,x", "x,4", "44", "1,2,3", "٣,٤", ",", "4", "-",
            ],
            Self::Anchor => &[
                "camp",
                "camp.b_c-1",
                "Camp",
                "-x",
                "arrival",
                "lookout",
                "a b",
                "c",
                ".",
            ],
            Self::Location => &[
                "0 5 5",
                "main 0, 5, 5",
                "0,,5,,5",
                "1 1",
                "main 0 5 5 5",
                "elsewhere 0 1 1",
                "main x 1 1",
                "0 1 99999999999999999",
                "0 -2 2",
                " ",
                "5",
            ],
        }
    }
}

/// Select `typed`'s object or tile, as a click in its mode selects it.
fn select(app: &mut Application, typed: Typed) -> Result<(), String> {
    app.action(Action::Select {
        generation: app.view.frame_revision,
        key: typed.selection(),
    })
}

/// The sample in a window of `logical` size at `scale`, with `typed` open.
fn drafted(logical: (u32, u32), scale: u32, typed: Typed) -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = super::application();
    let physical = (logical.0 * scale, logical.1 * scale);
    app.ui = WorkspaceUi::new(logical, physical);
    app.view.camera.width = physical.0;
    app.view.camera.height = physical.1;
    app.reflow().unwrap();
    app.control(typed.mode()).unwrap();
    select(&mut app, typed).unwrap();
    app.control(typed.control()).unwrap();
    assert_eq!(open(&app), typed.name(), "{typed:?}");
    assert!(app.tools.shared_draft().is_some());
    acknowledge_ui(&mut app);
    (temporary, app)
}

impl Typed {
    fn name(self) -> &'static str {
        match self {
            Self::Move => "coordinates",
            Self::Anchor => "anchor",
            Self::Location => "location",
        }
    }
}

/// Which draft is open: one of these, another kind, or none.
fn open(app: &Application) -> &'static str {
    let tools = &app.tools;
    if tools.draft_text().is_none() {
        "none"
    } else if tools.anchor_draft().is_some() {
        "anchor"
    } else if tools.portal_draft().is_some() {
        "location"
    } else if tools.zone_draft().is_some() {
        "zone"
    } else if tools.filter_focused() {
        "filter"
    } else {
        // These runs never open an inspector field: the one other draft
        // is the coordinates.
        "coordinates"
    }
}

/// Each draft's field is compiled first and the editor's frame fitted to
/// leave its quads and raster samples free, as for the other drafts; below
/// the field alone editing pauses with the draft kept.
#[test]
fn a_typed_draft_frame_leaves_room_for_the_shared_field_and_pauses_without_it() {
    for typed in Typed::ALL {
        let (_temporary, mut app) = drafted((960, 640), 1, typed);
        let app = &mut app;
        app.tools.input("0 5 5").unwrap();
        let text = app.tools.draft_text().unwrap().to_owned();
        acknowledge_ui(app);
        let full = crate::prototype::workspace_presentation(app).unwrap();
        let field = crate::prototype::prepare_shared_field(app)
            .unwrap()
            .unwrap();
        let (quads, samples) = (field.quads(), field.raster_samples());
        let all = full.scene.quads();
        let editor: Vec<_> = all
            .iter()
            .copied()
            .filter(|quad| quad.semantic_id.0 < SHARED_FIRST_SEMANTIC)
            .collect();
        // The field's counts are exactly what it adds to the frame.
        assert_eq!(all.len() - editor.len(), quads, "{typed:?}");
        let total = raster_samples(&full.scene, all);
        assert_eq!(raster_samples(&full.scene, &editor) + samples, total);
        // Exactly enough room, or one more: drawn whole.
        for spare in [(0, 0), (1, 0), (0, 1)] {
            app.frame_limits = tilewright_scene::SceneLimits {
                maximum_quads: all.len() + spare.0,
                maximum_raster_samples: total + spare.1,
                ..tilewright_scene::SceneLimits::default()
            };
            let fitted = crate::prototype::workspace_presentation(app).unwrap();
            assert_eq!(fitted.scene.quads(), all, "{typed:?} {spare:?}");
        }
        // One quad or one sample short: the field's share is set aside
        // first, so the editor's own frame gives way within the rest, or is
        // what does not fit; the field is never drawn over the budget.
        for short in [(1, 0), (0, 1)] {
            app.frame_limits = tilewright_scene::SceneLimits {
                maximum_quads: all.len() - short.0,
                maximum_raster_samples: total - short.1,
                ..tilewright_scene::SceneLimits::default()
            };
            app.refresh_ui();
            match crate::prototype::workspace_presentation(app) {
                Ok(fitted) => {
                    assert!(field_drawn(&fitted.scene), "{typed:?} {short:?}");
                    assert!(fitted.scene.quads().len() <= all.len() - short.0);
                    assert!(raster_samples(&fitted.scene, fitted.scene.quads()) <= total - short.1);
                }
                Err(error) => assert!(
                    error.contains("LimitExceeded") && !error.starts_with("shared field"),
                    "{typed:?} {short:?}: {error}"
                ),
            }
            assert_eq!(app.tools.draft_text(), Some(text.as_str()), "kept");
            assert!(app.tools.shared_draft().is_some());
        }
        // Less than the field alone: the editor's share is nothing, so its
        // frame is refused and editing pauses with the draft kept.
        app.frame_limits = tilewright_scene::SceneLimits {
            maximum_raster_samples: samples - 1,
            ..tilewright_scene::SceneLimits::default()
        };
        let error = crate::prototype::workspace_presentation(app).err().unwrap();
        assert!(
            error.contains("LimitExceeded") && !error.starts_with("shared field"),
            "{typed:?}: {error}"
        );
        assert_eq!(app.tools.draft_text(), Some(text.as_str()), "kept");
        assert_eq!(app.session.history().depths(), (0, 0));
        app.blocked = Some(crate::prototype::Blocked::new(
            crate::prototype::BlockCause::Present,
            &error,
        ));
        // The first Esc discards the draft; the pause stays, and a second
        // Esc has nothing to end. A zoom rebuilds the frame, which ends
        // the pause, and the field is drawn again.
        let mut input = crate::native_input::NativeInput::new(7);
        let mut clipboard = String::new();
        let escape = input_key(7, Keycode::Escape, false);
        route(app, &mut input, &escape, &mut clipboard).unwrap();
        assert!(app.tools.draft_text().is_none(), "the draft is discarded");
        assert!(app.blocked.is_some());
        let _ = route(app, &mut input, &escape, &mut clipboard);
        assert!(app.blocked.is_some());
        let minus = input_key(7, Keycode::Minus, false);
        let _ = route(app, &mut input, &minus, &mut clipboard);
        assert!(app.blocked.is_none());
        app.frame_limits = tilewright_scene::SceneLimits::default();
        select(app, typed).unwrap();
        app.control(typed.control()).unwrap();
        acknowledge_ui(app);
        let again = crate::prototype::workspace_presentation(app).unwrap();
        assert!(field_drawn(&again.scene), "{typed:?}");
    }
}

/// The road fence and the pause refuse these drafts: while a road is drawn
/// none opens, with the road's message;
/// while editing is paused none opens and an open one is not applied, and
/// its text is kept.
#[test]
fn the_road_fence_and_the_pause_refuse_typed_drafts() {
    use crate::prototype::ROAD_IN_PROGRESS;
    for typed in Typed::ALL {
        let (_temporary, mut app) = super::road::road_application(1, |_| {});
        super::road::click(&mut app, [0, 0]).unwrap();
        assert!(app.tools.road().is_some());
        assert_eq!(
            app.control(typed.control()).unwrap_err(),
            ROAD_IN_PROGRESS,
            "{typed:?}"
        );
        assert!(app.tools.draft_text().is_none(), "{typed:?}");
        assert_eq!(super::road::points(&app), [[0, 0]]);
        // Paused: the open draft is not applied and keeps its text,
        // and none opens.
        let (_temporary, mut app) = drafted((960, 640), 1, typed);
        app.tools.select_all().unwrap();
        app.tools.input(typed.texts()[0]).unwrap();
        app.blocked = Some(crate::prototype::Blocked::new(
            crate::prototype::BlockCause::Present,
            "test",
        ));
        acknowledge_ui(&mut app);
        let mut input = crate::native_input::NativeInput::new(7);
        let mut clipboard = String::new();
        // Apply and Enter are refused in the pause's own words.
        let refusal = app.control(Control::ApplyDraft).unwrap_err();
        assert_eq!(refusal, "rendering blocked editing: test", "{typed:?}");
        acknowledge_ui(&mut app);
        let enter = route(
            &mut app,
            &mut input,
            &input_key(7, Keycode::Return, false),
            &mut clipboard,
        );
        assert_eq!(enter, Err(refusal.clone()), "{typed:?}");
        assert_eq!(app.tools.draft_text(), Some(typed.texts()[0]));
        assert_eq!(app.session.history().depths(), (0, 0));
        let reopen = app.control(typed.control()).unwrap_err();
        assert_eq!(reopen, refusal, "{typed:?}");
        assert_eq!(app.tools.draft_text(), Some(typed.texts()[0]), "kept");
        assert!(app.tools.shared_draft().is_some());
    }
}

/// Typing a location while a portal pick step is open ends the step and
/// its prompt, as every draft does: the tile click that
/// follows does not set the portal.
#[test]
fn opening_a_typed_location_ends_the_pick_step() {
    use super::anchors::{click_tile, has};
    use super::zone_manage::press;
    use super::zones::{sidebar_texts, zone_application};
    let (_temporary, mut app) = zone_application(|_| {});
    super::anchors::click_object(&mut app, "gate_west");
    press(&mut app, &Control::PortalPick);
    assert!(app.tools.portal_picking());
    press(&mut app, &Control::PortalLocation);
    assert_eq!(app.tools.portal_draft(), Some("gate_west"));
    assert!(app.tools.shared_draft().is_some());
    assert!(!app.tools.portal_picking());
    assert_eq!(app.tools.portal_step(), None);
    let texts = sidebar_texts(&mut app);
    assert!(!has(&texts, "Click a tile in the view (Esc ends)"));
    assert!(!app.status_label().starts_with("Click a tile in the view"));
    click_tile(&mut app, 4, 3);
    assert!(app.tools.portal_draft().is_none(), "a tile click ends it");
    assert_eq!(app.session.history().depths(), (0, 0));
}

/// The hand test's step 15, through SDL events: its hints, refusals and
/// saved changes.
#[test]
fn the_hand_test_steps_give_their_hints_refusals_and_saved_changes() {
    use super::zone_manage::{details_has, press, type_text};
    use super::zones::{key, sidebar_texts, zone_application};
    let (_temporary, mut app) = zone_application(|_| {});
    let attempt = |app: &mut Application, text: &str| {
        app.tools.select_all().unwrap();
        type_text(app, text);
        acknowledge_ui(app);
        super::zones::route(app, &key(Keycode::Return))
    };
    // The coordinates.
    select(&mut app, Typed::Move).unwrap();
    press(&mut app, &Control::Coordinates);
    assert_eq!(app.tools.draft_text(), Some("3,2"));
    assert!(sidebar_texts(&mut app).contains(&Typed::Move.hint().to_owned()));
    assert_eq!(
        attempt(&mut app, "4,x").unwrap_err(),
        "Invalid y coordinate"
    );
    attempt(&mut app, "4,4").unwrap();
    // The move is saved at once.
    assert_eq!(
        app.session.world().object("marker_1").unwrap().at,
        Some([4, 4])
    );
    assert_eq!(app.session.history().depths(), (1, 0));
    // A new anchor's id.
    app.control(Control::Anchor).unwrap();
    select(&mut app, Typed::Anchor).unwrap();
    press(&mut app, &Control::AnchorCreate);
    assert!(sidebar_texts(&mut app).contains(&Typed::Anchor.hint().to_owned()));
    assert!(
        attempt(&mut app, "Camp")
            .unwrap_err()
            .starts_with("An anchor id is")
    );
    attempt(&mut app, "camp").unwrap();
    assert!(
        details_has(&mut app, "Creates anchor camp on layer 0 at (3, 3)."),
        "{:?}",
        app.details_lines(900)
    );
    assert_eq!(app.session.history().depths(), (2, 0));
    // A typed location.
    app.control(Control::Select).unwrap();
    select(&mut app, Typed::Location).unwrap();
    press(&mut app, &Control::PortalLocation);
    assert!(sidebar_texts(&mut app).contains(&Typed::Location.hint().to_owned()));
    assert_eq!(
        attempt(&mut app, "1 1").unwrap_err(),
        "Type three or four values: layer x y, or plane layer x y"
    );
    attempt(&mut app, "main 0, 5, 5").unwrap();
    assert!(
        details_has(&mut app, "gate_west now leads to main, layer 0, (5, 5)"),
        "{:?}",
        app.details_lines(900)
    );
    assert!(app.session.history().pending().is_none());
    assert_eq!(app.session.history().depths(), (3, 0));
}

/// The coordinates, a new anchor's id and a typed location step their
/// caret with the arrows, Home and End.
#[test]
fn the_typed_drafts_move_on_every_press() {
    for (typed, text) in [
        (Typed::Move, "12,34"),
        (Typed::Anchor, "camp_2"),
        (Typed::Location, "main 0 5 5"),
    ] {
        let (_temporary, mut app) = drafted((960, 640), 1, typed);
        app.tools.select_all().unwrap();
        app.tools.input(text).unwrap();
        arrows_walk_the_draft(&mut app, text, &format!("{typed:?}"));
        assert_eq!(open(&app), typed.name(), "{typed:?}");
    }
}

/// `marker_1`'s label in the committed World.
fn label(app: &Application) -> Option<tilewright_source::FieldValue> {
    app.session
        .history()
        .document()
        .world()
        .object("marker_1")
        .unwrap()
        .fields
        .iter()
        .find(|(name, _)| name == "label")
        .map(|(_, value)| value.clone())
}

/// `marker_1` selected and its label field open on a displayed frame, its
/// text replaced by `text` when there is one.
fn label_draft(app: &mut Application, text: Option<&str>) {
    app.control(Control::Select).unwrap();
    select(app, Typed::Move).unwrap();
    app.control(Control::Field("label".into())).unwrap();
    if let Some(text) = text {
        app.tools.select_all().unwrap();
        app.tools.input(text).unwrap();
    }
    acknowledge_ui(app);
}

/// The centre of the laid-out widget for `control`.
fn centre(app: &mut Application, control: &Control) -> [f32; 2] {
    app.refresh_ui();
    let widget = app
        .ui
        .widgets
        .iter()
        .find(|widget| widget.control.as_ref() == Some(control))
        .unwrap_or_else(|| panic!("no widget for {control:?}"));
    #[allow(clippy::cast_precision_loss)]
    [
        (widget.bounds.x + widget.bounds.width / 2) as f32,
        (widget.bounds.y + widget.bounds.height / 2) as f32,
    ]
}

/// A real press and release at `at`, on a displayed frame.
fn click_at(app: &mut Application, at: [f32; 2]) -> Result<(), String> {
    use super::zones::{button, route};
    acknowledge_ui(app);
    let down = route(app, &button(true, at));
    route(app, &button(false, at)).unwrap();
    down
}

/// A field draft applies on Enter, as its row's Apply button does, and is
/// saved at once: one Undo step, one recovery record, the source written.
#[test]
fn a_field_draft_applies_on_enter_and_is_saved_at_once_as_one_undo_step() {
    use super::zones::{key, route, zone_application};
    let (temporary, mut app) = zone_application(|_| {});
    let chunk = temporary
        .path()
        .join("world/planes/main/layers/0/0_0.jsonc");
    let original = std::fs::read(&chunk).unwrap();
    let stored = label(&app);
    label_draft(&mut app, Some("Applied by Enter"));
    app.refresh_ui();
    assert!(
        app.ui
            .widgets
            .iter()
            .any(|widget| widget.control == Some(Control::ApplyDraft) && widget.text == "Apply"),
        "the draft row's button reads Apply"
    );
    route(&mut app, &key(Keycode::Return)).unwrap();
    assert!(app.tools.draft_text().is_none());
    assert_eq!(
        label(&app),
        Some(tilewright_source::FieldValue::String(
            "Applied by Enter".into()
        ))
    );
    assert!(app.session.history().pending().is_none());
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(app.recovery.records().len(), 1);
    assert!(
        std::fs::read_to_string(&chunk)
            .unwrap()
            .contains("Applied by Enter")
    );
    assert_eq!(app.status_label(), "Changes saved. Ready to edit.");
    // One Undo step restores the stored value and the source bytes.
    acknowledge_ui(&mut app);
    route(&mut app, &key(Keycode::Z)).unwrap();
    assert_eq!(label(&app), stored);
    assert_eq!(app.session.history().depths(), (0, 1));
    assert_eq!(std::fs::read(&chunk).unwrap(), original);
}

/// A press anywhere but the draft's own field and its Apply and Discard
/// controls leaves the draft: an edited one is applied and the press ends
/// there (on the map, on another sidebar control), since the frame was
/// rebuilt and nobody has seen it yet; an unedited one is only closed,
/// nothing is saved, and the press goes on.
#[test]
fn a_field_draft_applies_when_the_pointer_presses_elsewhere_and_an_unedited_one_closes() {
    use super::zones::zone_application;
    use tilewright_editor_ui::tools::ToolMode;
    let (_temporary, mut app) = zone_application(|_| {});
    let applied = |text: &str| Some(tilewright_source::FieldValue::String(text.to_owned()));
    // A press on the map.
    label_draft(&mut app, Some("Applied by a map press"));
    let tile = super::cell_pixel(&mut app, 2, 2);
    click_at(&mut app, tile).unwrap();
    assert!(app.tools.draft_text().is_none());
    assert_eq!(label(&app), applied("Applied by a map press"));
    assert_eq!(app.session.history().depths(), (1, 0));
    // A press on another sidebar control: applied, and the control does
    // nothing.
    label_draft(&mut app, Some("Applied by a sidebar press"));
    let terrain = centre(&mut app, &Control::Terrain);
    click_at(&mut app, terrain).unwrap();
    assert!(app.tools.draft_text().is_none());
    assert_eq!(label(&app), applied("Applied by a sidebar press"));
    assert_eq!(app.session.history().depths(), (2, 0));
    assert_eq!(app.tools.mode(), ToolMode::Select);
    // Unedited: the press closes it and saves nothing, on the map as on
    // a control.
    for target in [None, Some(Control::Terrain)] {
        label_draft(&mut app, None);
        assert!(app.tools.draft_text().is_some());
        assert!(!app.tools.draft_edited());
        let at = match &target {
            None => super::cell_pixel(&mut app, 2, 2),
            Some(control) => centre(&mut app, control),
        };
        click_at(&mut app, at).unwrap();
        assert!(app.tools.draft_text().is_none(), "{target:?}");
        assert_eq!(app.session.history().depths(), (2, 0), "{target:?}");
        assert_eq!(label(&app), applied("Applied by a sidebar press"));
        // The press went on: the control acted.
        if target.is_some() {
            assert_eq!(app.tools.mode(), ToolMode::Terrain);
        }
    }
    // Text typed and typed back is not an edit either.
    label_draft(&mut app, None);
    let shown = app.tools.draft_text().unwrap().to_owned();
    app.tools.input("x").unwrap();
    assert!(app.tools.draft_edited());
    app.tools.backspace();
    assert_eq!(app.tools.draft_text(), Some(shown.as_str()));
    assert!(!app.tools.draft_edited());
    let tile = super::cell_pixel(&mut app, 2, 2);
    click_at(&mut app, tile).unwrap();
    assert!(app.tools.draft_text().is_none());
    assert_eq!(app.session.history().depths(), (2, 0));
}

/// Esc, like the row's Discard button, closes the draft and restores the
/// stored value: nothing is saved.
#[test]
fn escape_and_discard_restore_the_stored_value_and_save_nothing() {
    use super::zone_manage::press;
    use super::zones::{key, route, zone_application};
    let (temporary, mut app) = zone_application(|_| {});
    let chunk = temporary
        .path()
        .join("world/planes/main/layers/0/0_0.jsonc");
    let original = std::fs::read(&chunk).unwrap();
    let stored = label(&app);
    label_draft(&mut app, Some("Never saved"));
    route(&mut app, &key(Keycode::Escape)).unwrap();
    assert!(app.tools.draft_text().is_none());
    assert_eq!(label(&app), stored);
    assert_eq!(app.session.history().depths(), (0, 0));
    assert!(app.recovery.records().is_empty());
    assert_eq!(std::fs::read(&chunk).unwrap(), original);
    // Opened again, it shows the stored value, not the discarded text.
    label_draft(&mut app, None);
    let Some(tilewright_source::FieldValue::String(stored_text)) = &stored else {
        panic!("marker_1 has a stored label");
    };
    assert_eq!(app.tools.draft_text(), Some(stored_text.as_str()));
    app.tools.select_all().unwrap();
    app.tools.input("Never saved either").unwrap();
    press(&mut app, &Control::CancelDraft);
    assert!(app.tools.draft_text().is_none());
    assert_eq!(label(&app), stored);
    assert_eq!(app.session.history().depths(), (0, 0));
    assert_eq!(std::fs::read(&chunk).unwrap(), original);
}

/// A draft the tools refuse (coordinates that are not two numbers) stays
/// open with its text and its refusal, by Enter as by a press elsewhere;
/// that press then does nothing else, and nothing is saved.
#[test]
fn a_refused_draft_stays_open_with_its_refusal_also_when_left_by_a_press() {
    use super::zones::{key, route, zone_application};
    use tilewright_editor_ui::tools::ToolMode;
    let (_temporary, mut app) = zone_application(|_| {});
    app.control(Control::Select).unwrap();
    select(&mut app, Typed::Move).unwrap();
    app.control(Control::Coordinates).unwrap();
    app.tools.select_all().unwrap();
    app.tools.input("4,x").unwrap();
    acknowledge_ui(&mut app);
    let reason = "Invalid y coordinate";
    // Enter.
    assert_eq!(route(&mut app, &key(Keycode::Return)).unwrap_err(), reason);
    assert_eq!(app.tools.draft_text(), Some("4,x"));
    // A press on another control: the same refusal; the draft stays and
    // the control does nothing.
    let terrain = centre(&mut app, &Control::Terrain);
    assert_eq!(click_at(&mut app, terrain).unwrap_err(), reason);
    assert_eq!(app.tools.draft_text(), Some("4,x"));
    assert_eq!(app.tools.mode(), ToolMode::Select);
    // A press on the map: the same, and it selects nothing.
    let tile = super::cell_pixel(&mut app, 2, 2);
    assert_eq!(click_at(&mut app, tile).unwrap_err(), reason);
    assert_eq!(app.tools.draft_text(), Some("4,x"));
    assert_eq!(app.session.selection(), Some(&Typed::Move.selection()));
    assert_eq!(app.session.history().depths(), (0, 0));
    // The desktop's loop shows a refusal as the notice: the status line
    // says so and the details give it.
    app.notice = Some(reason.into());
    assert_eq!(app.status_label(), "Input not applied. Details below.");
    assert!(app.details_lines(4000).iter().any(|line| line == reason));
}

/// A draft the engine refuses (a move off the view) is refused in the
/// engine's own words, by Enter as by a press elsewhere, and that press
/// does nothing else; nothing is saved. The draft stays open with its
/// text.
#[test]
fn a_draft_the_engine_refuses_stays_open_with_its_refusal_also_when_left_by_a_press() {
    use super::zones::{key, route, zone_application};
    use tilewright_editor_ui::tools::ToolMode;
    let (_temporary, mut app) = zone_application(|_| {});
    app.control(Control::Select).unwrap();
    select(&mut app, Typed::Move).unwrap();
    app.control(Control::Coordinates).unwrap();
    app.tools.select_all().unwrap();
    app.tools.input("40,40").unwrap();
    acknowledge_ui(&mut app);
    let expected = app.session.history().document().revision();
    let engine = app
        .session
        .dry_run(
            Action::Move {
                uid: "marker_1".into(),
                x: 40,
                y: 40,
                expected,
            },
            |_| (),
        )
        .unwrap_err()
        .to_string();
    let at = app.session.world().object("marker_1").unwrap().at;
    // Enter.
    let refused = route(&mut app, &key(Keycode::Return)).unwrap_err();
    assert_eq!(refused, engine);
    assert_eq!(app.tools.draft_text(), Some("40,40"));
    assert_eq!(app.session.history().depths(), (0, 0));
    // A press on another control: the same refusal; the draft stays and
    // the control does nothing.
    let terrain = centre(&mut app, &Control::Terrain);
    let refused = click_at(&mut app, terrain).unwrap_err();
    assert_eq!(refused, engine);
    assert_eq!(app.tools.draft_text(), Some("40,40"));
    assert_eq!(app.tools.mode(), ToolMode::Select);
    assert_eq!(app.session.history().depths(), (0, 0));
    assert_eq!(app.session.world().object("marker_1").unwrap().at, at);
}

/// Enter, or the row's Apply button, on a draft that was not edited closes
/// it, as a press elsewhere does: nothing is refused or saved.
#[test]
fn enter_or_apply_on_an_unedited_draft_closes_it() {
    use super::zones::{key, route, zone_application};
    let (_temporary, mut app) = zone_application(|_| {});
    let stored = label(&app);
    label_draft(&mut app, None);
    assert!(!app.tools.draft_edited());
    route(&mut app, &key(Keycode::Return)).unwrap();
    assert!(app.tools.draft_text().is_none());
    assert!(app.notice.is_none());
    label_draft(&mut app, None);
    let apply = centre(&mut app, &Control::ApplyDraft);
    click_at(&mut app, apply).unwrap();
    assert!(app.tools.draft_text().is_none());
    assert_eq!(app.session.history().depths(), (0, 0));
    assert_eq!(label(&app), stored);
}

/// In Select mode a coordinates draft applied by a press on another
/// object's tile is saved, and the press selects nothing: the object the
/// draft moved stays selected.
#[test]
fn a_press_that_applies_a_coordinates_draft_selects_nothing() {
    use super::zones::zone_application;
    let (_temporary, mut app) = zone_application(|_| {});
    app.control(Control::Select).unwrap();
    select(&mut app, Typed::Move).unwrap();
    let selected = app.session.selection().cloned();
    app.control(Control::Coordinates).unwrap();
    app.tools.select_all().unwrap();
    app.tools.input("4,3").unwrap();
    // A press on the map where another object could be picked.
    let elsewhere = super::cell_pixel(&mut app, 1, 1);
    click_at(&mut app, elsewhere).unwrap();
    assert!(app.tools.draft_text().is_none());
    assert_eq!(app.session.history().depths(), (1, 0));
    assert_eq!(
        app.session.world().object("marker_1").unwrap().at,
        Some([4, 3])
    );
    assert_eq!(app.session.selection().cloned(), selected);
}
