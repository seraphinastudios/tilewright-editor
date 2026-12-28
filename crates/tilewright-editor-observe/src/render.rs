// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! `render`: a region of the catalog's view drawn by the CPU reference
//! renderer, the one every pick mask and the scripted demo's evidence
//! come from. This module only computes pixels: the binary encodes them as
//! a PNG and writes the one file `--out` names (see `docs/CLI.md`), and
//! nothing here opens, creates or writes a file.
//!
//! The image is the World scene only: ground and placed objects, as the
//! desktop editor draws them, with no cell overlay, zone tint, selection
//! or interface. The camera is the desktop's default view camera for the
//! region (centred on the region, art pixels at `--scale` screen pixels
//! each), and the image is that camera's viewport sized to hold
//! everything the region draws, centred on the region: what the desktop
//! shows of the same region, uncut. While the catalog contains project art,
//! the image also carries the project-art mark in rows added below it, and
//! on an image too narrow for the mark's text in columns added right of it
//! (`tilewright_editor_preview::mark`), and its report says so.
use crate::cli::{Outcome, not_loaded, printed, refused};
use crate::limits::{
    MAXIMUM_RENDER_DIAGNOSTICS, MAXIMUM_RENDER_PIXELS, MAXIMUM_RENDER_SIDE, MAXIMUM_RENDER_TILES,
};
use crate::node::{Map, Node};
use crate::world::{Catalog, Observed};
use std::ffi::OsString;
use std::path::Path;
use tilewright_editor_document::revision_hex;
use tilewright_editor_preview::{Extent, PreviewLimits, ReferenceFrame, ViewSpec, mark};

pub const FORMAT: &str = "tilewright.editor-render/1";

/// The parsed arguments of `render`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub root: OsString,
    pub out: OsString,
    /// Tiles `[x, y, width, height]`, width and height at least 1; `None`
    /// is the whole view.
    pub region: Option<[i64; 4]>,
    /// Screen pixels per art pixel, 1 to `MAXIMUM_RENDER_SCALE`.
    pub scale: u32,
    /// Render layers not drawn (`--hide-layers`), distinct; each must be a
    /// render layer of the World profile, which [`frame_region`] checks.
    pub hidden: Vec<String>,
    /// Quarter turns clockwise the view is turned (`--rotation`), 0 to 3;
    /// only an isometric view turns, which [`frame_region`] checks.
    pub rotation: u8,
    /// The view clock in milliseconds (`--clock`, ADR 0023), 0 to
    /// `MAXIMUM_RENDER_CLOCK`: each animation is drawn at its frame then.
    pub clock: u64,
    pub json: bool,
}

/// A drawn region: its pixels, and the report to print once the binary has
/// encoded and written them.
pub struct Rendered {
    pub frame: ReferenceFrame,
    report: Map,
    json: bool,
}

impl Rendered {
    /// The success report, with the PNG's length and SHA-256 digest.
    pub fn finish(self, png_bytes: usize, sha256: &[u8; 32]) -> Outcome {
        printed(
            &with_png(self.report, png_bytes, sha256),
            self.json,
            crate::cli::EXIT_SUCCESS,
        )
    }
}

/// `report` with the PNG's length and SHA-256 digest.
pub fn with_png(report: Map, png_bytes: usize, sha256: &[u8; 32]) -> Map {
    report.with(
        "png",
        Map::new()
            .count("bytes", png_bytes)
            .with("sha256", Node::Text(revision_hex(sha256))),
    )
}

/// Why a region cannot be drawn: a stable code and this editor's message.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: &'static str,
    /// More of the message, this editor's words and bounded ids, with a
    /// leading space, when there is more to say.
    pub detail: Option<String>,
}

impl Refusal {
    /// The whole message.
    pub fn text(&self) -> String {
        format!("{}{}", self.message, self.detail.as_deref().unwrap_or(""))
    }
}

pub(crate) const fn refusal(code: &'static str, message: &'static str) -> Refusal {
    Refusal {
        code,
        message,
        detail: None,
    }
}

/// Opens the world of `request`; its load failure is the output (exit 3).
///
/// # Errors
/// The outcome to print when the world does not load.
pub fn open(request: &Request) -> Result<Observed, Outcome> {
    Observed::open(Path::new(&request.root))
        .map_err(|diagnostics| not_loaded(&diagnostics, request.json))
}

/// Side of the square viewport a region is first compiled in, to find what
/// it draws: the largest image side and a pixel more on every edge. The
/// renderer keeps every quad that reaches into a viewport with its full
/// corners and drops the rest, so a dropped quad lies at least a pixel
/// past the largest image, and a kept quad that touches it reaches past
/// that image's edge, which [`frame`] refuses.
const MEASURE: u32 = MAXIMUM_RENDER_SIDE + 2;

/// Why an image cannot be framed.
const TOO_LARGE: &str = "The image would exceed 8,192 pixels a side or 16,777,216 pixels.";

/// Why a region the desktop view can show cannot be prepared at this size.
const OVER_WORK: &str = "The region at this scale exceeds the renderer's scene budget; narrow the region or lower the scale.";

/// Draws `request`'s region of `observed`'s catalog view.
///
/// # Errors
/// The refusal to print (exit 4).
pub fn render(observed: &Observed, request: &Request) -> Result<Rendered, Outcome> {
    let json = request.json;
    let framed = frame_region(observed, request)?;
    let (frame, report) = draw(observed, framed, request.scale)
        .map_err(|refusal| refused(refusal.code, &refusal.text(), json))?;
    Ok(Rendered {
        frame,
        report,
        json,
    })
}

/// Draws a framed region at `scale`: its pixels, and its report without
/// the PNG's facts, which [`with_png`] adds.
///
/// # Errors
/// `render.failed` when the reference renderer cannot draw it.
pub fn draw(
    observed: &Observed,
    framed: Framed<'_>,
    scale: u32,
) -> Result<(ReferenceFrame, Map), Refusal> {
    let Framed {
        prepared,
        view: (plane, layer, region, tiles),
        hidden,
        rotation,
        clock,
    } = framed;
    let failed = || {
        refusal(
            "render.failed",
            "The reference renderer could not draw the view.",
        )
    };
    let mut frame = prepared.reference_frame().map_err(|_| failed())?;
    let added = (prepared.project_art_resources > 0)
        .then(|| (mark::rows(frame.width), mark::columns(frame.width)));
    if added.is_some() {
        frame = mark::marked(&frame).ok_or_else(failed)?;
    }
    let report = report(
        observed,
        scale,
        (plane, layer, region, tiles),
        (&frame, &hidden, rotation, clock),
        added,
        &prepared.diagnostics,
    );
    Ok((frame, report))
}

/// A region framed and prepared for drawing, not yet drawn.
pub struct Framed<'a> {
    /// The World scene in its final viewport, whose size is the image's.
    pub prepared: tilewright_editor_preview::PreparedPreview,
    /// Plane, spatial layer, region and its tile count.
    pub view: (&'a str, i32, [i64; 4], usize),
    /// The render layers not drawn, in the profile's render-layer order.
    pub hidden: Vec<String>,
    /// Quarter turns clockwise the view is turned (ADR 0022).
    pub rotation: u8,
    /// The view clock in milliseconds (ADR 0023).
    pub clock: u64,
}

impl Framed<'_> {
    /// `[width, height]` of the image, the project-art mark's rows and
    /// columns included when the catalog contains project art.
    pub fn size(&self) -> [u32; 2] {
        let viewport = self.prepared.scene.viewport();
        if self.mark_rows().is_some() {
            // Within the image bounds already checked, so it cannot overflow.
            mark::size(viewport.width, viewport.height).unwrap_or([viewport.width, viewport.height])
        } else {
            [viewport.width, viewport.height]
        }
    }

    /// The rows the project-art mark adds below the drawn view, when the
    /// catalog contains project art (see [`mark`]).
    pub fn mark_rows(&self) -> Option<u32> {
        (self.prepared.project_art_resources > 0)
            .then(|| mark::rows(self.prepared.scene.viewport().width))
    }
}

/// Checks `request`'s region of `observed`'s catalog view, frames it and
/// prepares it for drawing: everything [`render`] does but the drawing.
///
/// # Errors
/// The refusal to print (exit 4).
pub fn frame_region<'a>(observed: &'a Observed, request: &Request) -> Result<Framed<'a>, Outcome> {
    frame_view_shown(
        observed,
        request.region,
        request.scale,
        (&request.hidden, request.rotation, request.clock),
    )
    .map_err(|refusal| refused(refusal.code, &refusal.text(), request.json))
}

/// [`frame_region`] for `region` (`None`: the whole view) at `scale`.
///
/// # Errors
/// Why the region cannot be framed.
pub fn frame_view(
    observed: &Observed,
    region: Option<[i64; 4]>,
    scale: u32,
) -> Result<Framed<'_>, Refusal> {
    frame_view_hiding(observed, region, scale, &[])
}

/// [`frame_view`] without the render layers `hidden` names (ADR 0021,
/// E3): their terrain and objects are not drawn, and the image is framed
/// to what is. Every name must be a render layer of the World profile.
///
/// # Errors
/// Why the region cannot be framed: `target.unknown` for a name that is
/// not a render layer, naming its place in the list.
pub fn frame_view_hiding<'a>(
    observed: &'a Observed,
    region: Option<[i64; 4]>,
    scale: u32,
    hidden: &[String],
) -> Result<Framed<'a>, Refusal> {
    frame_view_shown(observed, region, scale, (hidden, 0, 0))
}

/// [`frame_view_hiding`] with the view turned `rotation` quarter turns
/// clockwise (ADR 0022), only an isometric view turning, and at view clock
/// `clock` milliseconds (ADR 0023), which chooses each animation's frame.
///
/// # Errors
/// Why the region cannot be framed: also `target.unknown` for a turn of
/// a top-down view, or one past 3.
pub fn frame_view_shown<'a>(
    observed: &'a Observed,
    region: Option<[i64; 4]>,
    scale: u32,
    (hidden, rotation, clock): (&[String], u8, u64),
) -> Result<Framed<'a>, Refusal> {
    let (catalog, resources) = match &observed.catalog {
        Catalog::Absent => {
            return Err(refusal(
                "catalog.absent",
                "The world has no editor catalog (preview.jsonc), so it has no view to render.",
            ));
        }
        Catalog::Invalid(_) => {
            return Err(refusal(
                "catalog.invalid",
                "The editor catalog does not load; lint reports why.",
            ));
        }
        Catalog::Loaded(loaded) => (&loaded.0, &loaded.1),
    };
    let (plane, layer, bounds) = catalog.view();
    let region = region.unwrap_or(bounds);
    let tiles = region_tiles(region)
        .ok_or_else(|| refusal("output.budget", "The region has more than 4,096 tiles."))?;
    if !inside(region, bounds) {
        return Err(refusal(
            "target.unknown",
            "The region is not inside the catalog's view.",
        ));
    }
    let world = observed.world();
    let hidden = hidden_layers(world, hidden)?;
    turnable(world, rotation)?;
    // A region that cannot be prepared is the world's fault when the
    // desktop's own default view cannot be prepared either; otherwise it is
    // this render's work (the region at this scale) that is too much.
    let unprepared = || {
        let desktop = catalog.default_view(world, 1280, 800, 1);
        if tilewright_editor_preview::loader::prepare_view(
            observed.document.source(),
            world,
            catalog,
            resources,
            &desktop,
            PreviewLimits::default(),
        )
        .is_err()
        {
            refusal(
                "preview.unprepared",
                "The view cannot be prepared for display; lint reports why.",
            )
        } else {
            refusal("output.budget", OVER_WORK)
        }
    };
    let too_large = || refusal("output.budget", TOO_LARGE);
    // First compile in the largest viewport to find what the region draws,
    // then again in a viewport that holds exactly that, centred on the same
    // point. Both viewports have even sides, so the camera moves every quad
    // by whole pixels between them and the second frame holds what the
    // first measured.
    // The measuring compile only finds the frame; the final compile, at the
    // default limits, enforces the real budget. The renderer charges each
    // quad's raster samples clipped to the viewport, a pixel row and column
    // past the quad included, so a quad that spans the final frame costs
    // more in the larger measuring viewport: the measuring compile gets
    // four times the sample budget so that it never refuses a region whose
    // final compile fits. It draws nothing, so the headroom costs no memory.
    let mut measuring = PreviewLimits::default();
    measuring.scene.maximum_dimension = measuring.scene.maximum_dimension.max(MEASURE);
    measuring.scene.maximum_pixels = u64::from(MEASURE) * u64::from(MEASURE);
    measuring.scene.maximum_raster_samples =
        measuring.scene.maximum_raster_samples.saturating_mul(4);
    let measured = tilewright_editor_preview::loader::prepare_view(
        observed.document.source(),
        world,
        catalog,
        resources,
        &view(
            catalog,
            world,
            (region, &hidden, rotation, clock),
            scale,
            [MEASURE, MEASURE],
        ),
        measuring,
    )
    .map_err(|_| unprepared())?;
    let [width, height] = frame(measured.extent()).ok_or_else(|| Refusal {
        detail: outside_art(world, catalog, (region, scale), &measured),
        ..too_large()
    })?;
    // The project-art mark adds rows below the image, and columns right of
    // a narrow one; the marked image
    // keeps within the image bounds.
    if catalog.contains_project_art()
        && !mark::size(width, height).is_some_and(|[width, height]| fits(width, height))
    {
        return Err(too_large());
    }
    let prepared = tilewright_editor_preview::loader::prepare_view(
        observed.document.source(),
        world,
        catalog,
        resources,
        &view(
            catalog,
            world,
            (region, &hidden, rotation, clock),
            scale,
            [width, height],
        ),
        PreviewLimits::default(),
    )
    .map_err(|_| unprepared())?;
    Ok(Framed {
        prepared,
        view: (plane, layer, region, tiles),
        hidden,
        rotation,
        clock,
    })
}

/// Whether `world`'s view can be turned `rotation` quarter turns: 0
/// always, 1 to 3 in an isometric view only (ADR 0022).
///
/// # Errors
/// `target.unknown` otherwise.
fn turnable(world: &tilewright_source::World, rotation: u8) -> Result<(), Refusal> {
    let isometric = matches!(
        world.profile().projection,
        tilewright_source::Projection::Isometric { .. }
    );
    if rotation > 3 || (rotation != 0 && !isometric) {
        return Err(refusal(
            "target.unknown",
            "Only an isometric view can be turned, by 0, 90, 180 or 270 degrees.",
        ));
    }
    Ok(())
}

/// The render layers `hidden` names, in the profile's render-layer order.
///
/// # Errors
/// `target.unknown` for a name that is not a render layer of the profile,
/// naming its place in the list: error lines never carry the name.
fn hidden_layers(
    world: &tilewright_source::World,
    hidden: &[String],
) -> Result<Vec<String>, Refusal> {
    let profile = world.profile();
    if let Some(index) = hidden
        .iter()
        .position(|name| profile.render_layer_index(name).is_none())
    {
        return Err(Refusal {
            detail: Some(format!(
                " Name {} of {} is not one.",
                index + 1,
                hidden.len()
            )),
            ..refusal(
                "target.unknown",
                "A hidden layer must be a render layer of the world's profile.",
            )
        });
    }
    Ok(profile
        .render_layers
        .iter()
        .filter(|name| hidden.contains(name))
        .cloned()
        .collect())
}

/// Most head tiles a refusal lists of objects whose art reaches into a
/// region from outside it: with World's widest coordinates (14
/// characters each) two tiles keep the whole message within the report's
/// text bound of 256 characters.
const LISTED_OUTSIDE: usize = 2;

/// When the region's own tiles would fit the image bounds but objects
/// whose head tile lies outside it are drawn, because their art reaches
/// into it (ADR 0021), that art, drawn whole, set the image's size: the
/// refusal's words naming the first of them.
fn outside_art(
    world: &tilewright_source::World,
    catalog: &tilewright_editor_preview::PreviewCatalog,
    (region, scale): ([i64; 4], u32),
    prepared: &tilewright_editor_preview::PreparedPreview,
) -> Option<String> {
    let tiles = |count: i64, pixels: u32| {
        u64::try_from(count)
            .ok()?
            .checked_mul(u64::from(pixels))?
            .checked_mul(u64::from(scale))
    };
    let own = match world.profile().projection {
        tilewright_source::Projection::Isometric {
            tile_width,
            tile_height,
        } => tiles(region[2] + region[3], tile_width / 2)
            .zip(tiles(region[2] + region[3], tile_height / 2)),
        tilewright_source::Projection::TopDown { tile_size, .. } => {
            tiles(region[2], tile_size).zip(tiles(region[3], tile_size))
        }
    };
    let own_fits = own.is_some_and(|(width, height)| {
        u32::try_from(width)
            .ok()
            .zip(u32::try_from(height).ok())
            .is_some_and(|(width, height)| fits(width, height))
    });
    if !own_fits {
        return None;
    }
    let scoped = catalog
        .with_view_bounds(region, PreviewLimits::default())
        .ok()?;
    // Only numbers: error lines never carry world text.
    let mut outside: Vec<[i64; 2]> = prepared
        .picks
        .values()
        .filter_map(|key| match key {
            tilewright_editor_preview::SelectionKey::Object { uid }
                if !scoped.in_active_view(world, uid) =>
            {
                tilewright_editor_preview::placed_tile(world, uid).map(|(_, _, tile)| tile)
            }
            _ => None,
        })
        .collect();
    if outside.is_empty() {
        return None;
    }
    let objects = outside.len();
    outside.sort_unstable();
    outside.dedup();
    let listed: Vec<String> = outside
        .iter()
        .take(LISTED_OUTSIDE)
        .map(|[x, y]| format!("({x}, {y})"))
        .collect();
    Some(format!(
        " The region's own tiles fit, but art of {objects} object(s) from outside it reaches in and is drawn whole, from tiles {}{}.",
        listed.join(", "),
        if outside.len() > listed.len() {
            " and others"
        } else {
            ""
        }
    ))
}

/// The `image` member of a report: the view drawn, how, and the `width`
/// and `height` of its image, `mark`'s rows and columns included.
pub(crate) fn image(
    scale: u32,
    (plane, layer, region, tiles): (&str, i32, [i64; 4], usize),
    ([width, height], hidden, rotation, clock): ([u32; 2], &[String], u8, u64),
    mark: Option<(u32, u32)>,
) -> Map {
    let image = Map::new()
        .text("plane", plane)
        .with("layer", layer)
        .with("region", Node::List(region.map(Node::Integer).to_vec()))
        .count("tiles", tiles)
        .with("scale", scale)
        .with("width", width)
        .with("height", height);
    // Only on a marked image, so other reports are unchanged: the last
    // `mark_rows` rows of the image are the project-art mark, and on a
    // narrow image so are its last `mark_columns` columns.
    let image = match mark {
        Some((rows, 0)) => image.with("mark_rows", rows),
        Some((rows, columns)) => image.with("mark_rows", rows).with("mark_columns", columns),
        None => image,
    };
    // Only while layers are hidden, so other reports are unchanged.
    let image = if hidden.is_empty() {
        image
    } else {
        image.ids("hidden_layers", hidden.iter().map(String::as_str))
    };
    // Only on a turned view, so other reports are unchanged: the clockwise
    // turn in degrees.
    let image = if rotation == 0 {
        image
    } else {
        image.with("rotation", u32::from(rotation) * 90)
    };
    // Only at a nonzero clock, so other reports are unchanged: the view
    // clock in milliseconds (ADR 0023).
    if clock == 0 {
        image
    } else {
        image.with(
            "clock",
            Node::Integer(i64::try_from(clock).unwrap_or(i64::MAX)),
        )
    }
}

/// The success report without the PNG's facts, which
/// [`Rendered::finish`] adds.
fn report(
    observed: &Observed,
    scale: u32,
    view: (&str, i32, [i64; 4], usize),
    (frame, hidden, rotation, clock): (&ReferenceFrame, &[String], u8, u64),
    mark: Option<(u32, u32)>,
    diagnostics: &[tilewright_editor_preview::PreviewDiagnostic],
) -> Map {
    let image = image(
        scale,
        view,
        ([frame.width, frame.height], hidden, rotation, clock),
        mark,
    );
    observed
        .header(FORMAT)
        .with("catalog", observed.catalog_status(true))
        .with("image", image)
        .bounded(
            "diagnostics",
            diagnostics,
            MAXIMUM_RENDER_DIAGNOSTICS,
            |diagnostic| {
                Map::new()
                    .with("code", Node::Text(diagnostic.code.into()))
                    .text("message", &diagnostic.message)
                    .into()
            },
        )
}

/// The number of tiles of `region`, if it is at most
/// [`MAXIMUM_RENDER_TILES`]. Width and height are at least 1.
fn region_tiles(region: [i64; 4]) -> Option<usize> {
    region[2]
        .checked_mul(region[3])
        .and_then(|tiles| usize::try_from(tiles).ok())
        .filter(|tiles| *tiles <= MAXIMUM_RENDER_TILES)
}

/// Whether tile rectangle `region` lies inside `bounds`, both
/// `[x, y, width, height]` with positive sizes.
fn inside(region: [i64; 4], bounds: [i64; 4]) -> bool {
    let end = |rectangle: [i64; 4], axis: usize| rectangle[axis].checked_add(rectangle[axis + 2]);
    (0..2).all(|axis| {
        region[axis] >= bounds[axis]
            && matches!((end(region, axis), end(bounds, axis)), (Some(inner), Some(outer)) if inner <= outer)
    })
}

/// The desktop's default view of the catalog, narrowed to `region`,
/// without the `hidden` render layers, turned `rotation` quarter turns and
/// at view clock `clock`: the camera centred on it at zoom `scale`, with a
/// `size` viewport.
fn view(
    catalog: &tilewright_editor_preview::PreviewCatalog,
    world: &tilewright_source::World,
    (region, hidden, rotation, clock): ([i64; 4], &[String], u8, u64),
    scale: u32,
    size: [u32; 2],
) -> ViewSpec {
    let mut view = catalog.default_view(world, size[0], size[1], 1);
    view.bounds = region;
    view.hidden_layers = hidden.iter().cloned().collect();
    view.rotation = rotation;
    view.clock_millis = clock;
    #[allow(clippy::cast_precision_loss)]
    let center = [
        region[0] as f64 + region[2] as f64 / 2.0,
        region[1] as f64 + region[3] as f64 / 2.0,
    ];
    view.camera.center = center;
    #[allow(clippy::cast_precision_loss)]
    let zoom = scale as f32;
    view.camera.zoom = zoom;
    view
}

/// The image size for what a region draws in the measuring viewport: the
/// smallest viewport with even sides, centred where the measuring one is,
/// that holds every quad corner, at least 2 × 2. `None` when an identity
/// drew nothing there (so it may lie wholly outside it), or the size is
/// past the image bounds.
fn frame(extent: Extent) -> Option<[u32; 2]> {
    if extent.undrawn > 0 {
        return None;
    }
    let center = f64::from(MEASURE / 2);
    let half = |low: f32, high: f32| -> Option<u32> {
        let reach = (center - f64::from(low).floor()).max(f64::from(high).ceil() - center);
        // Within the image bounds, so the cast is exact.
        (reach <= f64::from(MAXIMUM_RENDER_SIDE / 2)).then(|| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let reach = reach.max(1.0) as u32;
            reach
        })
    };
    let [width, height] = match extent.bounds {
        None => [2, 2],
        Some([left, top, right, bottom]) => [2 * half(left, right)?, 2 * half(top, bottom)?],
    };
    fits(width, height).then_some([width, height])
}

/// Whether a `width` × `height` image is within the image bounds.
const fn fits(width: u32, height: u32) -> bool {
    width <= MAXIMUM_RENDER_SIDE
        && height <= MAXIMUM_RENDER_SIDE
        && (width as u64) * (height as u64) <= MAXIMUM_RENDER_PIXELS
}

#[cfg(test)]
mod tests {
    use super::{Extent, MEASURE, fits, frame, inside, region_tiles};

    #[test]
    fn the_tile_bound_is_inclusive_and_overflow_is_refused() {
        assert_eq!(region_tiles([0, 0, 64, 64]), Some(4_096));
        assert_eq!(region_tiles([0, 0, 4_096, 1]), Some(4_096));
        assert_eq!(region_tiles([0, 0, 4_097, 1]), None);
        assert_eq!(region_tiles([0, 0, 1, 4_097]), None);
        assert_eq!(region_tiles([0, 0, i64::MAX, 2]), None);
        assert_eq!(
            region_tiles([0, 0, 4_096, 1]),
            Some(tilewright_editor_preview::PreviewLimits::default().maximum_cells)
        );
    }

    #[test]
    fn a_region_is_inside_only_when_every_edge_is() {
        let bounds = [-2, 3, 8, 6];
        assert!(inside(bounds, bounds));
        assert!(inside([-2, 3, 1, 1], bounds));
        assert!(inside([5, 8, 1, 1], bounds));
        for region in [
            [-3, 3, 1, 1],
            [-2, 2, 1, 1],
            [6, 3, 1, 1],
            [-2, 9, 1, 1],
            [-2, 3, 9, 6],
            [-2, 3, 8, 7],
            [i64::MAX, 3, 1, 1],
        ] {
            assert!(!inside(region, bounds), "{region:?}");
        }
        assert!(!inside([0, 0, 1, 1], [i64::MAX - 1, 0, 2, 1]));
    }

    #[test]
    fn the_pixel_bounds_are_inclusive() {
        assert!(fits(8_192, 2_048));
        assert!(fits(2_048, 8_192));
        assert!(fits(4_096, 4_096));
        assert!(!fits(8_194, 2));
        assert!(!fits(2, 8_194));
        assert!(!fits(8_192, 2_050));
        assert!(!fits(4_098, 4_096));
    }

    fn extent(bounds: [f32; 4]) -> Extent {
        Extent {
            bounds: Some(bounds),
            undrawn: 0,
        }
    }

    #[test]
    fn the_frame_is_centred_even_and_holds_every_corner() {
        let center = f32::from(u16::try_from(MEASURE / 2).unwrap());
        assert_eq!(MEASURE, 8_194);
        // 10 pixels left and 30 right of the centre, 5 up and 3.5 down.
        let measured = extent([center - 10.0, center - 5.0, center + 30.0, center + 3.5]);
        assert_eq!(frame(measured), Some([60, 10]));
        // A fraction past a pixel edge takes the whole pixel.
        let measured = extent([center - 10.25, center - 1.0, center + 1.0, center + 1.0]);
        assert_eq!(frame(measured), Some([22, 2]));
        assert_eq!(
            frame(extent([center, center, center, center])),
            Some([2, 2])
        );
        assert_eq!(
            frame(Extent {
                bounds: None,
                undrawn: 0
            }),
            Some([2, 2])
        );
        // The measuring viewport less its one-pixel ring fits exactly; the
        // ring, or a fraction into it, does not.
        let whole = f32::from(u16::try_from(MEASURE).unwrap());
        assert_eq!(
            frame(extent([1.0, center - 1.0, whole - 1.0, center + 1.0])),
            Some([8_192, 2])
        );
        assert_eq!(frame(extent([0.0, center, center, center])), None);
        assert_eq!(frame(extent([0.5, center, center, center])), None);
        assert_eq!(frame(extent([center, center, whole - 0.5, center])), None);
        assert_eq!(frame(extent([center, center, center, whole])), None);
        // Within each side but past the pixel bound.
        assert_eq!(frame(extent([1.0, 1.0, whole - 1.0, whole - 1.0])), None);
        assert_eq!(
            frame(extent([
                1.0,
                center - 1_024.0,
                whole - 1.0,
                center + 1_024.0
            ])),
            Some([8_192, 2_048])
        );
        assert_eq!(
            frame(extent([
                1.0,
                center - 1_025.0,
                whole - 1.0,
                center + 1_024.0
            ])),
            None
        );
        // An identity with no quad in the measuring viewport is refused.
        assert_eq!(
            frame(Extent {
                bounds: Some([center, center, center, center]),
                undrawn: 1
            }),
            None
        );
    }
}
