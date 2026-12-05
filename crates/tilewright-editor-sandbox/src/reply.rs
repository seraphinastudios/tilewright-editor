// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Replies, written by hand: fixed ASCII keys, and every string, world
//! text among them, through the observe crate's JSON string escaping.
//! Every reply ends with the session's state.
use std::fmt::Write as _;
use tilewright_editor_document::revision_hex as hex;
use tilewright_editor_observe::node::json_string;
use tilewright_editor_ui::{AppliedStep, Session, SessionError, SessionPhase, StepOrigin};

/// Most bytes of a message taken into a reply, before escaping.
const MAXIMUM_MESSAGE_BYTES: usize = 4096;

/// Room kept in every reply for its fixed members and its state: a reply's
/// lists get what is left of the cap after it.
const RESERVED_BYTES: usize = 4096;

/// A reply being written: an open JSON object.
pub struct Reply {
    text: String,
}

/// The longest prefix of `text` of at most `maximum` bytes that ends on a
/// character boundary.
fn clip(text: &str, maximum: usize) -> &str {
    if text.len() <= maximum {
        return text;
    }
    let mut end = maximum;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn escaped(text: &str) -> String {
    let mut output = String::new();
    json_string(text, &mut output);
    output
}

const fn phase(phase: SessionPhase) -> &'static str {
    match phase {
        SessionPhase::Ready => "ready",
        SessionPhase::Retaining => "retaining",
        SessionPhase::Publishing => "publishing",
        SessionPhase::Blocked => "blocked",
    }
}

impl Reply {
    pub fn ok(request: &str) -> Self {
        let mut reply = Self {
            text: String::from("{\"ok\":true"),
        };
        reply.string("request", request);
        reply
    }

    /// A refusal with a stable `code`, the engine's code when the engine
    /// decided it (`engine`), `step` and a `message`, clipped. Every
    /// refusal has all four members. `step` named the proposal step a
    /// refusal concerned; with proposals gone it is always `null`, kept so
    /// the reply's members stay as they were.
    pub fn refused(request: Option<&str>, code: &str, engine: Option<&str>, message: &str) -> Self {
        let mut reply = Self {
            text: String::from("{\"ok\":false"),
        };
        reply.optional_string("request", request);
        reply.string("code", code);
        reply.optional_string("engine", engine);
        reply.key("step");
        reply.text.push_str("null");
        reply.string("message", clip(message, MAXIMUM_MESSAGE_BYTES));
        reply
    }

    /// A refusal the engine gave.
    pub fn engine_refused(request: &str, error: &SessionError) -> Self {
        let code = error.code().as_str();
        Self::refused(Some(request), code, Some(code), error.message())
    }

    fn key(&mut self, key: &str) {
        self.text.push(',');
        json_string(key, &mut self.text);
        self.text.push(':');
    }

    pub fn string(&mut self, key: &str, value: &str) {
        self.key(key);
        json_string(value, &mut self.text);
    }

    pub fn optional_string(&mut self, key: &str, value: Option<&str>) {
        if let Some(value) = value {
            self.string(key, value);
        } else {
            self.key(key);
            self.text.push_str("null");
        }
    }

    pub fn boolean(&mut self, key: &str, value: bool) {
        self.key(key);
        self.text.push_str(if value { "true" } else { "false" });
    }

    pub fn number(&mut self, key: &str, value: usize) {
        self.key(key);
        let _ = write!(self.text, "{value}");
    }

    /// The catalog's active view.
    pub fn view(&mut self, plane: &str, layer: i32, bounds: [i64; 4]) {
        self.key("view");
        self.text.push_str("{\"plane\":");
        json_string(plane, &mut self.text);
        let [x, y, width, height] = bounds;
        let _ = write!(
            self.text,
            ",\"layer\":{layer},\"bounds\":[{x},{y},{width},{height}]}}"
        );
    }

    /// The published change's notes and warnings, cut to what fits in
    /// `cap` bytes, with the count left out.
    pub fn warnings(&mut self, notes: &[String], cap: usize) {
        let mut remaining = cap.saturating_sub(self.text.len() + RESERVED_BYTES);
        let cut = self.list(
            "warnings",
            notes.iter().map(|line| escaped(line)),
            &mut remaining,
        );
        self.number("warnings_omitted", cut);
    }
    /// A JSON array of `items` (each already JSON), in order, until one
    /// does not fit in `remaining`; returns how many were left out.
    fn list(
        &mut self,
        key: &str,
        items: impl ExactSizeIterator<Item = String>,
        remaining: &mut usize,
    ) -> usize {
        self.key(key);
        self.text.push('[');
        let total = items.len();
        let mut kept = 0;
        for item in items {
            let cost = item.len() + 1;
            if cost > *remaining {
                break;
            }
            *remaining -= cost;
            if kept > 0 {
                self.text.push(',');
            }
            self.text.push_str(&item);
            kept += 1;
        }
        self.text.push(']');
        total - kept
    }

    /// The step a dispatch added, or `null` when it removed one (an Undo).
    pub fn applied(&mut self, step: Option<&AppliedStep<'_>>) {
        self.key("applied");
        let Some(step) = step else {
            self.text.push_str("null");
            return;
        };
        let _ = write!(
            self.text,
            "{{\"before\":\"{}\",\"after\":\"{}\"",
            hex(&step.before),
            hex(&step.after)
        );
        // A stamp's uids, in object order, as a list; otherwise the one
        // uid of a placement, or null.
        match step.origin.map(StepOrigin::placed_objects) {
            Some(uids) if !uids.is_empty() => {
                self.key("placed");
                self.text.push('[');
                for (index, uid) in uids.iter().enumerate() {
                    if index > 0 {
                        self.text.push(',');
                    }
                    json_string(uid, &mut self.text);
                }
                self.text.push(']');
            }
            _ => self.optional_string("placed", step.origin.and_then(|origin| origin.placed())),
        }
        self.text.push('}');
    }

    /// The reply, closed with the session's state.
    pub fn finish(mut self, session: &Session) -> String {
        let history = session.history();
        let (undo, redo) = history.depths();
        let _ = write!(
            self.text,
            ",\"state\":{{\"revision\":\"{}\",\"phase\":\"{}\",\"undo\":{undo},\"redo\":{redo}}}}}",
            hex(&history.document().revision()),
            phase(session.status().phase),
        );
        self.text
    }
}

#[cfg(test)]
mod tests {
    use super::{MAXIMUM_MESSAGE_BYTES, Reply, clip};

    #[test]
    fn messages_are_clipped_before_escaping() {
        let long = "\u{e9}".repeat(MAXIMUM_MESSAGE_BYTES);
        let reply = Reply::refused(None, "x.y", None, &long).text;
        let kept = reply.matches('\u{e9}').count();
        assert_eq!(kept, MAXIMUM_MESSAGE_BYTES / 2);
        assert!(reply.len() < MAXIMUM_MESSAGE_BYTES + 128, "{}", reply.len());
    }

    #[test]
    fn clips_end_on_a_character_boundary() {
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("abc", 2), "ab");
        assert_eq!(clip("a\u{e9}", 2), "a");
        assert_eq!(clip("\u{e9}", 0), "");
    }
}
