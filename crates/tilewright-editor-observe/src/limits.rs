// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Every bound of the read-only reports, in one place. `docs/CLI.md` lists
//! the same numbers. A list cut at its bound is followed by `<name>_more`
//! with how many items it left out; free text cut at its bound is followed
//! by `<name>_clipped: true`.
//!
//! The list bounds are computed so that every report fits the output budget
//! even at its worst: every list full, every identifier at World's longest
//! (128 characters, field names 64), and every free-text value 256
//! characters that each print as a 12-byte JSON surrogate-pair escape.
//! Tests build a near-worst case and check that it fits
//! (`reports_at_every_bound_...` in `tests/worlds.rs`,
//! `the_largest_load_failure_fits_the_budget`); their JSON is about 448 KB
//! for `overview`, 437 KB for `tile`, 387 KB for `catalog`, 117 KB for
//! `lint` and 827 KB for a load failure, against a
//! budget of 1,048,576 bytes. The text form is smaller.

/// Most characters of one free-text value: a title, a name, a version, a
/// field value, a diagnostic message. Identifiers are at most 128
/// characters, so they are never clipped.
pub const MAXIMUM_TEXT_CHARACTERS: usize = 256;

/// The largest `render --clock` and MCP `render` `clock`, in milliseconds:
/// 2^53 - 1, the largest integer every JSON reader holds exactly.
pub const MAXIMUM_RENDER_CLOCK: u64 = 9_007_199_254_740_991;

/// Most bytes of one printed report. A report past it is refused with
/// `output.budget` rather than cut; the bounds below keep every report
/// under it.
pub const MAXIMUM_OUTPUT_BYTES: usize = 1 << 20;

/// `overview`: planes, spatial layers of a plane, render layers and
/// terrains of the profile.
pub const MAXIMUM_PLANES: usize = 64;
pub const MAXIMUM_LAYERS: usize = 16;
pub const MAXIMUM_RENDER_LAYERS: usize = 64;
pub const MAXIMUM_TERRAINS: usize = 64;

/// `overview`: zones of the catalog's view, and the entries of each grant
/// list (per-uid moves and fields, terrain grids and their values,
/// per-prototype object grants).
pub const MAXIMUM_VIEW_ZONES: usize = 64;
pub const MAXIMUM_GRANTS: usize = 64;

/// Field names, default names and granted field names listed for one
/// object or one prototype, and fields of one object.
pub const MAXIMUM_FIELDS: usize = 8;

/// `catalog`: variants, and mixes, listed for one prototype.
pub const MAXIMUM_VARIANTS: usize = 16;

/// `tile`: objects on the tile and portals that lead to it.
pub const MAXIMUM_TILE_OBJECTS: usize = 16;
pub const MAXIMUM_ARRIVALS: usize = 8;

/// `tile`: anchors on the tile, as the desktop inspector lists them.
pub const MAXIMUM_TILE_ANCHORS: usize = tilewright_editor_ui::anchors::MAXIMUM_TILE_ANCHORS;

/// `catalog`: prototypes and terrain choices, and zones (each zone carries a
/// free-text name). `--match` narrows them.
pub const MAXIMUM_PROTOTYPES: usize = 128;
pub const MAXIMUM_TERRAIN_CHOICES: usize = 128;
pub const MAXIMUM_ZONES: usize = 64;

/// `catalog`: most UTF-8 bytes of `--match`, as the Place palette filter.
pub const MAXIMUM_MATCH_BYTES: usize = tilewright_editor_ui::tools::MAX_FILTER_BYTES;

/// `lint`: findings listed; every finding is still counted by severity.
pub const MAXIMUM_FINDINGS: usize = 256;

/// Load failures: diagnostics listed. World keeps at most
/// `tilewright_editor_document::MAXIMUM_DIAGNOSTICS` (256) itself;
/// `problems` counts them all.
pub const MAXIMUM_DIAGNOSTICS: usize = 128;

/// `render`: most tiles in the region, the preview's own view budget
/// (`PreviewLimits::default().maximum_cells`); a test keeps them equal.
pub const MAXIMUM_RENDER_TILES: usize = 4_096;

/// `render`: most pixels on either side of the image, and in all, the
/// reference renderer's own target limits (`TargetLimits::default()`).
/// The image grows with the region, the tile size and `--scale`: a 64 × 64
/// region of 32-pixel top-down tiles is at least 2,048 pixels a side at
/// scale 1 and 4,096 at scale 2, the most pixels this allows in all, while
/// one side may reach 8,192 when the other is at most 2,048.
pub const MAXIMUM_RENDER_SIDE: u32 = 8_192;
pub const MAXIMUM_RENDER_PIXELS: u64 = 16_777_216;

/// `render`: the largest `--scale`, screen pixels per art pixel, the
/// renderer's own largest zoom.
pub const MAXIMUM_RENDER_SCALE: u32 = 8;

/// `render`: most bytes of the PNG file, a backstop checked after
/// encoding. An RGBA image of the most pixels is 4 bytes a pixel and a
/// filter byte a row before compression; DEFLATE that stores data it
/// cannot shrink adds 5 bytes per 65,535, and the PNG chunks a few more,
/// far less than the extra MiB here.
pub const MAXIMUM_PNG_BYTES: usize = 4 * 16_777_216 + 8_192 + (1 << 20);

/// `render`: most render layers `--hide-layers` (and the MCP `render`
/// tool's `hidden_layers`) may name. Each must be a render layer of the
/// World profile.
pub const MAXIMUM_HIDDEN_LAYERS: usize = 64;

/// `render`: most bytes of one hidden layer name, World's identifier
/// limit.
pub const MAXIMUM_LAYER_NAME_BYTES: usize = 128;

/// `render`: preview diagnostics listed in the report.
pub const MAXIMUM_RENDER_DIAGNOSTICS: usize = 16;

/// `stack` (and the MCP `stack` tool): entries listed, front to back.
pub const MAXIMUM_STACK_ENTRIES: usize = 64;
