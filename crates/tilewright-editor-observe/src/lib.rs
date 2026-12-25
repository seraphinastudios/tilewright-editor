// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

//! Read-only observation of a world for front ends that do not draw it:
//! the `overview`, `tile`, `catalog`, `lint`,
//! `render` and `stack` commands of the
//! `tilewright-editor` binary today, and the observe tools of the MCP
//! server later (issue #57). See `docs/CLI.md`.
//!
//! Read-only by construction: this crate opens no file for writing and
//! creates none. `render` returns pixels; the binary encodes them and
//! writes the one new file its `--out` names, refusing any output path it
//! can see is inside the world (`docs/CLI.md` lists what it cannot see). A
//! world is
//! opened with
//! `WorldDocument::open_unindexed`, its catalog with the preview loader, and nothing
//! here holds a session, a recovery store, a transaction or any other write
//! authority: this crate never builds a `Session` and does not depend
//! directly on the transaction, history or recovery crates.
//! Every fact comes from the World, document, preview and ui crates, the
//! same functions the desktop editor draws from. Every report is bounded
//! ([`limits`]) and world text in it is data: clipped, and escaped in both
//! printed forms.

pub mod catalog;
pub mod cli;
pub mod limits;
pub mod line;
pub mod lint;
pub mod node;
pub mod overview;
pub mod render;
pub mod stack;
pub mod tile;
pub mod world;
