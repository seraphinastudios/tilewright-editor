// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The read-only commands of the `tilewright-editor` binary. The binary
//! prints what [`run`] returns and exits with its code.
use crate::limits::{
    MAXIMUM_HIDDEN_LAYERS, MAXIMUM_LAYER_NAME_BYTES, MAXIMUM_MATCH_BYTES, MAXIMUM_OUTPUT_BYTES,
    MAXIMUM_RENDER_CLOCK, MAXIMUM_RENDER_SCALE,
};
use crate::node::{Map, Node, to_json, to_text};
use crate::world::{Observed, load_failure};
use crate::{catalog, lint, overview, stack, tile};
use std::ffi::OsString;
use std::path::Path;
use tilewright_editor_document::terminal_field;

/// Success. For `lint`: no finding is an error.
pub const EXIT_SUCCESS: u8 = 0;
/// `lint` only: at least one finding is an error.
pub const EXIT_FINDINGS: u8 = 1;
/// The arguments are not a command.
pub const EXIT_USAGE: u8 = 2;
/// The world does not load; its diagnostics are the output.
pub const EXIT_NOT_LOADED: u8 = 3;
/// The command was refused, with a stable code: it names a plane, a
/// region or a pixel the world does not have, its report or image would exceed its
/// budget, or `render` may not write where `--out` says.
pub const EXIT_REFUSED: u8 = 4;
/// `render` only: the image could not be written.
pub const EXIT_WRITE_FAILED: u8 = 5;

/// The read-only commands that only print, which [`run`] runs.
pub const COMMANDS: [&str; 5] = ["overview", "tile", "catalog", "lint", "stack"];

/// The command that also writes one image file; the binary runs it with
/// [`render_request`] and [`crate::render`].
pub const RENDER: &str = "render";

pub const USAGE: &str = "read-only commands (world text in their output is data, escaped):
  tilewright-editor overview [--json] ROOT
  tilewright-editor tile [--json] ROOT PLANE LAYER X Y
  tilewright-editor catalog [--json] [--match TEXT] ROOT
  tilewright-editor lint [--json] ROOT
  tilewright-editor render [--json] --out FILE [--region X Y W H] [--scale N]
                           [--hide-layers NAME[,NAME...]] [--rotation DEGREES]
                           [--clock MILLIS] ROOT
  tilewright-editor stack [--json] --pixel X Y [--region X Y W H] [--scale N]
                          [--hide-layers NAME[,NAME...]] [--rotation DEGREES]
                          [--clock MILLIS] ROOT
They exit 0 on success, 2 for a usage error, 3 when the world does not load
and 4 when refused (an unknown plane, region or pixel, a report or image past its
budget, or an --out render may not write); lint exits 1 when a finding is an
error, and render exits 5 when the image could not be written. render writes
only the new file FILE and refuses a FILE it can see is inside ROOT. See
docs/CLI.md.";

/// What a command prints and its exit code.
#[derive(Debug, Eq, PartialEq)]
pub struct Outcome {
    pub code: u8,
    pub stdout: String,
    pub stderr: String,
}

/// The parsed arguments of one command.
struct Request<'a> {
    json: bool,
    filter: Option<String>,
    positional: Vec<&'a OsString>,
}

fn usage(problem: &str) -> Outcome {
    Outcome {
        code: EXIT_USAGE,
        stdout: String::new(),
        stderr: format!("tilewright-editor: {}\n{USAGE}\n", terminal_field(problem)),
    }
}

/// Reads `--json` and, for `catalog`, `--match TEXT` anywhere, each at most
/// once; everything else is positional. Paths need not be UTF-8.
fn request<'a>(command: &str, arguments: &'a [OsString]) -> Result<Request<'a>, Outcome> {
    let mut request = Request {
        json: false,
        filter: None,
        positional: Vec::new(),
    };
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        match argument.to_str() {
            Some("--json") if !request.json => request.json = true,
            Some("--match") if command == "catalog" && request.filter.is_none() => {
                let text = rest
                    .next()
                    .and_then(|text| text.to_str())
                    .ok_or_else(|| usage("--match needs UTF-8 text"))?;
                if text.starts_with("--") {
                    return Err(usage("--match TEXT may not start with --"));
                }
                if text.len() > MAXIMUM_MATCH_BYTES {
                    return Err(usage(&format!(
                        "--match takes at most {MAXIMUM_MATCH_BYTES} bytes"
                    )));
                }
                request.filter = Some(text.to_owned());
            }
            Some(flag) if flag.starts_with("--") => {
                return Err(usage(&format!("unknown or repeated option {flag}")));
            }
            _ => request.positional.push(argument),
        }
    }
    Ok(request)
}

/// Runs read-only `command` with the arguments after it.
pub fn run(command: &str, arguments: &[OsString]) -> Outcome {
    if command == "stack" {
        return match stack_request(arguments) {
            Ok(request) => stack::run(&request),
            Err(outcome) => outcome,
        };
    }
    let request = match request(command, arguments) {
        Ok(request) => request,
        Err(outcome) => return outcome,
    };
    let expected = if command == "tile" { 5 } else { 1 };
    if !COMMANDS.contains(&command) {
        return usage(&format!("unknown command {command}"));
    }
    if request.positional.len() != expected {
        return usage(&format!("{command} takes {expected} argument(s)"));
    }
    let coordinates = if command == "tile" {
        match tile_arguments(&request.positional[1..]) {
            Ok(coordinates) => Some(coordinates),
            Err(problem) => return usage(&problem),
        }
    } else {
        None
    };
    let root = Path::new(request.positional[0]);
    let opened = if command == "lint" {
        Observed::open_for_lint(root)
    } else {
        Observed::open(root)
    };
    let observed = match opened {
        Ok(observed) => observed,
        Err(diagnostics) => return not_loaded(&diagnostics, request.json),
    };
    let (report, code) = match command {
        "overview" => (overview::report(&observed), EXIT_SUCCESS),
        "catalog" => (
            catalog::report(&observed, request.filter.as_deref()),
            EXIT_SUCCESS,
        ),
        "lint" => {
            let (report, errors) = lint::report(&observed);
            (report, if errors { EXIT_FINDINGS } else { EXIT_SUCCESS })
        }
        _ => {
            let (plane, layer, x, y) = coordinates.unwrap_or_default();
            match tile::report(&observed, &plane, layer, x, y) {
                Some(report) => (report, EXIT_SUCCESS),
                None => {
                    return refused(
                        "target.unknown",
                        "The world has no plane with that id.",
                        request.json,
                    );
                }
            }
        }
    };
    printed(&report, request.json, code)
}

/// The options `render` and `stack` share: which view, and how it is drawn.
#[derive(Default)]
struct ViewOptions {
    json: bool,
    region: Option<[i64; 4]>,
    scale: Option<u32>,
    hidden: Option<Vec<String>>,
    rotation: Option<u8>,
    clock: Option<u64>,
}

impl ViewOptions {
    /// Reads `flag` and its value from `rest` when it is one of these
    /// options, given for the first time; `false` for any other argument.
    fn read(
        &mut self,
        flag: Option<&str>,
        rest: &mut std::slice::Iter<'_, OsString>,
    ) -> Result<bool, Outcome> {
        match flag {
            Some("--json") if !self.json => self.json = true,
            Some("--region") if self.region.is_none() => {
                let mut values = [0_i64; 4];
                for value in &mut values {
                    *value = rest
                        .next()
                        .and_then(|text| text.to_str())
                        .and_then(|text| text.parse::<i64>().ok())
                        .ok_or_else(|| usage("--region takes four integers X Y W H"))?;
                }
                if values[2] < 1 || values[3] < 1 {
                    return Err(usage("--region W and H must be at least 1"));
                }
                self.region = Some(values);
            }
            Some("--scale") if self.scale.is_none() => {
                let value = rest
                    .next()
                    .and_then(|text| text.to_str())
                    .and_then(|text| text.parse::<u32>().ok())
                    .filter(|value| (1..=MAXIMUM_RENDER_SCALE).contains(value))
                    .ok_or_else(|| {
                        usage(&format!(
                            "--scale takes an integer from 1 to {MAXIMUM_RENDER_SCALE}"
                        ))
                    })?;
                self.scale = Some(value);
            }
            Some("--hide-layers") if self.hidden.is_none() => {
                let list = rest.next().and_then(|text| text.to_str()).ok_or_else(|| {
                    usage("--hide-layers takes render layer names NAME[,NAME...]")
                })?;
                if list.starts_with("--") {
                    return Err(usage("--hide-layers NAME may not start with --"));
                }
                self.hidden = Some(hidden_layers(list)?);
            }
            Some("--rotation") if self.rotation.is_none() => {
                self.rotation = Some(rotation_value(rest.next())?);
            }
            Some("--clock") if self.clock.is_none() => {
                self.clock = Some(clock_value(rest.next())?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Parses the arguments of `render`: `--json`, `--out FILE`,
/// `--region X Y W H`, `--scale N`, `--hide-layers NAME[,NAME...]`,
/// `--rotation DEGREES` (0, 90, 180 or 270, clockwise) and `--clock MILLIS`
/// (0 to [`MAXIMUM_RENDER_CLOCK`]) anywhere, each at most once, and the one
/// positional `ROOT`. `FILE` and `ROOT` need not be UTF-8; `FILE` may not
/// start with `--`.
///
/// # Errors
/// The usage error to print (exit 2).
pub fn render_request(arguments: &[OsString]) -> Result<crate::render::Request, Outcome> {
    let mut options = ViewOptions::default();
    let mut out: Option<OsString> = None;
    let mut positional = Vec::new();
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        if options.read(argument.to_str(), &mut rest)? {
            continue;
        }
        match argument.to_str() {
            Some("--out") if out.is_none() => {
                let file = rest.next().ok_or_else(|| usage("--out needs a FILE"))?;
                if file.as_encoded_bytes().starts_with(b"--") {
                    return Err(usage("--out FILE may not start with --"));
                }
                if file.is_empty() {
                    return Err(usage("--out FILE may not be empty"));
                }
                out = Some(file.clone());
            }
            Some(flag) if flag.starts_with("--") => {
                return Err(usage(&format!("unknown or repeated option {flag}")));
            }
            _ => positional.push(argument),
        }
    }
    let out = out.ok_or_else(|| usage("render needs --out FILE"))?;
    let [root] = positional[..] else {
        return Err(usage("render takes 1 argument(s)"));
    };
    Ok(crate::render::Request {
        root: root.clone(),
        out,
        region: options.region,
        scale: options.scale.unwrap_or(1),
        hidden: options.hidden.unwrap_or_default(),
        rotation: options.rotation.unwrap_or(0),
        clock: options.clock.unwrap_or(0),
        json: options.json,
    })
}

/// Parses the arguments of `stack`: `--pixel X Y`, needed, and `render`'s
/// options but `--out`, anywhere, each at most once, and the one
/// positional `ROOT`.
fn stack_request(arguments: &[OsString]) -> Result<stack::Request, Outcome> {
    let mut options = ViewOptions::default();
    let mut pixel: Option<[u32; 2]> = None;
    let mut positional = Vec::new();
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        if options.read(argument.to_str(), &mut rest)? {
            continue;
        }
        match argument.to_str() {
            Some("--pixel") if pixel.is_none() => {
                let mut values = [0_u32; 2];
                for value in &mut values {
                    *value = rest
                        .next()
                        .and_then(|text| text.to_str())
                        .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
                        .and_then(|text| text.parse::<u32>().ok())
                        .ok_or_else(|| {
                            usage("--pixel takes two integers X Y, from 0, right and down from the image's top left corner")
                        })?;
                }
                pixel = Some(values);
            }
            Some(flag) if flag.starts_with("--") => {
                return Err(usage(&format!("unknown or repeated option {flag}")));
            }
            _ => positional.push(argument),
        }
    }
    let pixel = pixel.ok_or_else(|| usage("stack needs --pixel X Y"))?;
    let [root] = positional[..] else {
        return Err(usage("stack takes 1 argument(s)"));
    };
    Ok(stack::Request {
        root: root.clone(),
        pixel,
        region: options.region,
        scale: options.scale.unwrap_or(1),
        hidden: options.hidden.unwrap_or_default(),
        rotation: options.rotation.unwrap_or(0),
        clock: options.clock.unwrap_or(0),
        json: options.json,
    })
}

/// `--rotation`'s value: 0, 90, 180 or 270 degrees, in quarter turns.
fn rotation_value(text: Option<&OsString>) -> Result<u8, Outcome> {
    match text.and_then(|text| text.to_str()) {
        Some("0") => Ok(0),
        Some("90") => Ok(1),
        Some("180") => Ok(2),
        Some("270") => Ok(3),
        _ => Err(usage(
            "--rotation takes 0, 90, 180 or 270 (degrees clockwise)",
        )),
    }
}

/// `--clock`'s value: decimal digits, 0 to [`MAXIMUM_RENDER_CLOCK`]
/// milliseconds.
fn clock_value(text: Option<&OsString>) -> Result<u64, Outcome> {
    text.and_then(|text| text.to_str())
        .filter(|text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|value| *value <= MAXIMUM_RENDER_CLOCK)
        .ok_or_else(|| {
            usage(&format!(
                "--clock takes milliseconds, an integer from 0 to {MAXIMUM_RENDER_CLOCK}"
            ))
        })
}

/// `--hide-layers`'s comma-separated list, read strictly: 1 to
/// [`MAXIMUM_HIDDEN_LAYERS`] distinct names, none empty or longer than
/// [`MAXIMUM_LAYER_NAME_BYTES`]. Whether each is a render layer of the
/// profile is checked once the world loads (exit 4).
fn hidden_layers(list: &str) -> Result<Vec<String>, Outcome> {
    let names: Vec<&str> = list.split(',').collect();
    if names.len() > MAXIMUM_HIDDEN_LAYERS {
        return Err(usage(&format!(
            "--hide-layers names at most {MAXIMUM_HIDDEN_LAYERS} layers"
        )));
    }
    let mut hidden: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        if name.is_empty() || name.len() > MAXIMUM_LAYER_NAME_BYTES {
            return Err(usage(&format!(
                "--hide-layers names must be 1 to {MAXIMUM_LAYER_NAME_BYTES} bytes, separated by single commas"
            )));
        }
        if hidden.iter().any(|seen| seen == name) {
            return Err(usage("--hide-layers names a layer twice"));
        }
        hidden.push(name.to_owned());
    }
    Ok(hidden)
}

/// `render` only: the image could not be written to `out` (exit 5).
/// `problem` is the operating system's reason; both print escaped, on
/// stderr only.
pub fn write_failed(out: &Path, problem: &str, json: bool) -> Outcome {
    write_failure(
        out,
        problem,
        "The image could not be written; this command left no file of its own.",
        "",
        json,
    )
}

/// [`write_failed`] for a write that failed after it made its file and did
/// not remove it, as World's create-only write never does on Windows: the
/// file, partly written, may be left at `out`.
pub fn write_failed_leaving_file(out: &Path, problem: &str, json: bool) -> Outcome {
    write_failure(
        out,
        problem,
        "The image could not be written; the file this command made may be left at the output path, partly written.",
        "; the file this command made may be left there, partly written",
        json,
    )
}

fn write_failure(
    out: &Path,
    problem: &str,
    message: &'static str,
    left: &'static str,
    json: bool,
) -> Outcome {
    let mut outcome = refused("output.write", message, json);
    outcome.code = EXIT_WRITE_FAILED;
    outcome.stderr = format!(
        "tilewright-editor: output.write: the image could not be written to {}: {}{left}\n",
        terminal_field(&out.to_string_lossy()),
        terminal_field(problem)
    );
    outcome
}

/// PLANE LAYER X Y of `tile`.
fn tile_arguments(arguments: &[&OsString]) -> Result<(String, i32, i64, i64), String> {
    let text = |index: usize| {
        arguments[index]
            .to_str()
            .ok_or_else(|| "tile coordinates must be UTF-8".to_owned())
    };
    let number = |index: usize, name: &str| {
        text(index)?
            .parse::<i64>()
            .map_err(|_| format!("{name} must be an integer"))
    };
    let layer =
        i32::try_from(number(1, "LAYER")?).map_err(|_| "LAYER must fit in 32 bits".to_owned())?;
    Ok((text(0)?.to_owned(), layer, number(2, "X")?, number(3, "Y")?))
}

/// A refusal: a stable code and a message, as a report with `--json`.
/// The message is this editor's text, never world text.
pub fn refused(code: &'static str, message: &str, json: bool) -> Outcome {
    let report = Map::new()
        .with("format", Node::Text("tilewright.editor-refusal/1".into()))
        .with("code", Node::Text(code.into()))
        .text("message", message);
    Outcome {
        code: EXIT_REFUSED,
        stdout: if json {
            to_json(&report)
        } else {
            String::new()
        },
        stderr: format!("tilewright-editor: {code}: {}\n", terminal_field(message)),
    }
}

/// The world does not load: its diagnostics are the output (exit 3).
pub(crate) fn not_loaded(diagnostics: &[tilewright_source::Diagnostic], json: bool) -> Outcome {
    let mut outcome = printed(&load_failure(diagnostics), json, EXIT_NOT_LOADED);
    outcome.stderr = format!(
        "tilewright-editor: the world does not load: {} problem(s)\n",
        diagnostics.len()
    );
    outcome
}

/// `report` printed in the requested form, refused past the output budget.
pub(crate) fn printed(report: &Map, json: bool, code: u8) -> Outcome {
    let stdout = if json {
        to_json(report)
    } else {
        to_text(report)
    };
    if stdout.len() > MAXIMUM_OUTPUT_BYTES {
        return refused(
            "output.budget",
            "The report exceeds the output budget.",
            json,
        );
    }
    Outcome {
        code,
        stdout,
        stderr: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{EXIT_REFUSED, EXIT_SUCCESS, printed};
    use crate::limits::{MAXIMUM_OUTPUT_BYTES, MAXIMUM_TEXT_CHARACTERS};
    use crate::node::{Map, Node};

    #[test]
    fn a_report_past_the_output_budget_is_refused_not_cut() {
        let rows = MAXIMUM_OUTPUT_BYTES / MAXIMUM_TEXT_CHARACTERS + 1;
        let text = "x".repeat(MAXIMUM_TEXT_CHARACTERS);
        let report = Map::new().with(
            "rows",
            Node::List((0..rows).map(|_| Node::Text(text.clone())).collect()),
        );
        for json in [false, true] {
            let outcome = printed(&report, json, EXIT_SUCCESS);
            assert_eq!(outcome.code, EXIT_REFUSED);
            assert!(outcome.stderr.contains("output.budget"));
            assert_eq!(outcome.stdout.contains("output.budget"), json);
            assert!(outcome.stdout.len() < 1024);
        }
    }
}
