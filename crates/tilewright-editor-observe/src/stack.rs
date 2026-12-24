// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! `stack`: everything drawn at one pixel of the image `render` draws with
//! the same options, front to back (ADR 0024): what a click there in the
//! desktop's Select mode lists and steps through. Only the quads over the
//! pixel are looked at; nothing is drawn, written or selected.
use crate::cli::{EXIT_SUCCESS, Outcome, not_loaded, printed, refused};
use crate::limits::MAXIMUM_STACK_ENTRIES;
use crate::node::{Map, Node};
use crate::render::{self, Framed, Refusal, refusal};
use crate::world::Observed;
use std::ffi::OsString;
use std::path::Path;
use tilewright_editor_preview::{SelectionKey, mark, placed_tile};
use tilewright_source::World;

pub const FORMAT: &str = "tilewright.editor-stack/1";

/// The parsed arguments of `stack`: the pixel, and the view as
/// [`render::Request`] has it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub root: OsString,
    /// Right and down from the image's top left corner.
    pub pixel: [u32; 2],
    pub region: Option<[i64; 4]>,
    pub scale: u32,
    pub hidden: Vec<String>,
    pub rotation: u8,
    pub clock: u64,
    pub json: bool,
}

/// Runs `stack`.
pub(crate) fn run(request: &Request) -> Outcome {
    let observed = match Observed::open(Path::new(&request.root)) {
        Ok(observed) => observed,
        Err(diagnostics) => return not_loaded(&diagnostics, request.json),
    };
    let reported = render::frame_view_shown(
        &observed,
        request.region,
        request.scale,
        (&request.hidden, request.rotation, request.clock),
    )
    .and_then(|framed| report(&observed, &framed, request.scale, request.pixel));
    match reported {
        Ok(report) => printed(&report, request.json, EXIT_SUCCESS),
        Err(refusal) => refused(refusal.code, &refusal.text(), request.json),
    }
}

/// What is drawn at pixel `[x, y]` of `framed`, as [`render::draw`] draws
/// it at `scale`.
///
/// # Errors
/// `target.unknown` for a pixel outside the drawn view, one of the
/// project-art mark included; `render.failed` when art there cannot be read.
pub fn report(
    observed: &Observed,
    framed: &Framed<'_>,
    scale: u32,
    [x, y]: [u32; 2],
) -> Result<Map, Refusal> {
    let prepared = &framed.prepared;
    let viewport = prepared.scene.viewport();
    if x >= viewport.width || y >= viewport.height {
        return Err(refusal(
            "target.unknown",
            "The pixel is not inside the drawn view.",
        ));
    }
    let stack = prepared
        .stack(prepared.frame_revision, x, y, MAXIMUM_STACK_ENTRIES)
        .map_err(|_| {
            refusal(
                "render.failed",
                "The art drawn at the pixel could not be read.",
            )
        })?;
    let marked = (prepared.project_art_resources > 0)
        .then(|| (mark::rows(viewport.width), mark::columns(viewport.width)));
    let world = observed.world();
    let entries = stack.keys.iter().map(|key| entry(world, key)).collect();
    Ok(observed
        .header(FORMAT)
        .with("catalog", observed.catalog_status(true))
        .with(
            "image",
            render::image(
                scale,
                framed.view,
                (framed.size(), &framed.hidden, framed.rotation, framed.clock),
                marked,
            ),
        )
        .with("pixel", Node::List(vec![x.into(), y.into()]))
        .with("stack", Node::List(entries))
        .count("stack_more", stack.more()))
}

/// One entry: a placed object with what decides its place in the draw
/// order, or a ground cell.
fn entry(world: &World, key: &SelectionKey) -> Node {
    match key {
        SelectionKey::Object { uid } => {
            let object = world.object(uid);
            Map::new()
                .with("kind", Node::Text("object".into()))
                .text("uid", uid)
                .optional_text("proto", object.map(|object| object.proto.as_str()))
                .with(
                    "tile",
                    placed_tile(world, uid).map_or(Node::Null, |(_, _, at)| at.into()),
                )
                .optional_text(
                    "render_layer",
                    object.and_then(|object| object.layer.as_deref()),
                )
                .with("sub_layer", object.map_or(0, |object| object.sub_layer))
                .with("z", object.map_or(0, |object| object.z))
                .into()
        }
        SelectionKey::Cell {
            plane,
            layer,
            grid,
            x,
            y,
        } => {
            // Null where nothing is stored: a terrain transition drew it.
            let grids = &world.profile().ground_layers;
            let index = grids.iter().position(|name| name == grid);
            let value = world
                .planes()
                .get(plane)
                .zip(index)
                .and_then(|(plane, index)| {
                    let size = i64::from(plane.chunk_size);
                    let chunk =
                        plane
                            .chunks
                            .get(&(*layer, x.div_euclid(size), y.div_euclid(size)))?;
                    let local = y.rem_euclid(size) * size + x.rem_euclid(size);
                    chunk.ground.get(index)?.value(usize::try_from(local).ok()?)
                });
            Map::new()
                .with("kind", Node::Text("ground".into()))
                .text("grid", grid)
                .with("tile", [*x, *y])
                .optional_text("value", value)
                .into()
        }
    }
}
