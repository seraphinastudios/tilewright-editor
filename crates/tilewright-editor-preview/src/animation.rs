// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Animation in the preview (ADR 0023): a catalog prototype entry's
//! optional `animation` member, and a facing value's, read strictly; the
//! shared renderer's `Animation` built from it for one object, with the
//! object's phase; and the redraw schedule of a playing view.
//!
//! The renderer chooses each object's frame from the view clock, and says
//! when that choice next changes. The editor gives it the frames, the mode
//! and a phase, and never repeats its arithmetic.
use crate::{PreviewError, PreviewLimits, catalog::ResourceSpec, failure};
use std::collections::{BTreeMap, BTreeSet};
use tilewright_jsonc::Value;
use tilewright_render_world::{Animation, AnimationFrame, AnimationMode, TextureRef, WorldObject};
use tilewright_scene::{Digest256, ResourceId, SpriteSheet, TextureRect};

/// Most frames one catalog animation lists, whether as `frames` or from a
/// `sheet`: a quarter of the renderer's 1,024 (ADR 0023, budgets).
pub const MAXIMUM_ANIMATION_FRAMES: usize = 256;
/// Longest a catalog frame lasts, in milliseconds: one minute. One pass
/// through an animation therefore lasts at most 256 minutes, and one
/// ping-pong turn (forward, then back through the inner frames) at most
/// 510; both are far inside the renderer's bound of about 49.7 days, and
/// the desktop's scrub row spans at most 510 minutes.
pub const MAXIMUM_FRAME_MILLIS: u32 = 60_000;
/// The shortest time between two timed redraws of a playing view, in
/// milliseconds: at most about 60 redraws a second, however short the
/// frames.
pub const MINIMUM_REDRAW_MILLIS: u64 = 17;

/// One frame of a catalog animation: a catalog resource, or a rectangle
/// of one, shown for `millis` milliseconds (0: the frame has no duration).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CatalogFrame {
    pub resource: String,
    /// `[x, y, width, height]` in texels; `None` shows the whole resource.
    pub rect: Option<[u32; 4]>,
    pub millis: u32,
}

/// A catalog `animation` member (ADR 0023): its frames in order, how it
/// runs through them, and whether every object of it keeps one phase.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CatalogAnimation {
    pub frames: Vec<CatalogFrame>,
    pub mode: AnimationMode,
    /// `sync`: every object shows the same frame at the same clock. By
    /// default each object is offset by a stable hash of its id.
    pub sync: bool,
}

impl CatalogAnimation {
    /// The renderer's animation of these frames with `textures` for the
    /// catalog's resources and phase 0, or `None` when a frame's resource
    /// has no texture.
    pub(crate) fn with_textures(
        &self,
        textures: &BTreeMap<String, TextureRef>,
    ) -> Option<Animation> {
        let frames = self
            .frames
            .iter()
            .map(|frame| {
                let texture = *textures.get(&frame.resource)?;
                Some(AnimationFrame {
                    texture,
                    rect: frame.rect.map(rect),
                    millis: frame.millis,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Animation {
            frames,
            mode: self.mode,
            phase_millis: 0,
        })
    }
    /// How long the clock-to-frame mapping takes to repeat, as the
    /// renderer counts it (`Animation::period_millis`): `None` when the
    /// frame never changes (one frame, or frames that all last 0 ms).
    pub fn period_millis(&self) -> Option<u64> {
        let texture = TextureRef {
            id: ResourceId(1),
            revision: 1,
            digest: Digest256([1; 32]),
            width: 1,
            height: 1,
        };
        Animation {
            frames: self
                .frames
                .iter()
                .map(|frame| AnimationFrame::whole(texture, frame.millis))
                .collect(),
            mode: self.mode,
            phase_millis: 0,
        }
        .period_millis()
    }
    /// Whether the animation ever changes frame.
    pub fn moves(&self) -> bool {
        self.period_millis().is_some()
    }
    /// The distinct resources its frames show, in byte order.
    pub fn resources(&self) -> BTreeSet<&str> {
        self.frames
            .iter()
            .map(|frame| frame.resource.as_str())
            .collect()
    }
    /// The mode's catalog name: `loop`, `ping_pong` or `once`.
    pub const fn mode_name(&self) -> &'static str {
        match self.mode {
            AnimationMode::Loop => "loop",
            AnimationMode::PingPong => "ping_pong",
            AnimationMode::Once => "once",
        }
    }
    /// Each frame's drawn size, `(width, height)`: its rectangle's, or its
    /// resource's.
    pub(crate) fn sizes<'a>(
        &'a self,
        resources: &'a BTreeMap<String, ResourceSpec>,
    ) -> impl Iterator<Item = (u32, u32)> + 'a {
        self.frames.iter().filter_map(|frame| match frame.rect {
            Some([_, _, width, height]) => Some((width, height)),
            None => resources
                .get(&frame.resource)
                .map(|spec| (spec.width, spec.height)),
        })
    }
    /// The phase an object keyed by `key` (its id) is given: 0 with `sync`
    /// or in `once` mode (which the renderer runs from clock 0), else a
    /// stable hash of `key` modulo the period, so objects of one prototype
    /// do not move in step. No randomness: the same key always has the
    /// same phase.
    pub fn phase_for(&self, key: &[u8]) -> u32 {
        self.phase_in(key, self.period_millis())
    }
    /// [`Self::phase_for`] with the period already known.
    pub(crate) fn phase_in(&self, key: &[u8], period: Option<u64>) -> u32 {
        if self.sync || self.mode == AnimationMode::Once {
            return 0;
        }
        let Some(period) = period else {
            return 0;
        };
        let digest = crate::hash(key);
        let mut word = [0; 8];
        word.copy_from_slice(&digest[..8]);
        // The period is at most 256 frames of a minute, so the phase fits.
        u32::try_from(u64::from_le_bytes(word) % period).unwrap_or(0)
    }
}

/// A frame rectangle `[x, y, width, height]` as the renderer's.
const fn rect([x, y, width, height]: [u32; 4]) -> TextureRect {
    TextureRect {
        x,
        y,
        width,
        height,
    }
}

/// Reads an `animation` value strictly, each refusal starting with `what`
/// (the entry, such as `prototype torch: animation`) and naming the frame:
///
/// - `frames`, 1 to [`MAXIMUM_ANIMATION_FRAMES`] items, each a resource id
///   or `{"resource": id, "rect": [x, y, w, h], "millis": n}` with `rect`
///   and `millis` optional; or `sheet`,
///   `{"resource": id, "frame_size": [w, h], "count": n, "origin": [x, y],
///   "spacing": [x, y]}` with `origin` and `spacing` optional (0), whose
///   frames run row by row across the resource. Exactly one of the two.
/// - `millis`, optional: how long each frame without its own lasts.
/// - `mode`, optional: `loop` (the default), `ping_pong` or `once`.
/// - `sync`, optional: a boolean, false by default.
///
/// Every `millis` is 1 to [`MAXIMUM_FRAME_MILLIS`]. `once` needs every
/// frame to have one. The renderer's own `Animation::validate` then checks
/// the frames, so every view that draws them can.
pub(crate) fn read(
    value: &Value,
    what: &str,
    resources: &BTreeMap<String, ResourceSpec>,
    limits: PreviewLimits,
) -> Result<CatalogAnimation, PreviewError> {
    let reader = Reader { what, resources };
    let shape = "must be an object with frames or sheet, and optionally millis, mode and sync";
    let members = value.as_object().ok_or_else(|| reader.refuse(shape))?;
    if members
        .iter()
        .any(|member| !["frames", "sheet", "millis", "mode", "sync"].contains(&member.key.as_str()))
        || (value.get("frames").is_some() == value.get("sheet").is_some())
    {
        return Err(reader.refuse(shape));
    }
    let default = value
        .get("millis")
        .map(|value| reader.millis(value, "millis"))
        .transpose()?
        .unwrap_or(0);
    let mode = match value.get("mode").map(Value::as_str) {
        None | Some(Some("loop")) => AnimationMode::Loop,
        Some(Some("ping_pong")) => AnimationMode::PingPong,
        Some(Some("once")) => AnimationMode::Once,
        Some(_) => return Err(reader.refuse("mode must be loop, ping_pong or once")),
    };
    let sync = match value.get("sync") {
        None => false,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| reader.refuse("sync must be true or false"))?,
    };
    let frames = match (value.get("frames"), value.get("sheet")) {
        (Some(list), _) => reader.frames(list, default)?,
        (None, Some(sheet)) => reader.sheet(sheet, default)?,
        (None, None) => return Err(reader.refuse(shape)),
    };
    if mode == AnimationMode::Once
        && let Some(index) = frames.iter().position(|frame| frame.millis == 0)
    {
        return Err(reader.refuse(&format!(
            "mode once needs every frame to last at least 1 ms: frames[{index}] has no millis, and the animation gives none"
        )));
    }
    let animation = CatalogAnimation { frames, mode, sync };
    reader.check(&animation, limits)?;
    Ok(animation)
}

/// Reads one `animation` value: `what` starts every refusal.
struct Reader<'a> {
    what: &'a str,
    resources: &'a BTreeMap<String, ResourceSpec>,
}

impl Reader<'_> {
    fn refuse(&self, why: &str) -> PreviewError {
        failure(format!("{} {why}", self.what))
    }
    /// A frame duration: 1 to [`MAXIMUM_FRAME_MILLIS`].
    fn millis(&self, value: &Value, at: &str) -> Result<u32, PreviewError> {
        value
            .as_i64()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| (1..=MAXIMUM_FRAME_MILLIS).contains(v))
            .ok_or_else(|| {
                self.refuse(&format!(
                    "{at} must be an integer from 1 to {MAXIMUM_FRAME_MILLIS} milliseconds"
                ))
            })
    }
    /// A catalog resource id.
    fn resource(&self, value: Option<&Value>, at: &str) -> Result<String, PreviewError> {
        value
            .and_then(Value::as_str)
            .filter(|id| self.resources.contains_key(*id))
            .map(str::to_owned)
            .ok_or_else(|| self.refuse(&format!("{at} must name a catalog resource")))
    }
    /// The frames of a `frames` list, each lasting `default` unless it
    /// gives its own `millis`.
    fn frames(&self, list: &Value, default: u32) -> Result<Vec<CatalogFrame>, PreviewError> {
        let items = list
            .as_array()
            .filter(|items| (1..=MAXIMUM_ANIMATION_FRAMES).contains(&items.len()))
            .ok_or_else(|| {
                self.refuse(&format!(
                    "frames must list 1 to {MAXIMUM_ANIMATION_FRAMES} frames"
                ))
            })?;
        let mut frames = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let at = format!("frames[{index}]");
            if item.as_str().is_some() {
                frames.push(CatalogFrame {
                    resource: self.resource(Some(item), &at)?,
                    rect: None,
                    millis: default,
                });
                continue;
            }
            let shape = || {
                self.refuse(&format!(
                    "{at} must be a resource id or an object with resource, and optionally rect and millis"
                ))
            };
            let members = item.as_object().ok_or_else(shape)?;
            if members
                .iter()
                .any(|member| !["resource", "rect", "millis"].contains(&member.key.as_str()))
            {
                return Err(shape());
            }
            let rect = item
                .get("rect")
                .map(|value| {
                    integers::<4>(value)
                        .filter(|[_, _, width, height]| *width > 0 && *height > 0)
                        .ok_or_else(|| {
                            self.refuse(&format!(
                                "{at} rect must be [x, y, width, height], integers from 0, with width and height at least 1"
                            ))
                        })
                })
                .transpose()?;
            let millis = item
                .get("millis")
                .map(|value| self.millis(value, &format!("{at} millis")))
                .transpose()?
                .unwrap_or(default);
            frames.push(CatalogFrame {
                resource: self.resource(item.get("resource"), &format!("{at} resource"))?,
                rect,
                millis,
            });
        }
        Ok(frames)
    }
    /// The frames of a `sheet`: a regular grid of `frame_size` frames from
    /// `origin`, `spacing` texels apart, as many columns as fit across the
    /// resource, `count` frames row by row, each lasting `millis`.
    fn sheet(&self, sheet: &Value, millis: u32) -> Result<Vec<CatalogFrame>, PreviewError> {
        let shape = "sheet must be an object with resource, frame_size and count, and optionally origin and spacing";
        let members = sheet.as_object().ok_or_else(|| self.refuse(shape))?;
        let required = ["resource", "frame_size", "count"];
        if members.iter().any(|member| {
            !required.contains(&member.key.as_str())
                && !["origin", "spacing"].contains(&member.key.as_str())
        }) || required.iter().any(|key| sheet.get(key).is_none())
        {
            return Err(self.refuse(shape));
        }
        let resource = self.resource(sheet.get("resource"), "sheet resource")?;
        let pair = |key: &str, least: u32| -> Result<[u32; 2], PreviewError> {
            match sheet.get(key) {
                None => Ok([0, 0]),
                Some(value) => integers::<2>(value)
                    .filter(|pair| pair.iter().all(|side| *side >= least))
                    .ok_or_else(|| {
                        self.refuse(&format!("sheet {key} must be two integers from {least}"))
                    }),
            }
        };
        let frame_size = pair("frame_size", 1)?;
        let origin = pair("origin", 0)?;
        let spacing = pair("spacing", 0)?;
        let count = sheet
            .get("count")
            .and_then(Value::as_i64)
            .and_then(|count| u32::try_from(count).ok())
            .filter(|count| (1..=MAXIMUM_ANIMATION_FRAMES).contains(&(*count as usize)))
            .ok_or_else(|| {
                self.refuse(&format!(
                    "sheet count must be an integer from 1 to {MAXIMUM_ANIMATION_FRAMES}"
                ))
            })?;
        let (width, height) = self
            .resources
            .get(&resource)
            .map_or((0, 0), |spec| (spec.width, spec.height));
        // Columns that fit across: frames and the spacing between them.
        let columns = u64::from(width)
            .checked_sub(u64::from(origin[0]))
            .map_or(0, |room| {
                (room + u64::from(spacing[0])) / (u64::from(frame_size[0]) + u64::from(spacing[0]))
            });
        let columns = u32::try_from(columns).unwrap_or(u32::MAX);
        if columns == 0 {
            return Err(
                self.refuse("sheet frame_size and origin leave no frame across the resource")
            );
        }
        let grid = SpriteSheet {
            origin,
            frame_size,
            spacing,
            columns,
            rows: count.div_ceil(columns),
        };
        (0..count)
            .map(|index| {
                let rect = grid
                    .frame(index)
                    .filter(|rect| rect.fits(width, height))
                    .ok_or_else(|| {
                        self.refuse(&format!(
                            "sheet frame {index} does not lie inside its resource"
                        ))
                    })?;
                Ok(CatalogFrame {
                    resource: resource.clone(),
                    rect: Some([rect.x, rect.y, rect.width, rect.height]),
                    millis,
                })
            })
            .collect()
    }
    /// The renderer's own check (`Animation::validate`) with the catalog's
    /// sizes, and the art budget: every frame is loaded while a view draws
    /// the animation, so its art must fit the budget on its own.
    fn check(
        &self,
        animation: &CatalogAnimation,
        limits: PreviewLimits,
    ) -> Result<(), PreviewError> {
        // Only this animation's resources, with an identity that is always
        // valid, as the loader's is.
        let textures: BTreeMap<String, TextureRef> = animation
            .resources()
            .into_iter()
            .filter_map(|id| Some((id, self.resources.get(id)?)))
            .map(|(id, spec)| {
                (
                    id.to_owned(),
                    TextureRef {
                        id: ResourceId(1),
                        revision: 1,
                        digest: Digest256(spec.digest),
                        width: spec.width,
                        height: spec.height,
                    },
                )
            })
            .collect();
        animation
            .with_textures(&textures)
            .ok_or_else(|| self.refuse("frames must name catalog resources"))?
            .validate(limits.scene)
            .map_err(|error| self.refuse(&error.to_string()))?;
        let bytes: u64 = animation
            .resources()
            .iter()
            .filter_map(|id| self.resources.get(*id))
            .map(|spec| u64::from(spec.width) * u64::from(spec.height) * 4 + 12)
            .sum();
        let budget = u64::try_from(limits.maximum_total_resource_bytes).unwrap_or(u64::MAX);
        if bytes > budget {
            return Err(self.refuse(&format!(
                "art is {} KiB, over the {} KiB budget for loaded art",
                bytes.div_ceil(1 << 10),
                budget >> 10
            )));
        }
        Ok(())
    }
}

/// `N` integers from 0 to `u32::MAX`, as a JSON array.
fn integers<const N: usize>(value: &Value) -> Option<[u32; N]> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_i64().and_then(|v| u32::try_from(v).ok()))
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}

/// The first clock after `clock` at which a view of `objects` looks
/// different: the earliest frame change of their animations
/// (`Animation::next_change_after`) or, for an object with a pulsing glow,
/// the next millisecond, since a pulse changes continuously. `None` when
/// nothing ever changes again: every object still, or each animation held
/// on its last frame.
pub fn next_change<'a>(
    objects: impl IntoIterator<Item = &'a WorldObject>,
    clock: u64,
) -> Option<u64> {
    objects
        .into_iter()
        .filter_map(|object| {
            let pulse = object
                .glow
                .filter(|glow| glow.pulse_millis > 0)
                .and_then(|_| clock.checked_add(1));
            let frame = object.animation.next_change_after(clock);
            match (pulse, frame) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        })
        .min()
}

/// When a view should next be drawn again on a timer: never while paused
/// (`playing` false) or when nothing changes (`change`, from
/// [`next_change`], is `None`); else at the change, but no sooner than
/// [`MINIMUM_REDRAW_MILLIS`] after the clock it was last drawn at
/// (`drawn`), which caps the rate at about 60 redraws a second. A pure
/// function of the clock: the caller turns it into a wait.
pub fn next_redraw(change: Option<u64>, playing: bool, drawn: u64) -> Option<u64> {
    if !playing {
        return None;
    }
    let change = change?;
    Some(change.max(drawn.saturating_add(MINIMUM_REDRAW_MILLIS)))
}
