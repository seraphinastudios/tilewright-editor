// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The frame's compose candidates: the whole overlay, then no overlay.
use super::brush_application;
use crate::prototype::ComposeCandidate;
use crate::workspace_render::CompositionError;
use tilewright_scene::Quad;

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

#[test]
fn only_an_exceeded_limit_before_the_last_candidate_moves_to_the_next() {
    let quad = any_quad();
    let overlay = vec![quad; 3];
    let candidates = crate::prototype::compose_candidates(&overlay);
    let exceeded = || CompositionError::Scene(tilewright_scene::Error::LimitExceeded);
    // Any error but the limit is returned from the first candidate.
    let mut tried = Vec::new();
    let result = crate::prototype::compose_first_fitting(&candidates, |overlay| {
        tried.push(overlay.len());
        Err(CompositionError::TargetMismatch)
    });
    assert!(matches!(result, Err(CompositionError::TargetMismatch)));
    assert_eq!(tried, [3]);
    // The limit moves on; a bare frame past it is returned, once each.
    let mut tried = Vec::new();
    let result = crate::prototype::compose_first_fitting(&candidates, |overlay| {
        tried.push(overlay.len());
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
