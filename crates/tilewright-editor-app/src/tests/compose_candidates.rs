// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The frame's compose candidates: the whole overlay, then (with a
//! terrain edit's ghosts) the overlay without the ghosts, then no overlay.
//! Boundary tests through the native loop's presentation.
use super::zones::{button, route};
use super::{acknowledge_ui, brush_application, cell_pixel};
use crate::prototype::{Application, ComposeCandidate};
use crate::workspace_render::{CompositionError, Presentation};
use crate::workspace_ui::Control;
use tilewright_scene::{Quad, SceneLimits};

/// A quad of the neutral World, for the lists' own tests.
fn any_quad() -> Quad {
    let (_temporary, app) = brush_application();
    app.prepared.scene.quads()[0]
}

#[test]
fn the_candidates_are_the_whole_overlay_then_none() {
    let quad = any_quad();
    let overlay = vec![quad; 2];
    let flags = |list: &[ComposeCandidate<'_>]| {
        list.iter()
            .map(|c| (c.overlay.len(), c.preview_omitted))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        flags(&crate::prototype::compose_candidates(&overlay)),
        [(2, false), (0, true)]
    );
    assert_eq!(
        flags(&crate::prototype::compose_candidates(&[])),
        [(0, false)]
    );
}

/// The object a click would put down goes before the overlays do, and only
/// its frame draws the World with it; the selection's outline goes first.
#[test]
fn a_placement_gives_up_its_preview_then_every_overlay() {
    let (_temporary, app) = brush_application();
    let scene = &app.prepared.scene;
    let quads = |count| vec![scene.quads()[0]; count];
    let (outlined, over, person) = (quads(4), quads(3), quads(2));
    let placed = || crate::prototype::placed_candidates(scene, &over, &person);
    let flags = |list: Vec<ComposeCandidate<'_>>| {
        list.iter()
            .map(|c| {
                let omitted = (c.preview_omitted, c.ghosts_omitted);
                (c.overlay.len(), c.placed.is_some(), omitted)
            })
            .collect::<Vec<_>>()
    };
    let expected = [
        (4, true, (false, false)),
        (3, true, (false, false)),
        (2, false, (false, true)),
        (0, false, (true, false)),
    ];
    assert_eq!(flags(placed()), expected[1..]);
    let with_outline = crate::prototype::outlined_candidates(&outlined, placed());
    assert_eq!(flags(with_outline), expected);
}

#[test]
fn only_an_exceeded_limit_before_the_last_candidate_moves_to_the_next() {
    let quad = any_quad();
    let overlay = vec![quad; 3];
    let candidates = crate::prototype::compose_candidates(&overlay);
    let exceeded = || CompositionError::Scene(tilewright_scene::Error::LimitExceeded);
    // Any error but the limit is returned from the first candidate.
    let mut tried = Vec::new();
    let result = crate::prototype::compose_first_fitting(&candidates, |candidate| {
        tried.push(candidate.overlay.len());
        Err(CompositionError::TargetMismatch)
    });
    assert!(matches!(result, Err(CompositionError::TargetMismatch)));
    assert_eq!(tried, [3]);
    // The limit moves on; a bare frame past it is returned, once each.
    let mut tried = Vec::new();
    let result = crate::prototype::compose_first_fitting(&candidates, |candidate| {
        tried.push(candidate.overlay.len());
        Err(exceeded())
    });
    assert!(matches!(
        result,
        Err(CompositionError::Scene(
            tilewright_scene::Error::LimitExceeded
        ))
    ));
    assert_eq!(tried, [3, 0]);
}

/// The person's overlays with a terrain edit's ghosts (empty without
/// ghosts) and without them, built as `workspace_presentation` builds them.
fn overlay(app: &Application) -> (Vec<Quad>, Vec<Quad>) {
    use crate::prototype::transition_view::{transition_ghosts, transition_marks};
    use crate::prototype::{
        badge_overlay, height_overlay, road_point_marks, stroke_overlay, zone_overlay,
    };
    use tilewright_editor_ui::brush::{Stroke, StrokeTarget};
    let mut person = height_overlay(app);
    person.extend(zone_overlay(app));
    let mut stroke = stroke_overlay(app);
    if matches!(
        app.tools.stroke().map(Stroke::target),
        Some(
            StrokeTarget::Heights { .. }
                | StrokeTarget::Flatten { .. }
                | StrokeTarget::Smooth { .. }
        )
    ) {
        person.append(&mut stroke);
    }
    person.extend(road_point_marks(app));
    person.extend(transition_marks(app));
    person.extend(badge_overlay(app));
    person.extend(stroke);
    let ghosts = transition_ghosts(app);
    let whole = if ghosts.is_empty() {
        Vec::new()
    } else {
        person.iter().copied().chain(ghosts).collect()
    };
    (whole, person)
}

/// A candidate's flags: whether it leaves out the person's overlays, and
/// whether it leaves out a terrain edit's ghosts.
pub(super) type Flags = (bool, bool);

/// The candidates `workspace_presentation` tries for these overlays.
fn candidates<'a>(whole: &'a [Quad], person: &'a [Quad]) -> Vec<ComposeCandidate<'a>> {
    if whole.is_empty() {
        crate::prototype::compose_candidates(person)
    } else {
        crate::prototype::ghosted_candidates(whole, person)
    }
}

/// The frame each candidate composes under the default limits, with the
/// interface as laid out now, and its flags.
fn candidate_frames(
    app: &mut Application,
    whole: &[Quad],
    person: &[Quad],
) -> Vec<(Presentation, Flags)> {
    candidates(whole, person)
        .iter()
        .map(|candidate: &ComposeCandidate<'_>| {
            let presentation = crate::workspace_render::compose_with_overlay(
                &mut app.text,
                &app.ui,
                &app.prepared.scene,
                app.prepared.resources.clone(),
                candidate.overlay,
                SceneLimits::default(),
            )
            .unwrap();
            (
                presentation,
                (candidate.preview_omitted, candidate.ghosts_omitted),
            )
        })
        .collect()
}

/// The quads the shared field (when it is prepared now) sets aside.
fn reserved_quads(app: &mut Application) -> usize {
    crate::prototype::shared_field_reservation(
        crate::prototype::prepare_shared_field(app)
            .unwrap()
            .as_ref(),
    )
    .0
}

/// Lay `app` out with `flags`; the candidate frames, the shared field's
/// reserved quads and the status then.
pub(super) fn laid_out(
    app: &mut Application,
    flags: Flags,
) -> (Vec<(Presentation, Flags)>, usize, String) {
    app.preview_omitted = flags.0;
    app.transitions.ghosts_omitted = flags.1;
    app.frame_limits = SceneLimits::default();
    app.refresh_ui();
    let reserved = reserved_quads(app);
    let (whole, person) = overlay(app);
    let frames = candidate_frames(app, &whole, &person);
    (frames, reserved, app.status_label())
}

/// The first candidate whose frame fits within `limit` quads, if any.
fn first_fitting(frames: &[(Presentation, Flags)], limit: usize) -> Option<usize> {
    frames
        .iter()
        .position(|(presentation, _)| presentation.scene.quads().len() <= limit)
}

/// The editor's own quads of a presented frame, the shared field's left out.
fn editor_quads(presentation: &Presentation) -> Vec<Quad> {
    presentation
        .scene
        .quads()
        .iter()
        .copied()
        .filter(|quad| quad.semantic_id.0 < crate::shared_field::SHARED_FIRST_SEMANTIC)
        .collect()
}

/// Through the native loop's presentation: limits exactly at each
/// candidate's frame present that candidate with its flag and status in
/// one pass; one quad less presents the next candidate, laid out again
/// with its flag in the second pass, or fails as the bare frame fails.
/// Returns the limits checked.
fn assert_boundaries(app: &mut Application) -> usize {
    let mut checked = 0;
    let (whole, person) = overlay(app);
    let flags: Vec<Flags> = candidates(&whole, &person)
        .iter()
        .map(|candidate| (candidate.preview_omitted, candidate.ghosts_omitted))
        .collect();
    for at in 0..flags.len() {
        let (frames, reserved, status) = laid_out(app, flags[at]);
        let quads = frames[at].0.scene.quads().len();
        assert_eq!(first_fitting(&frames, quads), Some(at));
        for limit in [quads, quads - 1] {
            laid_out(app, flags[at]);
            app.frame_limits.maximum_quads = limit + reserved;
            let presented = crate::prototype::workspace_presentation(app);
            let (presented_flag, presented_status) = (
                (app.preview_omitted, app.transitions.ghosts_omitted),
                app.status_label(),
            );
            let Some(first) = first_fitting(&frames, limit) else {
                let Err(error) = presented else {
                    panic!("candidate {at} at {limit}: the bare frame fitted");
                };
                assert!(error.contains("LimitExceeded"), "{error}");
                assert!(!error.starts_with("shared field"), "{error}");
                assert_eq!(presented_flag, flags[at]);
                checked += 1;
                continue;
            };
            let (expected, final_frames) = if first == at {
                (
                    Some(first),
                    frames.iter().map(|(p, _)| editor_quads(p)).collect(),
                )
            } else {
                // Laid out again with each pass's flags, never going back
                // to a candidate an earlier pass gave up, until the flags
                // the interface says are those of the frame composed.
                let mut index = first;
                let mut current = flags[at];
                let mut expected = Some(first);
                let mut final_frames = Vec::new();
                while flags[index] != current {
                    current = flags[index];
                    let (frames, again, _) = laid_out(app, current);
                    final_frames = frames.iter().map(|(p, _)| editor_quads(p)).collect();
                    let Some(offset) = first_fitting(&frames[index..], limit + reserved - again)
                    else {
                        expected = None;
                        break;
                    };
                    index += offset;
                    expected = Some(index);
                }
                (expected, final_frames)
            };
            match (expected, presented) {
                (Some(index), Ok(presentation)) => {
                    assert_eq!(editor_quads(&presentation), final_frames[index]);
                    assert_eq!(presented_flag, flags[index], "candidate {at} at {limit}");
                    if index == at {
                        assert_eq!(presented_status, status);
                    }
                }
                (None, Err(error)) => {
                    assert!(error.contains("LimitExceeded"), "{error}");
                    assert!(!error.starts_with("shared field"), "{error}");
                }
                (expected, presented) => panic!(
                    "candidate {at} at {limit}: expected {expected:?}, got {:?}",
                    presented.map(|p| p.scene.quads().len())
                ),
            }
            checked += 1;
        }
    }
    laid_out(app, (false, false));
    checked
}

/// A brush stroke's preview on the World.
fn stroke_only() -> (tempfile::TempDir, Application) {
    let (temporary, mut app) = brush_application();
    app.control(Control::BrushSize(8)).unwrap();
    acknowledge_ui(&mut app);
    let start = cell_pixel(&mut app, 3, 3);
    route(&mut app, &button(true, start)).unwrap();
    (temporary, app)
}

#[test]
fn every_candidate_presents_at_its_own_limit_and_gives_way_one_below() {
    let mut checked = 0;
    let (_temporary, mut app) = stroke_only();
    // The sand stroke draws grass edges: its frame has ghosts.
    assert!(!crate::prototype::transition_view::transition_ghosts(&app).is_empty());
    checked += assert_boundaries(&mut app);
    let (_temporary, mut app) = brush_application();
    acknowledge_ui(&mut app);
    checked += assert_boundaries(&mut app);
    assert_eq!(checked, 2 * (3 + 1));
}
