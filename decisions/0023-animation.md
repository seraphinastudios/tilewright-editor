# ADR 0023: animation in the preview

Status: accepted, 2026-12-14 (sprite display E4). The owner chose the
frames, timing, phase and playback below on 2026-12-14; the coordinator's
defaults and the implementing agent's choices are marked as such.

12% of the sampled maps of an imported library have animated art. Before
this pull request the preview drew every object with one still image at
clock 0, and the desktop had no clock. This ADR adds a catalog member
that describes a prototype's animation, the clock that plays it in the
desktop, and a `clock` option for the read-only `render`. Nothing changes
in the World format. Renderer 0.10.0 (the shared renderer's animation
frames from sheets, per-frame timing and loop modes) does the drawing; the
editor pins it.

## Owner decisions, 2026-12-14

1. **Frames:** lists of separate resources, and frames cut from sheets or
   atlases.
2. **Timing:** per-frame durations, with the modes loop, ping-pong and once
   (holding the last frame), in the renderer's `Animation` itself.
3. **Phase:** each object is offset by a stable hash of its id, unless the
   entry sets `sync: true`.
4. **Playback:** the desktop plays by default; a View row has pause,
   single-step and scrub. CLI and MCP `render` take `clock` (milliseconds),
   0 by default.

Coordinator defaults (reversible): once ignores the phase and runs from
clock 0; a facing value may map to an animation as well as to a still; all
frames share the entry's pivot and scale; per-frame pivots and named clips
come later.

## Renderer 0.10.0

The editor pins every `tilewright-render-*` crate and `tilewright-scene`
at `=0.10.0`, and `tilewright-ui` and `tilewright-ui-render` at `=0.4.0`,
which pin the same renderer. 0.10.0 changed `Animation` to a list of
`AnimationFrame`s (a texture, an optional rectangle, a duration), a mode
and a phase. The editor built every object with `Animation::still`, which
0.10.0 keeps, so the pin itself draws every frame as before (the first
commit of this pull request, with no committed frame or golden changed).

## The member (implementing agent's form)

A catalog prototype entry may set `animation`, an optional member in both
formats, `tilewright.editor-preview/1` and `/2`, as the placement and
facing members are ([ADR 0004](0004-project-art-in-the-preview.md): every
format member is closed, so an older editor refuses it).

```jsonc
{"proto": "torch", "resource": "torch_1", "anchor": "standing",
 "animation": {"frames": ["torch_1", "torch_2",
                          {"resource": "torch_3", "millis": 200},
                          {"resource": "fx_sheet", "rect": [32, 0, 16, 32]}],
               "millis": 120, "mode": "loop", "sync": false}}
{"proto": "lantern", "resource": "lantern_still", "anchor": "standing",
 "animation": {"sheet": {"resource": "lantern_sheet", "frame_size": [16, 32],
                         "count": 4, "origin": [0, 0], "spacing": [0, 0]},
               "millis": 100, "mode": "ping_pong"}}
```

**Frame forms.** One list, `frames`, whose items are either a resource id
or `{resource, rect, millis}` with `rect` and `millis` optional, covers
every case the owner chose: separate images (ids), atlas frames (a
resource with a `rect`), and mixes of both. A shorthand, `sheet`, expands
to the same list for the common case of a regular grid: `count` frames of
`frame_size` from `origin`, `spacing` apart, row by row, as many columns
as fit across the resource (the renderer's `SpriteSheet` reads the frames
out). Exactly one of the two is given. The list is the model; the
shorthand only saves writing 4 to 256 rectangles by hand, which is where
mistakes in a hand-written atlas list come from. The alternative, only
explicit rectangles, would make every sheet verbose; only a sheet would
leave packed atlases out.

**Timing.** `millis` on the animation is the duration of each frame that
does not give its own. Every duration is 1 to 60,000 ms. A frame with no
duration lasts 0 ms, as the renderer counts it: an animation whose frames
all last 0 ms shows its first frame (a one-frame animation that cuts a
rectangle out of an atlas is how a still atlas frame is drawn), and one
with some timed and some untimed frames is refused (the renderer's own
check). `mode` is `loop` (the default), `ping_pong` or `once`; `once` needs
every frame to have a duration, since a hold that never starts is a
mistake.

**What is checked at load.** Each refusal names the prototype, and the
frame where there is one ("prototype torch: animation frames[2]: rect is
empty or does not lie inside its texture"):

- the member's shape, strictly, as above;
- the renderer's own `Animation::validate`, with the catalog's sizes:
  frame count, each rectangle inside its resource, the period bound, and
  0 ms frames among timed ones;
- what `validate` does not cover (render-world WORLD-VIEW.md): each frame
  size against the renderer's largest quad span at the entry's scale, as
  the entry's own art is ([ADR 0021](0021-sprite-display.md)); and, since
  the renderer moves art only by one offset per object, a `pivot` needs
  frames of one size (see Placement). The glow radius bound does not
  apply: the catalog gives no glow, so no catalog art is drawn with one;
- one animation's art, its distinct resources, must fit the art budget
  on its own (below).

**What `resource` is for.** The entry's `resource` stays required and is
its still: the palette and the Placing row show it, and terrain edits'
result ghosts draw it. Placed objects and terrain cells draw the
animation. An animated palette thumbnail is not offered here.

**Placement.** Every frame shares the entry's anchor, pivot, scale and
footprint. The default pivot is each frame's own bottom centre, which is
where the renderer puts every frame, so frames of different sizes need no
offset. A `pivot` is an offset the renderer applies to the whole object,
not per frame, so with one the frames must be one size; per-frame pivots
(for trimmed atlas frames) come later.

## Facings with animation (coordinator default; implementing agent's shape)

A value of a `facing` member's `resources` ([ADR 0022](0022-facings.md))
may be an animation object, in the member's form above, in place of a
resource id:

```jsonc
"facing": {"field": "facing", "order": ["n", "e", "s", "w"],
           "resources": {"n": "chair_n", "e": {"frames": ["chair_e1", "chair_e2"], "millis": 80}}}
```

That is the least shape that lets a turning object animate: no new member,
and the value-to-art rule of ADR 0022 is unchanged (a value has art when
it maps to a resource or an animation). The facing's own animation is
checked as the entry's is, its refusals naming the value ("prototype
chair: facing e animation frames[1]: ..."). The `catalog` report lists such
a value with `animation` in place of `resource`.

## Phase and sync (owner decision; implementing agent's hash)

An object's phase is the first eight bytes of the SHA-256 of its id,
little-endian, modulo the animation's period (`period_millis`: one pass for
loop and once, one turn for ping-pong). A placed object's id is its uid;
a terrain cell has none, so its key is its plane, spatial layer, grid and
tile. The same key gives the same phase on every run and every machine,
with no randomness. `sync: true` gives every object phase 0. `once` gives
phase 0 too (coordinator default): the renderer ignores the phase in that
mode and runs it from clock 0, so every such object starts together, and
scrubbing back to 0 replays it.

## Clock, playback and the redraw timer

- **View state.** `ViewSpec::clock_millis` is the view clock; nothing is
  written to the World, its catalog or any file, and every session starts
  at 0. The preview passes it to the renderer as
  `WorldView::clock_millis`, which chooses each object's frame. Picking
  uses the frame drawn at that clock: the pick mask is the scene's.
- **Retiming.** Frame choice moves nothing in the draw order (the renderer
  orders by tile and by each object's widest frame), so the prepared
  view's objects, picks, art and cell scene do not depend on the clock.
  Which quads the renderer keeps does: it drops a quad wholly outside the
  viewport, and a frame's size decides that. `PreparedPreview::retime`
  therefore compiles the World scene again at the new clock (setting the
  clock in place in the kept `WorldView`, with no copy of its objects)
  and sets the clock the ghosts are made at. Only when the drawn quads'
  identities, in draw order, differ from before does it drop the cell
  slots, worked out again on next use, and step `scene_epoch`. The
  desktop's terrain-edit preview keys its ghosts and marks on that epoch,
  and its planner (`transition_preview`) on neither the clock nor the
  epoch, so a frame change that culls nothing rebuilds nothing. Tests
  check that a retimed view equals one prepared at that clock, scene and
  cell slots, at every clock tried, with art at the viewport's edge.
- **The desktop rows (implementing agent's layout).** While the catalog
  has an animation that changes frame, three rows follow the View row (or
  the Layers rows, in a top-down world), in every mode: "Animation:
  playing, 1.25 s" (pause; paused, "Animation: paused at 1.25 s" plays),
  "Step to the next frame" (pause, and move to the earliest
  `next_change_after` of the animations the view draws), and "Scrub: 0.40
  s of 1.20 s (click along)" (pause, and set the clock to where the row
  was clicked, across the longest period of the catalog's animations, so
  every animation shows each of its frames somewhere along it). The
  sidebar's widgets are one control per row, so these are three rows, not
  one. They depend on the catalog, not the view, so panning never moves
  the rows below. There is no key: every free letter is taken. The status
  line says the clock.
- **Plays by default.** The desktop starts playing; the scripted
  demonstration starts paused at 0, so its evidence frames are
  reproducible.
- **The redraw timer.** While playing, each turn of the event loop asks
  the prepared view when it next looks different: the earliest
  `next_change_after` of its animations, or for an object with a pulsing
  glow the next millisecond, since a pulse changes continuously (the
  renderer's note on `next_change_after`; the editor sets no glow today).
  When that clock is due, but never sooner than 17 ms after the last
  redraw (about 60 a second), the view is retimed and presented. Paused,
  or with nothing that changes again (stills, `once` held on its last
  frame), there is no timed redraw at all, so a still view costs nothing.
  The schedule is a pure function of the clock
  (`tilewright_editor_preview::next_change` and `next_redraw`) with tests.
  A retime keeps a running stroke, a text draft or a portal step.

## The clock option

`render --clock MILLIS` and the MCP `render` tool's `clock` take an
integer from 0 to 2^53 − 1, the largest integer every JSON reader holds
exactly. The report gives `image.clock` only when it is not 0, so every
render without the option, or at 0, is byte-identical to before. `lint`
checks the view the desktop opens, at clock 0.

## Budgets (from measurement)

- **Frames per animation: 256**, a quarter of the renderer's 1,024. A
  256-frame `frames` list of objects is about 1,300 JSON values of the
  catalog's 262,144, so a catalog can hold many large animations.
- **Frames per view: the renderer's 262,144** (twice its quad budget). On
  this host (release build), compiling a view at that bound took 7.4 ms
  for 1,024 objects of 256 frames, 7.6 ms for 4,096 of 64 and 10.4 ms for
  16,384 of 16, against 2.4 ms for 16,384 stills; finding the next change
  across all of them took at most 0.42 ms. A retime is one such compile
  (7.6 to 11.4 ms, measured again), plus comparing the drawn quads'
  identities, which took 4 to 9 µs for the 4,171 quads the 16,384-object
  case keeps in its 1,280 × 800 viewport (linear in the quads, so about
  0.3 ms at the scene's 131,072). A retime that keeps the same quads costs
  only that, whatever overlay is on. One that changes them steps the
  epoch, and with an overlay that uses the cell slots (zone, height or
  stroke tints) also pays the slots' compile of the World and the cells
  together, 9.5 to 12.7 ms at the bound, and during a terrain stroke or
  hover the ghosts' compile too, a combined scene of the same size (not
  measured on its own; taken as the slots'): about 27 to 37 ms at the
  bound in all. Only that case can miss a 60 Hz frame, and only for views
  near the bound; the tinted copies of taken-away tiles are filtered from
  each new scene, with no compile, so they show the frame drawn. Frames
  are counted as objects are made, so a view past the bound, or past the
  renderer's 4,096 distinct textures across every frame (a sheet counting
  once), is refused as soon as it passes, in the editor's own words,
  naming what helps: fewer animated objects or frames (for frames), fewer
  different resources (for textures), a smaller catalog `view.bounds`, a
  smaller region, or a hidden render layer.
- **Durations: 1 to 60,000 ms per frame**, so a pass lasts at most 256
  minutes and a ping-pong turn (forward, then back through the 254 inner
  frames) at most 510; the scrub row spans at most that, far inside the
  renderer's bound of about 49.7 days.
- **Art.** Frames are catalog resources and count against the existing
  on-demand budget of loaded art, 64 MiB ([ADR 0021](0021-sprite-display.md)):
  a view loads every frame of every animation it draws, so a redraw never
  waits for art, and one animation whose distinct resources pass the
  budget on their own is refused at load. A frame whose art is broken
  draws its object with broken placeholder art, unanimated.

## Reports

- `catalog` lists `animation: {mode, sync, frames, period_millis}` only on
  an entry that sets one, and on a facing value mapped to one; every other
  report is byte-identical.
- `lint` warns `catalog.animation_frame_broken` (an animation's first
  frame whose art cannot be used, by prototype, facing value, frame and
  resource) and `catalog.animation_still` (several frames, none timed:
  only frame 0 shows). A malformed member is `catalog.invalid`, with the
  loader's message naming the prototype and the frame.

## Not decided here

Per-frame pivots or offsets, named clips or clips chosen by object state,
mirroring, stamps turning art, lighting, animated palette thumbnails and
inspector frame strips, a playback key, and any World or renderer change.
