// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Reading one request line: strict JSON, one object, a known `request`
//! and exactly its members. An edit's action is read by the Action JSON
//! form's decoder ([`crate::action`]), which the MCP editing server
//! shares.
use crate::action::{decode_action, limits};
use tilewright_editor_ui::Action;
use tilewright_jsonc::{Document, Limits, Value};

/// Every request, in documentation order.
pub const REQUESTS: [&str; 5] = ["status", "edit", "undo", "redo", "quit"];

/// The runner's own refusal codes, for lines it cannot read as a request.
pub const TOO_LARGE: &str = "request.too_large";
pub const NOT_UTF8: &str = "request.not_utf8";
pub const PARSE: &str = "request.parse";
pub const INVALID: &str = "request.invalid";
pub const UNKNOWN: &str = "request.unknown";
/// Every one of them, in documentation order.
pub const CODES: [&str; 5] = [TOO_LARGE, NOT_UTF8, PARSE, INVALID, UNKNOWN];

/// The reader's limits for one request: one line of JSON without
/// comments, large enough for every action in the Action JSON form (a
/// stroke of 4,096 cells with the settings of an object scatter, a field
/// value of 4,096 values nested 8 deep).
const REQUEST_LIMITS: Limits = Limits {
    max_input_bytes: crate::MAXIMUM_REQUEST_BYTES,
    // The request, the action, then a field value its own bound deep.
    max_depth: 4 + limits::FIELD_VALUE_DEPTH,
    max_values: 3 * limits::CELLS + 512,
    max_array_items: limits::CELLS,
    max_object_keys: limits::OBJECT_KEYS,
    max_string_bytes: crate::MAXIMUM_REQUEST_BYTES,
    // As the Action JSON form allows.
    max_number_bytes: 128,
    max_comments: 0,
    max_comment_bytes: 0,
    max_lines: 1,
    max_line_bytes: crate::MAXIMUM_REQUEST_BYTES,
};

/// A request that was read.
#[derive(Debug, PartialEq)]
pub enum Request {
    Status,
    Edit(Action),
    Undo,
    Redo,
    Quit,
}

/// A request line that was refused: the request it names, when it names
/// a known one, a stable code and a message written here.
#[derive(Debug, Eq, PartialEq)]
pub struct Refused {
    pub request: Option<&'static str>,
    pub code: &'static str,
    pub message: String,
}

fn refused(
    request: Option<&'static str>,
    code: &'static str,
    message: impl Into<String>,
) -> Refused {
    Refused {
        request,
        code,
        message: message.into(),
    }
}

/// Reads one request line, without its newline.
pub fn read(line: &[u8]) -> Result<Request, Refused> {
    // A line ending in CR LF is read as if it ended in LF. CR is JSON
    // whitespace, so the reader would take it anyway; stripping it keeps
    // the line the reader sees the same as the MCP server's.
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let text = std::str::from_utf8(line)
        .map_err(|_| refused(None, NOT_UTF8, "a request is UTF-8 text"))?;
    let document = Document::parse(text, &REQUEST_LIMITS).map_err(|error| {
        refused(
            None,
            PARSE,
            format!(
                "a request is one JSON object on one line ({})",
                error.code.as_str()
            ),
        )
    })?;
    let members = document
        .root()
        .as_object()
        .ok_or_else(|| refused(None, INVALID, "a request is a JSON object"))?;
    let name = document
        .root()
        .get("request")
        .and_then(Value::as_str)
        .ok_or_else(|| refused(None, INVALID, "a request has a string member \"request\""))?;
    let Some(&known) = REQUESTS.iter().find(|known| **known == name) else {
        return Err(refused(
            None,
            UNKNOWN,
            "unknown request; see docs/SANDBOX.md for the list",
        ));
    };
    let expected: &[&str] = if known == "edit" {
        &["request", "action"]
    } else {
        &["request"]
    };
    // The reader refuses duplicate keys, so equal counts and every member
    // known means exactly these members.
    if members.len() != expected.len()
        || !members
            .iter()
            .all(|member| expected.contains(&member.key.as_str()))
    {
        return Err(refused(
            Some(known),
            INVALID,
            if known == "edit" {
                "an edit request has exactly the members request and action"
            } else {
                "this request has exactly the member request"
            },
        ));
    }
    Ok(match known {
        "status" => Request::Status,
        "edit" => edit(document.root().get("action").expect("members were checked"))?,
        "undo" => Request::Undo,
        "redo" => Request::Redo,
        _ => Request::Quit,
    })
}

/// An edit of `action`, read by the Action JSON form's decoder.
pub fn edit(action: &Value) -> Result<Request, Refused> {
    decode_action(action)
        .map(Request::Edit)
        .map_err(|error| Refused {
            request: Some("edit"),
            code: error.code().as_str(),
            message: format!("the action is not in the Action JSON form: {error}"),
        })
}

#[cfg(test)]
mod tests {
    use super::{CODES, REQUESTS, Request, limits, read};
    use serde_json::json;

    /// The action with the most JSON values: a whole stroke's cells and
    /// every entry and ground value an object scatter takes.
    #[test]
    fn the_largest_object_scatter_is_read() {
        let cells: Vec<[usize; 2]> = (0..limits::CELLS).map(|at| [at / 64, at % 64]).collect();
        let entry = json!({"proto": "pine", "variant": "old", "weight": 1});
        let values: Vec<String> = (0..limits::SCATTER_GROUND)
            .map(|index| format!("v{index:03}"))
            .collect();
        let line = json!({"request": "edit", "action": {"kind": "scatter_objects",
            "plane": "main", "layer": 0, "cells": cells,
            "entries": vec![entry; limits::SCATTER_ENTRIES], "density": 1, "distance": 1,
            "ground": {"grid": "floor", "values": values}, "seed": 1,
            "expected": "0".repeat(64)}});
        assert!(matches!(
            read(line.to_string().as_bytes()),
            Ok(Request::Edit(_))
        ));
    }

    #[test]
    fn each_request_has_exactly_its_members_and_none_names_a_file() {
        let action = r#"{"kind":"remove","uid":"marker_1","expected":"0000000000000000000000000000000000000000000000000000000000000000"}"#;
        for name in REQUESTS {
            let own = if name == "edit" {
                format!(r#""request":"edit","action":{action}"#)
            } else {
                format!(r#""request":"{name}""#)
            };
            assert!(read(format!("{{{own}}}").as_bytes()).is_ok(), "{name}");
            for member in [
                "path",
                "file",
                "root",
                "fd",
                "directory",
                "world",
                "actor",
                "action",
                "x",
            ] {
                if name == "edit" && member == "action" {
                    continue;
                }
                let line = format!(r#"{{{own},"{member}":"/etc/passwd"}}"#);
                let refused = read(line.as_bytes()).unwrap_err();
                assert_eq!(refused.code, "request.invalid", "{name} {member}");
                assert_eq!(refused.request, Some(name), "{name} {member}");
            }
        }
        // An action takes exactly its kind's members, so it cannot carry a
        // path either.
        let with_path = action.replace("\"kind\"", "\"path\":\"/etc/passwd\",\"kind\"");
        let refused =
            read(format!(r#"{{"request":"edit","action":{with_path}}}"#).as_bytes()).unwrap_err();
        assert_eq!(refused.code, "action.invalid");
    }

    #[test]
    fn every_request_and_code_is_documented_once() {
        let documented = include_str!("../../../docs/SANDBOX.md");
        for name in REQUESTS.iter().chain(&CODES) {
            assert_eq!(
                documented.matches(&format!("| `{name}` |")).count(),
                1,
                "{name} must be a row of docs/SANDBOX.md exactly once"
            );
        }
    }

    #[test]
    fn requests_are_one_object_with_exactly_their_members() {
        assert_eq!(read(br#"{"request":"status"}"#), Ok(Request::Status));
        assert_eq!(read(b"{\"request\":\"quit\"}\r"), Ok(Request::Quit));
        assert_eq!(read(br#" { "request" : "undo" } "#), Ok(Request::Undo));
        for (line, code) in [
            (&b""[..], "request.parse"),
            (b"[]", "request.invalid"),
            (b"{\"request\":\"status\"} // note", "request.parse"),
            (
                b"{\"request\":\"status\",\"request\":\"quit\"}",
                "request.parse",
            ),
            (b"{\"request\":1}", "request.invalid"),
            (b"{}", "request.invalid"),
            (b"{\"request\":\"\"}", "request.unknown"),
            (b"{\"request\":\"Status\"}", "request.unknown"),
            (b"{\"request\":\"accept\"}", "request.unknown"),
            (b"{\"request\":\"cancel\"}", "request.unknown"),
            (b"{\"request\":\"review\"}", "request.unknown"),
            (b"{\"request\":\"status\",\"action\":{}}", "request.invalid"),
            (b"{\"request\":\"edit\"}", "request.invalid"),
            (
                b"{\"request\":\"edit\",\"action\":{},\"x\":1}",
                "request.invalid",
            ),
            (b"{\"request\":\"edit\",\"action\":{}}", "action.invalid"),
            (
                b"{\"request\":\"edit\",\"action\":{\"kind\":\"accept\"}}",
                "action.invalid",
            ),
            (b"{\"request\":\"\xff\"}", "request.not_utf8"),
        ] {
            let refused = read(line).unwrap_err();
            assert_eq!(refused.code, code, "{}", String::from_utf8_lossy(line));
        }
    }
}
