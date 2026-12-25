// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Moving one item of a source list to another place with its comments.
//!
//! World's own removal drops the comments between the item and the commas
//! beside it, a neighbour's among them. Here the lines above an item, and
//! what follows it on its own line, belong to it and go with it; what stands
//! between an item and its comma is that item's, also on later lines. What
//! follows the opening bracket on its line, and what stands below the last
//! item's line, belongs to the list and stays.
use tilewright_jsonc::Value;

/// The texts of one move, as a document `remove` and `insert` take them.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Texts {
    /// What joins the item's neighbours once it is out.
    pub separator: String,
    /// What surrounds it at its new place, neighbours' comments included.
    pub before: String,
    pub after: String,
}

/// The whitespace and comments that belong to one item.
struct Own<'s> {
    /// The lines above it, from the previous line's end.
    lead: &'s str,
    /// Between it and its comma.
    inner: &'s str,
    /// The rest of its line, behind the comma if it has one.
    trail: &'s str,
}

/// The texts that move item `from` of `items`, whose list has the text
/// `list` starting at `offset` of the source, to index `to` of the others.
/// `None` when there is no such item or place.
pub(super) fn texts(
    list: &str,
    offset: usize,
    items: &[Value],
    from: usize,
    to: usize,
) -> Option<Texts> {
    // Between the brackets, before each item and behind the last.
    let mut at = 1;
    let mut regions = Vec::with_capacity(items.len() + 1);
    for item in items {
        regions.push(list.get(at..item.span().start.checked_sub(offset)?)?);
        at = item.span().end.checked_sub(offset)?;
    }
    let after = list.get(at..list.len().checked_sub(1)?)?;
    let (head, mut lead) = at_line_end(regions.first()?);
    let mut own = Vec::with_capacity(items.len());
    for region in &regions[1..] {
        let comma = scan(region).comma?;
        let (trail, next) = at_line_end(&region[comma + 1..]);
        let inner = &region[..comma];
        own.push(Own { lead, inner, trail });
        lead = next;
    }
    let (trail, foot) = at_line_end(after);
    let inner = "";
    own.push(Own { lead, inner, trail });
    if from >= own.len() || to >= own.len() {
        return None;
    }
    let between = |previous: Option<usize>, next: Option<usize>| {
        let comma = if next.is_some() { "," } else { "" };
        let mut text = previous.map_or_else(
            || head.to_owned(),
            |item| format!("{}{comma}{}", own[item].inner, own[item].trail),
        );
        let rest = next.map_or(foot, |item| own[item].lead);
        if scan(&text).open && !(rest.starts_with('\n') || rest.starts_with("\r\n")) {
            text.push_str(if list.contains("\r\n") { "\r\n" } else { "\n" });
        }
        text + rest
    };
    // The items beside a place of the list without the moved one.
    let other = |place: usize| place + usize::from(place >= from);
    let beside = |place: usize| {
        (
            place.checked_sub(1).map(other),
            Some(other(place)).filter(|item| *item < own.len()),
        )
    };
    let (left, right) = beside(from);
    let (previous, next) = beside(to);
    Some(Texts {
        separator: between(left, right),
        before: between(previous, Some(from)),
        after: between(Some(from), next),
    })
}

/// What a text of whitespace, comments and at most one comma holds.
#[derive(Default)]
struct Scan {
    comma: Option<usize>,
    /// The first line end outside a block comment.
    line: Option<usize>,
    /// The end of the last comment that begins before that.
    comment: usize,
    /// Whether the text ends inside a line comment.
    open: bool,
}

fn scan(text: &str) -> Scan {
    let mut found = Scan::default();
    let mut at = 0;
    while let Some(byte) = text.as_bytes().get(at) {
        let rest = &text[at..];
        if rest.starts_with("//") {
            let end = rest.find('\n');
            found.open = end.is_none();
            // A carriage return before the line feed is of the line end.
            let line = &rest[..end.unwrap_or(rest.len())];
            at += line.strip_suffix('\r').unwrap_or(line).len();
        } else if let Some(block) = rest.strip_prefix("/*") {
            at += block.find("*/").map_or(rest.len(), |end| end + 4);
        } else {
            match byte {
                b',' => found.comma = Some(at),
                b'\r' | b'\n' if found.line.is_none() => found.line = Some(at),
                _ => {}
            }
            at += 1;
            continue;
        }
        if found.line.is_none() {
            found.comment = at;
        }
    }
    found
}

/// `text` split where its first line ends, or behind its last comment when
/// it stays on one line.
fn at_line_end(text: &str) -> (&str, &str) {
    let found = scan(text);
    text.split_at(found.line.unwrap_or(found.comment))
}
