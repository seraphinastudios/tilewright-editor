# Offline editing prototype

The prototype targets World 0.3.0 and renderer 0.10.0. Release builds require
the exact published registry dependencies; local source candidates do not
establish released-consumer acceptance. The generic
editor opens ordinary World data and its strict `preview.jsonc` catalog. A
separate game-specific toolkit adapter imports a selected external map and
exports a checked subset of edits. The editor contains no game-specific
parser and never starts commands selected by project data.

This is a schematic editor demonstration, with original MIT geometric art.
It does not claim artwork, gameplay or visual parity with the external game,
which remains the active game content/runtime. Original map bytes, licensing
and import baseline belong to the external adapter workspace and are never
bundled here.

## Fresh checked session

`tools/provision-prototype.py` copies an explicitly supplied sample or imported
World into a **new absent** task directory, with distinct World, recovery and
evidence children. It refuses links and special input files, bounds the copy,
uses private 0700 directories and 0600 files, syncs creation, records directory
identities and kernel FD mount IDs/filesystem types, rejects volatile/unknown
backing (including tmpfs, ramfs and overlay), rechecks the retained identities
at launch and passes already-open directory descriptors to the child editor.
Source paths are data only. The executable is an explicit trusted operator
argument; it is never read from the project.

```sh
python3 tools/provision-prototype.py \
  --world crates/tilewright-editor-testkit/fixtures/prototype-neutral \
  --destination /absolute/private/task-session \
  --editor target/debug/tilewright-editor \
  --font-pack /absolute/prepared/font-pack
```

A Linux binary archive includes the same trusted helper and authored sample.
From the extracted archive, use Python 3 (standard library only):

```sh
python3 tools/provision-prototype.py --world samples/prototype-neutral \
  --destination /absolute/private/new-session --editor bin/tilewright-editor \
  --font-pack "$(pwd)/font-pack"
```

`--actor human:<name>` makes the person the actor of every change the
session saves (default `editor:prototype`) and is recorded in the
receipt. Without it the session, the receipt and the editor's arguments
are as before; only the standard streams and the session's directories
reach the editor. (`--proposal FILE`, which opened an agent's proposal, is
gone with the proposals, [ADR 0013](../decisions/0013-no-review-step.md);
the helper refuses it as an unknown option.)

`--palettes FILE` brings a person's [favourites](#favourites) into the
session and takes their changes back out; without it nothing about the
session changes.

For an agent, `tools/provision-sandbox.py` makes a sandbox with the same
copy rules under a fresh name each run and starts the headless runner in it
([agent sandboxes](SANDBOX.md)); this helper and its output are unchanged.
A sandbox has no person, so it never has favourites.

### Favourites

A person's favourites are short ordered lists of values the catalog already
grants: terrain values, catalog [scatter palettes](#scatter-palettes) and
[Place](#placing-objects) prototypes. They live in a file of the person's
own, wherever they keep it (for example under their configuration
directory); the editor never opens a path outside the session.

```json
{
  "format": "tilewright.editor-favourites/1",
  "terrain": [
    {"grid": "floor", "value": "sand"}
  ],
  "scatter": [
    "speckle"
  ],
  "objects": [
    "stone"
  ]
}
```

The file is strict JSON (no comments, no trailing commas, no duplicate
keys) of at most 64 KiB: an object with `format` exactly
`tilewright.editor-favourites/1` and the optional lists `terrain` (objects
with exactly `grid` and `value`), `scatter` and `objects` (strings), each
of at most 32 distinct entries, and no other member. A grid, value or
prototype is 1 to 128 bytes, a scatter palette name 1 to 64, none with a
control character. A file that breaks any of this is ignored as a whole:
the session starts without favourites, the editor prints
`favourites: file ignored: <reason>` and Terrain and Place mode say so in
their Favourites section, and nothing is written back. The reason names
only the rule broken, never what the file says.

`tools/provision-prototype.py --palettes FILE` checks the file before
anything is created (a regular file, not a link, at most 64 KiB, in a
directory that is not itself a link) and keeps that directory open for the
copy back. It copies the bytes as `favourites.json` into a private
`palettes/` child of the session (0700, the file 0600, synced), records in
the receipt only that a file was given and its size
(`"palettes": {"given": true, "bytes": …}`), and passes that directory to
the editor with `--palettes-fd`. The receipt carries no digest: a small
file of a catalog's values is easy to rebuild from its SHA-256 by trying
the lists the catalog allows, so a digest would not keep the lists private.
The editor checks the directory (this user's, mode exactly 0700, no access control list, a checked local file
system) when it opens it and again before every write, takes its lock, and
refuses a missing or linked `favourites.json` or one that is not 0600. The scripted demonstration makes
evidence frames, which favourites never reach, so the helper and the editor
refuse `--palettes` with `--demo-script` (and so with `--reference`).

In Terrain and Place mode a **Favourites** section comes first, before
the catalog's own lists: in Terrain mode after the brush rows; in Place
mode the brush rows (shown while Erase objects or a scatter is chosen)
come after the palette. Terrain mode shows the terrain
favourites, then the scatter favourites; Place mode the prototypes, which
the Place filter does not narrow. A favourite the catalog grants is the
catalog's own row of that value, with the same words, thumbnail, marking and
control: choosing it is choosing that value in the catalog's list, so what
the brush, Fill, Replace, a scatter stroke or a placement saves is byte
for byte the same, and nothing about favourites is recorded in the change
or the recovery records. A favourite this catalog does not
grant (the catalog changed, or another world) cannot be chosen: its row
reads "Remove <value> (not granted)" (just "Remove <value>" where the row
is narrow), and its one action removes it from the list, written back as
any other change. One click removes it, with no undo in the session, and
the copy back removes it from `FILE`, so from every world that uses that
file; star it again in a world that grants it. The file still loads, and the entry stays until removed.

Below them, "Star the chosen value" adds the mode's chosen value (the
chosen terrain or scatter palette, or the prototype Place puts down) at the
end of its list, and "Unstar the chosen value" removes it. "Move it up the
favourites" moves a starred value one place up. Each change is written as
a new file in the session's `palettes/` directory,
`favourites-0001.json`, `favourites-0002.json` and so on, with an exclusive
create that never replaces anything at that name, then the directory is
synced; only then is it the session's list, and the section says
"Saved: favourites-000N.json". A change that cannot be written (a name
already taken, more than 9,999 changes, a disk error) is refused with its
reason and changes nothing. `favourites.json` itself is never written.

When the editor ends, the helper copies the newest `favourites-NNNN.json`
back to `FILE`: after a normal quit, after the editor fails, and when the
helper gets SIGINT (a terminal's Ctrl-C), SIGTERM or SIGHUP while the
editor runs. It passes those signals on to the editor rather than ending
itself, waits for the editor to quit, then copies back. (SIGKILL of the
helper skips the copy back; the session's copy stays.) Every step goes
through the directory kept open at provisioning, never through the path
again. It replaces `FILE` only when:

- the saved file is a private (0600) regular file of this user, at most
  64 KiB, of the favourites format;
- `FILE` is still the file the session copied in: the same file (device and
  inode) with the same bytes, checked just before a stage is made;
- `FILE` is owned by this user and has the owner's write bit (a person can
  freeze their favourites with `chmod a-w`).

The bytes go to a new file beside `FILE` (exclusive create, with `FILE`'s
mode), synced; then `FILE` is read once more through the kept directory
and must still be the same file with the same bytes; then the new file is
renamed over it and the directory synced. This guards against `FILE` being
replaced, removed or edited at any time up to that last read. It does not
guard against a change in the instant between the last read and the
rename (two system calls): that change is overwritten.

Otherwise `FILE` is left alone and the helper's last line says where the
session's copy is, to copy by hand, with a fixed reason word and nothing
from `FILE`'s path or contents: `{"palettes": {"returned": false, "kept":
"<session>/palettes/favourites-000N.json", "reason": "target_changed"}}`.
The words are `no_change` and `same_bytes` (nothing to copy back, so no
`kept`), `saved_invalid`, `target_changed`, `not_writable`, `stage_exists`,
`permission` and `io_error`; anything unforeseen is `io_error`. When the
stage beside `FILE` could not be removed after such a refusal, the line
also has `"stage_left": true`: a file `.<name>.tilewright-<pid>` is left
beside `FILE`, safe to delete. A copy back that succeeded says
`{"palettes": {"returned": true, "from": "favourites-000N.json"}}`; if the
directory could not be synced after the rename, the line adds
`"synced": false` and a reason word: `FILE` holds the new lists, but a
crash soon after could bring back the old ones.
Without `--editor` (provision only) nothing is copied back.

The helper never adopts existing state, changes permissions
on owner directories or deletes failed sessions. Inspect and preserve them;
choose a different new session directory for a new attempt.

Editing is bounded to Linux local filesystems checked by World. Recovery must
have mode 0700, current ownership, accepted ACL/label policy and directory sync.
A failed check blocks editing; there is no unchecked-access flag. The recovery
root and exclusive lock remain retained for the session. Its exact inverse
records remain after successful edits and failed or uncertain publication.
Existing records are reported and refused for a new session; automatic crash
replay and persistent history are outside this prototype.

The released storage API cannot prove arbitrary user-supplied roots do not
alias or securely create a new independently rooted child. The provisioning
helper's fresh Linux directory identities are deployment evidence for this
bounded run. Descriptor retention prevents later pathname replacement from
redirecting an already-open root. The app does not offer arbitrary recovery
path selection as an equivalent guarantee. Same-UID hostile writers remain
outside this private-directory/advisory-lock model.

## Controls and saving

The native window presents the prepared scene through the shared wgpu/SDL3
adapter and remains open until the user closes it. A toolbar selects Select,
Move, Terrain, Place or Zone mode and exposes Clear, Undo, Redo and Delete.
Under a catalog that grants a [height range](#height-range), the sidebar's
"Sculpt heights  U" row (or U) selects [Sculpt mode](#sculpt-mode); the
toolbar is full at the minimum window width. Terrain mode
paints with the drag brush described below, or fills and replaces with a click; deletion and placement are described after it. The inspector shows
the selected object's identity, position and schema fields, or the selected
cell and explicit terrain choices. Only profile-authorized scalar fields are
editable; structured values remain read-only.

Click an editable field or position and type. Place the caret by clicking
(Shift-click extends), with the arrows (Shift extends), Home/End or
select-all; edit with Backspace/Delete or the clipboard. Enter, the "Apply"
button, or a press anywhere else applies the draft as one change, saved at
once; a press that applies a draft does nothing else. A draft that was not
edited is just closed by any of them (and a press elsewhere then does what
it does).
Escape or "Discard" restores the stored value. A draft whose change is
refused stays open with its refusal. Long focused input keeps its tail and caret visible.
Fields are single-line: typed, pasted or composed text containing a control
character, U+2028 LINE SEPARATOR or U+2029 PARAGRAPH SEPARATOR is rejected as a
whole and leaves the draft unchanged. A stored value that already contains them
opens unchanged and keeps them unless the user deletes or replaces them.
The inspector row and the field draft show each such stored character as one
marker on the same line: `⏎` for a line break (LF, CR, VT, FF, NEL, U+2028
and a CR LF pair, which editing treats as one character), `¶` for U+2029,
`→` for a tab and `⬚` for any other control character. A row below the field
counts them ("Contains 2 line breaks"). The marker is display only: the draft,
the clipboard, the comparison with the stored value and the applied
`SetField` value keep the real characters. The caret moves over a
marker as over one character, and Backspace or Delete beside it removes
exactly that stored character (both characters of a CR LF pair). A draft that
still contains one can be applied as it is. When a prepended or combining
character next to the stored break would otherwise join the marker, a
zero-width space is drawn between them; it is part of the marker and never
stored. A stored character that is itself one of the marker symbols (`⏎`, `¶`,
`→`, `⬚`) is ordinary text and looks the same as a marker. The count row
describes the stored value and counts only real stored breaks and controls; it
does not change while a draft is edited. Invisible format characters, such as
bidirectional controls and joiners, are not control characters and are not
marked.
Text focus consumes world shortcuts. The shared renderer shapes text using the
explicit Unicode font pack; missing-glyph diagnostics preserve the complete
original value and prevent a lossy visual replacement. Exact native input,
selection, bidirectional and composition behavior require the corresponding
interactive acceptance evidence.

Every edit is saved at once, as one transaction and one undo step, and
Undo and Redo are saved at once too: there is no review step, Accept or
Cancel, and Enter and Esc no longer accept or cancel anything
([ADR 0013](../decisions/0013-no-review-step.md)). Maps and content live in
a versioned copy, so a person reviews the difference afterwards, and Z
undoes the last change. A change whose World cannot be drawn at the
current view is refused before it is saved. After a saved change the
status line says "Changes saved.", then the change's first warning (or
else its first note) and "Z undoes it." ("Y redoes it." after an Undo),
or "Changes saved. Ready to edit." when the change has none; the details
below it list every note and warning of the change, for example that a
deleted object was still named. They stay through selections until the
next saved edit, Undo or Redo, and they never refuse anything. The terminal prints
the session state and each note after every action, and diagnostics; only
a session blocked by an uncertain publication keeps the change it tried to
publish, and the terminal then prints its bounded source diff. Saving,
the notes and the blocked state belong to the editing engine, not the
window; see [the engine guide](ENGINE.md).
Selection uses exact reference-renderer semantic masks for the matching frame;
terrain mode uses a separate opaque cell-reference scene. SDL logical pointer
positions convert to physical pixels once. Opaque panel hit regions consume
input before world picking. The world remains full-window behind the panels;
the editor does not translate or rasterize world geometry. Resize/camera/session changes
invalidate earlier masks.

### Picking within a stack

A click in Select or Move mode selects what is in front at the pixel, as it
always did. When more than one thing is drawn there, the top of the sidebar
lists all of it, front to back
([ADR 0024](../decisions/0024-stack-picking.md)): "Under the click: 1 of
4", then a row for each object and ground cell with its picture, its
prototype or terrain, and its tile, render layer and sub-layer. Art that
reaches the pixel from other tiles is listed; an object whose art is
transparent there is not, nor is anything on a hidden layer. Bare ground
alone shows no list.

- **Choose a row.** A click on it selects that object or cell. The
  selected row is marked.
- **Click again.** In Select mode, another click on the same spot selects
  the next one down, and after the last the front one again. "The same
  spot" is within 4 logical pixels, across and down, of the first of these
  clicks, where the same things are drawn. After choosing a row, a click on
  the spot goes on from that row. Move mode lists but never steps, since
  its next click may start a move, and a run begins with a click or a
  chosen row in Select mode. Moving the pointer away and back without a
  click changes nothing: the next click there still steps.
- **It starts at the front again** after a click on another spot, or when a
  pan, zoom, turn, edit, undo, layer toggle or animation frame has
  changed what is drawn there.
- **Long lists.** Two to six rows show, by the window's height; the mouse
  wheel over them scrolls the rest. At most 64 entries are listed, and the
  line below the rows says how many more there are.
- **Never stale.** A saved change, Undo, Redo and a layer toggle work the
  list out again; a view change, or a click in another mode, closes it.
  While an animation plays, the list stays as clicked until the next click.

**The outline.** The selected object has an amber outline with a dark edge
around the shape of its art, drawn over whatever covers it, so a covered
selection can be seen and followed. The art itself is unchanged and nothing
fades. Gaps in the art narrower than the outline, as between the bars of a
fence, stay clear. It shows in every mode, for a selected ground cell in
Select mode only. When a frame is too full to hold everything, the outline
is the first thing left out.

The CLI and MCP `stack` ([docs/CLI.md](CLI.md#stack),
[docs/MCP.md](MCP.md#tools)) answer the same question about a pixel of a
`render` image.

**Change the order.** In Select and Move mode the inspector of a selected
object says where it stands among the objects of its own render layer and
sub-layer on its tile, "Order: 2 of 3 from the top", and moves it:

| Row | Key | What it does |
|---|---|---|
| Order up | Page Up | in front of the next one |
| Order down | Page Down | behind the previous one |
| Order to top | Home | in front of all of them |
| Order to bottom | End | behind all of them |
| Edit sub-layer: N | | type another, -32768 to 32767, and Enter |

Each press is one saved change with one undo step. The object stays
selected and the list shows the new order. At the edge the row is disabled
and says what holds the object there, "Above it: sub-layer 3" or "Below it:
floor layer": a move never changes a layer or a sub-layer. Objects of a
higher sub-layer are drawn in front, and the render layer comes before
both; it is not edited here. The catalog's `editing.objects` must grant the
prototype, as for Delete; otherwise the place and the sub-layer are shown
only. In Select mode, moves an object alone could never make are left out. In
Move mode the rows stand under Move left, right, up and down and are the same
on every tile, so those four stay under a pointer that presses them again and
again; the list of what is under the click keeps its room there for the same
reason, until the next click on the map or until the view pans, zooms or
turns. In every mode, a press at the same place as the last one that meets
another row, because that press or a key has moved the rows, does nothing when
it would save, or open or close a text draft, and the status line says so.
Look, then press again after a moment, or move the pointer. The keys work in
every mode, except while text is typed or a road is drawn. An object of
several tiles is ordered on its head tile. Two objects whose footprints
differ, or of which one lies flat on the ground, may change places or
sub-layer without the picture changing
([ADR 0024](../decisions/0024-stack-picking.md#known-limit)).

What only a person can check, in a real window: click a pile, step through
it by clicking without moving the mouse, choose a row, and see that the
outline reads on light and dark ground and over the cover.

### Shared text field

Every text draft uses the shared text field of `tilewright-ui` 0.4.0, drawn
by `tilewright-ui-render` with the editor's own text system and font pack. It
is the editor's only text field: the editor's own field, which it replaced,
has been removed. Neither the provision receipt nor the frame records name a
text field (the `"string_field"` and `"editor_text_field"` members of earlier
releases are gone; both were optional members of the same
`tilewright.prototype-provision/1` and `tilewright.prototype-frame/1`
formats), and the editor prints no `string field:` line at start.

The flags that chose between the two fields, `--editor-text-field` (the
opt-out) and `--shared-string-field` (the opt-in from before the shared field
was the default), are still accepted so that scripts that pass them keep
working, and do nothing. Given either or both, the helper says so once on
stderr (its stdout carries its JSON lines) and does not pass them on; the
editor, given one directly, ignores it.

The drafts that change hands are the inspector's field drafts of every type
(string, boolean, integer, number and reference); a zone's display
name ("Edit display name") and a new zone's id and name ("New zone under X",
"New top-level zone"), see [Managing zones](#managing-zones); the filter at the
top of the sidebar in Place mode, see [Placing objects](#placing-objects); the
coordinates draft ("Edit position (x,y)"); "New anchor at (x, y)", see
[Anchors](#anchors); and "Type a location", see [Portals](#portals). A shared
draft keeps the same refusals and messages, stored line breaks as the same
markers (now drawn by the shared field), the same keys, clipboard and input
method events, and Enter, "Apply" or a press elsewhere hands the engine the
same action with the shared field's committed text, saved at once: `SetField` for an inspector field, `RenameZone` or
`CreateZone` for a zone draft, `Move` for coordinates, `CreateAnchor` for an
anchor id and `SetPortal` for a typed location. An inspector field keeps its
type's own parsing and refusals ("Enter true or false" for a boolean, which
takes exactly `true` or `false`; "Enter an integer" and "Integer is outside
schema range"; "Enter a finite number" and "Number is non-finite or outside
schema range"; "Reference does not name an authoritative definition"; and the
string's length and choices), its 4,096-byte limit refused in the editor's own
words, its hint ("Ctrl+A selects / Enter applies") and the rows below it (the
type and range, or "Optional: enter a value to add", and the choices), and the
same road fence and pause. A zone draft keeps its own byte
limit (1,024 bytes for a display name, 1,153 for a new zone's id, space and
name), refused in the editor's own words, its own hint ("Name of meadow; empty
= none", "New zone under meadow: id, name"), the checks when it is applied (an empty
name is no name; the id's syntax, a used id and the 256-character name, each
with its message; text the font pack cannot draw) and the same road fence and
pause: no zone draft opens while a road is drawn or editing is paused. The
coordinates, a new anchor's id and a typed location keep theirs too: their byte
limits (4,096 bytes for coordinates, 128 for an anchor id, 191 for a location)
refused in the same words; their hints ("Ctrl+A selects / Enter applies", "New
anchor id at (2, 3); Enter applies", "Portal of gate_west: [plane] layer x y");
their checks when applied, each with its message (`x,y` and whole numbers; the
id's syntax and an id the plane uses; three or four values, the plane, a 32-bit
layer, x and y within World's range, and a target where the portal already
leads; text the font pack cannot draw); opening one ends an open portal step;
and the same road fence and pause: none opens while a road is drawn or editing
is paused, and an open one is not applied while paused. The shared filter
keeps the filter's own rules: the 64-byte limit with the same refusal, every
key is text while it is focused (N and O type, they do not act), `/` or a click
focuses it, Enter or a click elsewhere releases it and keeps the text, Esc
clears and releases it, a composition is dropped on release, and it is never
applied and never makes a change. Each committed edit filters the palette and
pulls the sidebar's scroll back as before. It cannot be focused while a road is
drawn (a road is only drawn in Terrain mode), and while editing is paused it is
focused, edited, released and cleared as before. The arrows step the caret with
the shared field's own `step_caret`, which steps over a marker's zero-width
space in one press and counts two caret stops at the same place as one, so
every press moves the caret, including two caret stops at the same place at a
change of direction, U+0600 before a stored break, some emoji sequences beside
right-to-left text or breaks, and a value of breaks only. Its text is the
editor's text size (18 px).

The field is laid out with the editor's field row values
(`workspace_render`'s `FIELD_ROW_HEIGHT`, `text_size`, `TEXT_INSET`,
`FIELD_SCROLL_MARGIN` and colours): a 30 px row in the active row colour, its
text at the editor's text origin, size and colour, its selection, caret and
preedit underline in the field accent, and long text scrolling once the caret
comes within the scroll margin of the row's end. The caret and the underline
are drawn over the text. It has no button of its own: the shared field's
Apply control is switched off, its text area takes the row's whole width, and
Enter, the editor's own "Apply" control or a press elsewhere applies.

The shared field is composed into the editor's frame under the editor's own
scene limits, quads and raster samples both. The field is compiled first
and the editor fits its own frame to leave room for the field's quads and
its raster samples (`tilewright-ui-render`'s `quad_count` and
`raster_sample_count`), so near the budget the preview gives way. The composed frame is then
checked against the editor's whole limits as a backstop. If the frame cannot
be drawn (no room even for the editor's share, or a structural refusal from
the shared renderer), editing pauses with the draft kept. Esc discards the
draft (or clears and releases the filter); a zoom or a pan then ends the
pause (if the cause is the frame budget, zooming in avoids
it next time).

What only a person can check, in a real window. Select a marker and click its
`label` row; then repeat 1, 2, 6, 9 and 12 in a zone draft (N, choose
meadow, "Edit display name"; and "New zone under meadow"), 1, 2, 3, 6
and 11 in the palette filter (P, then `/`), with step 14, 2, 6, 9 and 11
in the coordinates, a new anchor's id and a typed location, with step 15,
and 2, 6, 9, 11 and 12 in the inspector's typed fields, with step 16.

1. **Looks.** The row is 30 px high with a blue fill; the hint and the
   Apply and Discard buttons sit directly below it, and the text starts
   at the same inset as the other rows' text. The caret is a thin blue
   line drawn over the glyphs. There is no button of the field's own: the
   text runs the width of the row. Every row below stays reachable, in a
   720×480 window too (scroll the sidebar with the mouse wheel).
2. **Typing and paste.** Type, paste a short text and a long one. Pasting two
   lines is refused with "Input exceeds byte budget or contains control
   characters or line breaks" and leaves the field as it was.
3. **Long value.** Type past the box's width: the caret and the newest
   letters stay visible. Press Home, then hold Right: the text scrolls along.
4. **Line breaks.** Use a value that has them (for example `Trail⏎mar⏎ker¶`).
   The markers show; Left and Right cross each marker, and every press moves
   the caret; Backspace after a marker removes exactly one
   break; a click on the left or right half of a marker puts the caret on
   that side.
5. **Copy across a break.** Select across a marker, copy, and paste into a
   plain text editor: you get a real line break, not `⏎`.
6. **Input method** (Japanese or Chinese). While composing there is an
   underline and the candidate window sits next to the caret, also when the
   text is long and scrolled. Commit inserts the text once; Esc cancels the
   composition without closing the field; Enter while composing does not
   apply.
7. **Dead keys.** `´` then `e` gives `é` once.
8. **Right-to-left.** Hebrew or Arabic with digits: Left, Right, Home, End,
   Shift with the arrows, clicks and Shift-clicks. Some back-and-forth in
   mixed text is known.
9. **Apply.** Enter and Apply each save the same change at once, and a
   press anywhere outside the field and its buttons applies an edited
   draft too, and does nothing else (a draft that was not edited just
   closes). A click at the right
   end of the field places the caret; it does not apply. Then Undo: the
   label returns exactly. A draft whose change is refused (a used anchor
   id, say) stays open with its refusal. In the other drafts Undo
   brings back what they changed: the marker's position after the
   coordinates, the anchor list without the new anchor after an anchor id,
   and the portal's earlier target (the Portal line in the inspector) after
   a typed location.
10. **Unsupported text.** Paste a character the font pack lacks: the hint
    says "Unsupported text; cannot apply", and Enter and Apply refuse with
    the same reason.
11. **Scaling.** At 125 % or 150 % display scaling the caret, clicks and the
    candidate window line up with the text.
12. **Esc.** Esc (or Discard) discards the draft and restores the stored
    value. The inspector's numbers, booleans and
    references use the shared field too; the sample grants only `label`, so
    try them in a copy (step 16).
13. **Zone drafts.** "Edit display name" shows the name with "Name of
    meadow; empty = none" below; clearing it and pressing Enter saves it,
    and the status line gives its note, "Removes the display name 'Quiet meadow' of zone meadow; it shows no
    display name.". In "New zone
    under meadow", `Bridge` and Enter keep the draft open with the id
    message; `meadow.bridge Old bridge` saves, noted "Creates zone meadow.bridge
    under meadow, named 'Old bridge'.".
14. **Palette filter.** In Place mode press `/` and type `a`: the palette
    narrows as you type, and in a 720×480 window scrolled down it scrolls
    back so the rows that match stay shown. N and O type letters. Enter
    keeps `Filter: a` and releases the field; a click on a palette row
    chooses it and releases the field too. `/` again, then Esc: the filter
    is empty and the whole palette is back. Start a composition and click a
    row: the composed text is dropped. Paste more than 64 bytes: refused
    with the same message, and the filter is as it was. In steps 1 and 6
    the filter has no Apply or Discard: check that only its hint, "Enter
    keeps the filter / Esc clears it", sits below the row, and that Enter
    while composing does not release the field.
15. **Coordinates, anchor ids and locations.** Select marker_1 and press
    "Edit position (x,y)": the draft shows its position (`3,2`) with
    "Ctrl+A selects / Enter applies" below; `4,x` and Enter keep the draft
    open with "Invalid y coordinate", `4,4` saves the move. Press K, click
    a tile and "New anchor at (x, y)": `Camp` and Enter keep the draft open
    with the id message, `camp` saves, noted "Creates anchor camp on layer 0
    at …". Select gate_west, press "Type a location": the hint is "Portal of
    gate_west: [plane] layer x y"; `1 1` keeps the draft open with "Type
    three or four values: layer x y, or plane layer x y", `main 0, 5, 5`
    saves, noted "gate_west now leads to main, layer 0, (5, 5)". With "Target a
    tile in view" open, "Type a location" ends the pick step and its prompt.
16. **Typed fields, in a copy.** Copy
    `crates/tilewright-editor-testkit/fixtures/prototype-neutral` to a
    directory of your own. In the copy's `profile/schema/object.jsonc`, add
    these lines right after `"fields": {`:

    ```jsonc
    "flag": {"type": "boolean"},
    "count": {"type": "integer", "min": -2, "max": 7},
    "weight": {"type": "number", "min": -1, "max": 2},
    "kind": {"type": "reference", "target": "proto"},
    ```

    and in the copy's `preview.jsonc`, add these lines right after
    `"fields": [` under `"editing"`:

    ```jsonc
    {"uid": "marker_1", "field": "flag"},
    {"uid": "marker_1", "field": "count"},
    {"uid": "marker_1", "field": "weight"},
    {"uid": "marker_1", "field": "kind"},
    ```

    Provision the copy with `tools/provision-prototype.py --world <copy>`
    as above and select marker_1. The inspector shows
    "flag = <absent>", "count = <absent>", "weight = <absent>" and "kind =
    <absent>", each with "Optional: enter a value to add" below, "Choices:
    true, false" under flag and "Choices: bush, crate, gate, grass,..."
    under kind. Each row opens an empty draft with "Ctrl+A selects / Enter
    applies" below. `yes` and Enter keep the flag draft open with "Enter
    true or false"; select all (Ctrl+A) and type `true`, and Enter saves
    the added `"flag": true`. In the same way, in count `8` gives "Integer
    is outside schema range" and `-2` saves; in weight `inf` gives
    "Number is non-finite or outside schema range" and `1.5` saves; in
    kind `unknown` gives "Reference does not name an authoritative
    definition" and `stone` saves. Then the rows read
    "flag = true", "count = -2" with "Integer (-2 to 7)" below, "weight =
    1.5" with "Number (-1 to 2)" and "kind = stone" with "Reference:
    proto". Then Undo (Z) four times: all four are
    absent again, and the session's chunk file
    (`<session>/world/planes/main/layers/0/0_0.jsonc`; your copy itself is
    never written) is as it was.

### Terrain palette

Terrain mode's sidebar lists, under "Terrain palette", one row per value
the catalog's `editing.terrain` grants, grid by grid and value by value,
each with its prototype's thumbnail. A row names the World format's
terrain the value is in (the terrain transitions of the World format's
FORMAT.md, section 13), by the terrain's own id: a brush that paints a terrain
writes the terrain's first prototype, and the preview draws the edges and
variants around it. So on the profile's terrain layer a row reads, in full:

- "floor / grass" when the value is the first prototype of a terrain with
  the same id, as for both rows of the neutral sample;
- "floor / lawn (grass)" when the terrain's id differs from the value;
- "floor / lawn variant: grass_tall" when the value is another prototype
  of the terrain: a variant, which counts as that terrain where it is
  painted;
- "floor / stone (no terrain)" when the value is in no terrain.

On a grid that is not the terrain layer, or in a world whose profile has no
transitions, a row names the grid and the value, as before. Choosing a row
chooses exactly its granted value: what the brush, Fill and Replace write
is unchanged, and the rows are in the same order as before.
A row too wide for the sidebar keeps the value it writes, which tells two
rows apart: it drops the grid first ("lawn variant: grass_tall"), then the
words ("lawn: grass_tall"), then shortens a terrain id of more than 16
characters to its first 8 and last 6 around "...", and only then cuts the
value in its middle, keeping its head and tail, as zone rows do. The
`catalog` report names the same terrains ([CLI.md](CLI.md)).

#### Erasing ground

A grid's `editing.terrain` entry may also grant erasing, writing no terrain
into its cells, with an optional `erase` flag
([ADR 0014](../decisions/0014-erase.md)):

```json
"terrain": [{"grid": "floor", "values": ["grass", "sand"], "erase": true}]
```

`erase` is `true` or `false`; absent, it is `false` and the catalog loads
and behaves exactly as before. `values` stays a non-empty list of granted
values; erasing is not listed there. The member is the same in catalog
formats 1 and 2, and an editor from before it refuses a catalog that has
it. With the flag, the engine's brush stroke, fill, replace and road erase
when their `proto` is `null` ([ENGINE.md, Erase](ENGINE.md#erase)); the
sandbox runner and the MCP editing server take that form too.

In Terrain mode the palette ends each such grid's values with an Empty
row, as the zone palette ends with Default: "floor / Empty", or "edge /
Clear override" on a grid that transitions draw into, where every stored
value is a hand-placed tile, so erasing one lets the transition's own tile
show again. A grid without the flag has no such row. Choosing the row
chooses the empty value in place of a terrain value or scatter palette
(choosing one of those ends it): the brush, Fill, Replace and Road then
write `null` on that grid, through the same previews, and only cells that
hold a value change. The status lines say so: "Erasing 9 cells, 9 to
change; release to apply." while a stroke is held ("Clearing overrides on
9 cells" on such a grid), "Fill from (1, 1) erasing: 24 cells to change;
click to apply." while hovering, and "Road erasing: 2 points, ..." for a
road; the frame evidence's `fill_preview` and `road` members give
`"proto": null`. After the saved change the engine's notes show as every
note does, first on the status line and all of them in the details: how
many erased tiles of the terrain layer still hold a hand-placed tile on a
grid transitions draw into, and how many map chunks the erase deleted.
The Empty row cannot be starred as a favourite: while it is chosen the
star row reads "Star: erasing is chosen", laid out disabled.

#### Matching by terrain

A brush stroke, Fill or Replace matches raw values: repainting grass over
a hand-placed `grass_tall` variant overwrites it, and a Fill of a grass
field stops at its variants. The engine's `by_terrain` member matches the
terrain instead ([ENGINE.md, By terrain](ENGINE.md#by-terrain),
[ADR 0016](../decisions/0016-by-terrain.md)), on the profile's terrain
layer only: a stroke of a terrain's first prototype leaves out the cells
already of that terrain, so their variants survive, while a variant row
still places its variant; a Fill or Replace from a cell of a terrain
covers every cell of that terrain, variants included, and keeps the
variants of the terrain it paints, so filling grass over grass changes
nothing. Cells and start cells
whose value is in no terrain are matched by their raw value, as before.
The sandbox runner and the MCP editing server take the member, for
example `{"kind": "fill_terrain", "plane": "main", "layer": 0, "grid":
"floor", "x": 0, "y": 0, "proto": "sand", "contiguous": true,
"by_terrain": true}` with its `expected`; there it is opt-in.

In Terrain mode it is on by default, like Keep walkable. While the chosen
terrain value or Empty row is of the profile's terrain layer, the sidebar
shows "Match by terrain: on  G" after the rule rows; the row or **G**
turns it off ("Match by terrain: off  G") and on again, and it is kept
across modes. While it is on, every brush stroke, Fill, Replace and Road
on the terrain layer records `"by_terrain": true` (the frame evidence's
`fill_preview` and `road` members say `"by_terrain": true` too), and the
stroke, fill and road previews show what that changes, because they ask
the same engine planner; a hovered Fill or Replace preview follows the
toggle at once. So that the default is seen, the status lines add "by
terrain" after what they write while it applies: "Painting 9 cells with
sand by terrain, 9 to change; release to apply.", "Fill from (1, 1) with
sand by terrain: 24 cells to change; click to apply.", "Road of sand by
terrain: 2 points, ..." and "Erasing 9 cells by terrain, ..."; while it is
off, or where it does not apply, they read as without it. A variant row still places its variant: the member
changes nothing for a variant. An Empty row with it erases a Fill's or
Replace's whole terrain region, variants included. A road that scatters
a palette never matches by terrain. On another grid, with a scatter
palette or nothing chosen, and in a world whose profile has no
transitions, the row is not shown and nothing records the member. G is
refused then, saying why: without transitions "Match by terrain needs
terrain transitions in the World profile (transitions): without them
there is no terrain to match."; otherwise it names the terrain layer, as
"Match by terrain applies only on the terrain layer, grid floor: choose a
terrain value or Empty row of floor first." Outside Terrain mode G does
nothing.

### Terrain drag brush

In Terrain mode, choose an explicit palette value, then press on a cell and
drag. One press-move-release gesture is one brush stroke. The press selects
its cell through the ordinary exact cell mask; selection then prepares an
identical frame, and the stroke keeps that frame's exact cell mask for its
samples, so each pointer sample costs no extra render.
The brush stamps its footprint at every sample and along the straight cell
line from the previous sample, so a fast drag leaves no gaps; a single jump
of more than 4,096 cells stamps only where it lands. Footprint cells outside
the active view's bounds are dropped. Samples over panels or map
background add nothing, and the next cell hit joins the line from the last
covered cell, as the earlier brush prototype did.

The brush is a square (the default) or a disc around the pointer's cell, with
a radius of 0 (one cell) to 8 (17 x 17). A disc covers the cells whose
centres lie within half a cell past the radius. The Terrain sidebar shows the
brush and offers smaller, larger and shape controls; `[` and `]` change the
size and `B` the shape. A stroke keeps the brush it began with and covers at
most 4,096 distinct cells (the default view's cell budget); a stamp that would
pass the cap is refused whole and the stroke stops growing.

While the button is held, a live preview marks the cells the stroke would
change if released now: a neutral translucent white tint on each such cell,
and the status line counts the covered cells and how many of them would
change. The marked cells are exactly the cells the release puts into its
`terrain.set`: the editor session computes both with one function from the
same stroke, so covered cells that already hold the chosen value stay
unmarked, cells outside the view are never covered, and a stroke that would
change nothing marks nothing. The tint is drawn on copies of the prepared
exact cell-reference quads, the quads the cell mask itself is rasterised
from, so it has each cell's projected shape, including isometric diamonds
and tiles that terrain heights bend or stretch. The copies are placed in the
World's own draw order. The first time a prepared scene needs it (when the
zone overlay or a stroke preview is shown), the preview compiles the World's
terrain, then the cell reference tiles, then the World's placed objects into
one scene with the shared renderer, purely to learn where each cell falls
among the World's draws, and keeps that for the prepared scene; sessions
that never show an overlay never pay for it. A copy then draws directly
after the last World draw before its cell: after the cell's own terrain, or,
for a cell without terrain, at that cell's own position in the order (not at
an earlier cell's), in isometric and top-down views alike. Because the cells
come before the placed objects, an object on the grid's own ground render
layer, which shares its tile's order key, is still drawn after the mark. A
cell before every World draw draws first. If that combined ordering scene
cannot be compiled (a defensive case that the default limits do not reach),
no mark is drawn and
the status line adds "Preview unavailable for this view."; the release still
prepares the whole stroke. Anything the World draws later covers the mark as
it covers the terrain: an object standing on the
cell, a nearer raised tile or a higher ground layer hides the mark there.
Where a terrain art's outline differs from the reference cell shape, the
mark can reach a thin edge of a farther tile that the click mask gives to the
changed cell, and two neighbouring marks can overlap along it. For the same
reason a nearer cell's mark or tint can cover part of a farther object that
the nearer tile's art does not actually cover; ground art that fills the
tile's reference shape does not show this. The white tint
has little contrast on very light terrain; this is not addressed yet. The
copies are unpickable: they never reach a semantic, depth or coverage plane,
so what a click picks is unchanged. Each pointer sample
reuses the cached prepared World scene; only the overlay and the interface
are composed again, and no World scene is prepared. The overlay is bounded by
the stroke's 4,096-cell cap and is a subset of a scene that already met the
renderer's scene limits; should the World, the overlay and the interface
together still exceed them, the frame is drawn without the overlay and the
status line says the cells are too many to preview, while the release still
saves every cell. Nothing is prepared, written or added to History until
release, and Escape (or anything else that abandons the stroke) removes the
preview. Release turns the whole gesture into one
semantic `terrain.set` operation in one World transaction, with each changed
cell expecting its committed value; cells that already hold the chosen value
are left out, and a stroke that changes nothing saves nothing. That one
transaction is saved on release, and the scene shows the result. History's
World undo check covers the whole stroke before it is saved, one exact
inverse recovery record is retained for it first, and Undo and Redo restore
or repeat the whole stroke in one step.

A stroke never merges into an earlier change: each release is its own
transaction and undo step. Escape abandons a running stroke, and other world
shortcuts are ignored until release. A resize, rebuild, focus loss or
minimize ends the stroke without preparing anything. A new press (after a
missed release) also ends it and does nothing else. Motion that arrives
without the button held finishes the stroke where the release was missed.
Nothing is saved while the button is held: there is no autosave of a
running stroke.

### Fill and replace

Terrain mode's sidebar names the current rule in a header row above the
inspector's rows ("Rule: Brush  F", always laid
out, even at the smallest window; pressing it moves to the next rule), and
lists the rules after the palette: **Brush**
(drag paints, the default), **Fill** (a click fills the joined area),
**Replace** (a click replaces every match in the view) or **Road** (clicked
points, see [Roads](#roads)), then, on the terrain layer, the
[Match by terrain](#matching-by-terrain) toggle (G). A row chooses its rule; **F** cycles Brush,
Fill, Replace, Road in Terrain mode and does nothing elsewhere. The rule is kept across modes, like the brush. With Fill or
Replace the brush rows stay but are unavailable, and `[`, `]` and `B` do
nothing; a press never starts a stroke.

Fill covers the cells joined to the clicked cell through edge neighbours
(up, down, left, right; never diagonals) that hold its terrain on the
chosen terrain's grid, without leaving the active view, even where the area
would join again outside it. Replace covers every cell of the view that
holds the clicked cell's terrain, joined or not. A cell with no terrain on
the grid fills and replaces cells with no terrain. Both set the chosen
terrain; the engine works the cells out from the committed World
([docs/ENGINE.md](ENGINE.md#fill-and-replace)), so what is previewed is
what is prepared.

While hovering the map with Fill or Replace, the cells a click there would
change are marked like a stroke preview's (white at 45 %, through the same
unpickable copies of the exact cell-reference quads), and the status line
says how many: "Fill from (1, 1) with sand by terrain: 24 cells to
change; click to apply." ("by terrain" while [Match by
terrain](#matching-by-terrain) applies). The preview is the engine's own answer for that cell, rule and
terrain (`Session::fill_changes`), worked out when one of them, the World
or the frame changes, never per frame; hovering
prepares nothing, writes nothing and rebuilds nothing. Over a panel or off
the map there is no preview. When a click would be refused (already that
terrain, an ungranted terrain) nothing is marked and the status line gives
the reason. When the cell overlay cannot be drawn for the view, the line
adds "Preview unavailable for this view."

A click selects the cell through the exact cell mask and saves the fill
as one change: one World transaction with one `terrain.set` that
sets every covered cell, each expecting the value it holds now, saved,
undone and redone whole like a stroke. A full 64 by 64 view, the
largest the catalog allows, is 4,096 cells, the stroke cap.

Hovering picks the cell from one exact cell mask per presented frame, built
on the first hover of that frame and dropped when the frame is rebuilt, as
a stroke's samples do; while editing is paused or the session is blocked,
hovering does nothing at all, and the status line keeps the pause's or the
blocked session's words. A change of mode or
rule, a pointer leaving the window and a window losing focus forget the
hover, and release the mask when the rule is Brush or the mode is not
Terrain: no preview shows until the pointer moves over the map again, so a
preview never names a cell the pointer is not on. A pan or zoom under a
still pointer picks the cell now under it from the new frame's mask.

To try it by hand in a real window:

1. In Terrain mode press F until the rule row says Fill, then move the
   pointer around a large grass area: the pointer and the white preview
   should keep up, also on a HiDPI screen or a large view.
2. Click to fill: the area is saved at once and the status line says
   "Changes saved." Move the pointer over the filled area: nothing is
   marked, since it already holds that terrain, and the status line says
   so. Undo, and check that one step restores the area.
3. Replace from a cell with no terrain in a sparse view: every empty cell of
   the view, and only of the view, is marked. Move the pointer off the map
   without clicking.

### Result preview of terrain edits

On the profile's transitions terrain layer, the brush, Fill and Replace
previews also show the edges and other derived tiles the edit will create
or take away (World FORMAT.md, section 13), so a stroke can be judged before
it is saved rather than saved, looked at and undone. The cells the edit
writes keep their white mark; on top of that:

- **Ghosts.** Each derived tile the edit draws anew, or draws differently,
  is drawn in its own art at 70 % opacity over the tile it replaces,
  including tiles that have no tile in the frame yet (a new edge on freshly
  painted sand). Each derived tile the edit takes away (the edges an erase
  or a repaint removes) is drawn over itself tinted red (brown on dark art).
- **Change marks.** Every tile with a changed derived tile gets a small
  cyan centre mark, ringed like a sculpt mark, above every tile and object.
- **Override marks.** A hand override (a tile stored on a grid transitions
  draw into, which wins over the rules there) within one tile of an edited
  cell gets a larger red ringed mark under the change mark when the rules
  would draw something else there after the edit, or nothing: a repaint or
  an erase leaves such a tile in place ([ADR 0016](../decisions/0016-by-terrain.md),
  [ADR 0014](../decisions/0014-erase.md)), and the mark shows it is stale.
  Clearing it is an erase on that grid.

How it works: the preview takes the cells the edit's own planner gives
(`Session::stroke_changes` for a stroke, `Session::fill_changes` for a fill
or replace, the same cells the release or the click writes), builds a
what-if plane from the committed plane with those cells set (only the
touched chunks are copied; a painted cell of a missing chunk creates it in
the what-if plane, an erase never does), and runs World's own resolver
(`Transitions::resolve_chunk`, which takes any `TerrainSource`) over it and
over the committed plane. A tile's derived tiles depend only on its own and
its eight neighbours' terrain and on its own stored tiles, so only the tiles
within one tile of an edited cell can change: only the chunks holding those
tiles inside the view are resolved, and the two results are compared there.
The overrides are judged by resolving those chunks once more with their
stored tiles left out. Only the grids transitions draw into hold overrides:
a tile on another ground grid (a hand-placed decoration) is never marked.
Every model (`none`, which draws inside only, and `sides`, `corners` and
`blob`, inside and outside) reads
only a tile's eight neighbours, which the tests check at chunk corners and
along diagonals. The ghosts are compiled by the shared renderer from
the prototypes' ready art with the frame's own camera, height field and
stretch, so a bent or stretched tile is ghosted in its drawn shape. They
take their places in the draw order the way the cell marks do: the World's
terrain, then the ghosts, then the World's placed objects are compiled
together with the shared renderer, and each ghost draws directly after the
last World draw before it, so whatever would draw over the real tile (a
nearer raised tile, a higher ground layer, an object, even one on a lower
ground render layer) covers the ghost too. Tiles outside the view are neither resolved nor shown,
and nothing about what is written changes: no engine, wire, MCP or World
change.

The result is kept per plan (the session generation, the committed
revision, the frame and the edit's cells): pointer samples, frames and
status lines that do not change the plan reuse it, what-if plane and all.
Measured on 2026-12-06 (release build, Ryzen 9 9950X3D, no GPU), for the
resolution and comparison, then the ghosts' compile:

| View | Edit | Cells | Derived tiles changed | Resolve and compare | Ghosts |
|---|---|---|---|---|---|
| Neutral sample, 8 × 6 | 3-row sand stroke | 21 | 11 | 0.027 ms (both) | |
| Large world, 64 × 64, 170 chunks | 3-row sand stroke across the view | 192 | 97 | 0.18 ms | 1.19 ms |
| Large world, 64 × 64, 170 chunks | 32 × 32 sand fill | 1,024 | 171 | 0.39 ms | 1.17 ms |
| Large world, 64 × 64, 170 chunks | the whole view to sand | 4,096 | 498 | 1.28 ms | 1.18 ms |
| Large world, 64 × 64, 8,100 chunks | 3-row sand stroke across the view | 192 | 97 | 0.20 ms | 2.06 ms |
| Large world, 64 × 64, 8,100 chunks | the whole view to sand | 4,096 | 498 | 1.41 ms | 1.60 ms |

The ghost time is mostly the one compile of the World's terrain, the ghosts
and the placed objects together that orders them.

The ghosts, marks and copies are unpickable and are part of the person's
overlays. When the World, the overlays and the interface together would
pass the scene limits with the ghosts, the frame keeps everything else, the
marks included, and the status line adds "Derived tiles marked, not
ghosted: too many for one frame."; when they would pass the limits even
without the ghosts, every overlay gives way as before ("Too many cells to
preview."). When a ghost cannot be drawn at all (a derived prototype without
ready art), only the marks show and the status line says why. Roads,
scatter strokes and edits of other grids have no result preview.

The status line always says what the composed frame shows: longer words
can push a frame from the marks to no overlay at all, never back, and the
line is laid out again until it matches.

The frame evidence's `transition_preview` member, present only while a
result preview applies, gives `changes` (derived tiles that change), `tiles`
(tiles with a change), `added`, `replaced` and `removed` (changes that draw
a tile where there was none, draw a different one, or take one away),
`overrides` (stale overrides), the first eight changes (`grid`, `at`,
`before`, `after`), and `shown`, what the composed frame shows of it:
`ghosts` (ghosts and marks), `marks` (the ghosts left out) or `none` (every
overlay left out), with the `reason` whenever something is left out.

### Scatter palettes

A catalog may name palettes for the scatter brush in an optional
`editing.palettes` member, next to the grants: each a weighted set of
terrain values the catalog already grants on one ground grid. The neutral
sample's catalog has one, `speckle`, mostly grass with some sand:

```json
"editing": {
  "terrain": [{"grid": "floor", "values": ["grass", "sand"]}],
  "palettes": [
    {"name": "speckle", "grid": "floor", "entries": [
      {"value": "grass", "weight": 3},
      {"value": "sand", "weight": 1}
    ]}
  ]
}
```

Each palette has a `name` (a World identifier of at most 64 bytes, unique
in the catalog), a `grid` with an `editing.terrain` grant, and 1 to 32
`entries`, each a `value` granted on that grid (no value twice) and an
integer `weight` from 1 to 10,000. A catalog holds at most 32 palettes. A
catalog that breaks any of these rules does not load. The member is the
same in catalog formats 1 and 2; a catalog without it loads and behaves
exactly as before, and an editor from before palettes refuses a catalog
that has it, as it refuses any member it does not know
([ADR 0005](../decisions/0005-catalog-palettes.md)). The `catalog` command
and MCP tool list the palettes under `palettes` (name, grid, and each
value with its weight), only when the catalog has some.

In Terrain mode the sidebar lists the palettes after the terrain palette,
under "Scatter palettes", each row naming its grid, its name and its
weighted values ("floor / speckle: grass 3, sand 1"). Choosing one makes
the brush scatter it instead of painting one terrain; choosing a terrain
value again goes back to painting. Fill and Replace paint one terrain, so
with a palette chosen they ask for a terrain value.

A scatter stroke is a brush stroke in every other way: the same brush,
footprint, 4,096-cell cap, live preview, one change saved on release and
one undo step. When the press begins it, the editor draws a fresh seed from the
operating system's random source; each covered cell then gets one of the
palette's values, drawn by weight from the seed and the cell alone
([docs/ENGINE.md](ENGINE.md#scatter)), so a value is as likely as its
weight's share of the total. The status line names the palette and the
seed ("Painting 18 cells from palette speckle (seed 1234), 11 to change;
release to apply."). The preview marks exactly the cells the release will
change, computed by the engine from the same seed: cells that already hold
their drawn value stay unmarked, as for a stroke. It marks which cells
change, not which value each gets; the saved scene shows the values. The seed is part of the recorded action, so the same action draws
the same values again; another stroke draws another seed, and stroking
the same cells again usually changes some of them again.

To try it by hand in a real window on the neutral sample, which has the
palette above, with no catalog editing:

1. In Terrain mode choose "floor / speckle", then drag across the grass
   columns: the white preview marks about a quarter of the cells (those
   that draw sand) and the status line names the seed.
2. Release: the saved scene shows grass and sand mixed about 3 to 1 where
   the preview was. Undo: one step restores the area.
3. Drag the same area again: another seed gives another mix.

### Roads

Terrain mode's fourth rule, **Road** ("Rule: Road  F"), draws a road by its
points: each click on a tile of the view adds a point, and the road is the
brush stamped along the straight cell line from each point to the next,
exactly as a drag stamps between its pointer samples (the same code, so a
drag whose pointer samples land on exactly these tiles, in this order,
covers the same cells; a drag by hand also samples the tiles in between,
and may cover others. The line rule depends on direction, so the order of
the clicks decides which cells). The width and shape are the
brush's (`[`, `]` and `B`; odd widths 1 to 17, square or disc; the disc
keeps a diagonal road as wide as a straight one); the corridor is clipped
to the view and capped at 4,096 cells, as a stroke is. The road lays the
chosen terrain value, or scatters the chosen palette; with a
[road style](#drawing-a-road-style) chosen it draws that style as one
`draw_road` instead. A press never starts
a drag stroke with this rule. With an [Empty row](#erasing-ground)
chosen the road erases along its path instead.

Keys while a road is drawn, before the global keys:

- **Enter** builds it: it becomes one ordinary change, saved at once, a
  `paint_stroke` over the corridor with the chosen terrain, or a
  `scatter_terrain` with the chosen palette. A road whose change is
  refused stays, so it can be changed and built again.
- **Backspace** removes the last point; removing the only point ends the
  road.
- **Esc** drops the road and does nothing else: nothing is saved or undone
  and the mode stays.
- `[`, `]` and `B` change the corridor, and the preview follows (not while
  a road style is chosen: a style draws its own width); H, O, pans and
  zooms keep the points, which are tiles, not pixels.
- F (another rule), a key or button of another mode, and a terrain or
  palette of another grid end the road, and the status line says so ("Road
  dropped: the rule changed; nothing was prepared.", and likewise for the
  mode and the grid; Esc gives "Road dropped; nothing was prepared."). T or
  the Terrain button in Terrain mode, and a terrain or palette of the same
  grid, keep it.
- Every other control that would prepare an edit or open a draft or a pick
  step is refused with "Finish the road with Enter or drop it with Esc
  first." when it comes from a key or a direct control, and laid out
  disabled (a press on a disabled row does nothing, as for every disabled
  row): Undo, Redo, Delete, the inspector's position, field and portal
  controls of an object selected before and the [Grade road](#grading-a-road)
  rows. The order rows are not there in Terrain mode. The keys Z, Y, R,
  Delete, Page Up, Page Down, Home, End, L and E are refused the same way. So
  nothing else is prepared while a road is drawn.

A road needs two points: with one, Enter prepares nothing and the road
stays. A click on the last point adds none. A click that hits no tile of
the view adds nothing and says so; it never picks a nearby tile. The road
does not select anything. While editing is paused clicks,
Enter and Backspace are refused in the pause's words and the road's marks
are not drawn; Esc still drops it. A road and a text draft never exist
together: the first road point discards an open draft (its text is not
kept), as any press on the map does, and no draft opens while a road is
drawn, so a road never takes text input. An open portal pick
step takes the next tile click, as it always does, so no road begins until
it is ended (Esc ends it first). With neither a terrain nor a palette chosen a click is refused as a
brush press is. A window losing focus keeps the road.

While a road is drawn its points are marked with ringed amber centre marks
(the shape of Sculpt mode's marks, which never show in Terrain mode), and
the cells finishing it would change are marked as a stroke's are, white at
45 %: the engine's own plan for the same stroke Enter saves, so cells
that already hold the terrain stay unmarked. The status line counts them:
"Road of sand by terrain: 3 points, 212 cells, 180 to change; Enter builds it,
Backspace removes a point, Esc drops it." When finishing would change
nothing, or be refused, nothing is marked and the line gives the engine's
reason after "Enter prepares nothing:"; the road stays so it can be
extended. There is no line from the last point to the pointer: the corridor
after each click is what is recorded. Over the scene limits the marks are
left out with "Too many cells to preview.", as for a stroke.

A road that scatters draws its seed once, from the session's random
source, at its first point (or when a palette is chosen while a terrain
road is drawn) and keeps it, so the preview marks the cells the recorded
seed changes; the status line names it ("Road from palette speckle (seed
1234): ..."). Finishing draws no seed.

What is recorded is the ordinary edit: its cells, terrain or palette and
seed, never the points (a road drawn with a road style records its points;
see [Drawing a road style](#drawing-a-road-style)). Undo and Redo treat a road as the one
paint or scatter it is, one step each; grading it is a second edit of its
own ([Grading a road](#grading-a-road)).

To try it by hand in a real window on the unedited neutral sample:

1. Press T, choose "floor / sand", press F until the rule row says Road,
   and press `]` once (a 3 x 3 brush).
2. Click (0,1), (3,1) and (3,4): amber marks sit on the three tiles, the
   white marks cover the grass the road crosses, and the status line counts
   3 points.
3. Press Backspace (the mark on (3,4) goes), click (0,4), then press Enter:
   the road is saved at once, the status line says "Changes saved." and
   the scene shows the sand road.
4. Press Z: one step takes the road away.

#### Grading a road

Once a road's change is saved, the editor remembers the cells that
change recorded (every cell of the corridor, also those that already held
the terrain) and the road's first point. Under a catalog with a
[height range](#height-range), Terrain mode's sidebar then offers, after
the rules, "Road from (0, 1), 21 cells" (the first point, then the
cells) and two rows:

- **Grade road: Flatten** (`L`, for level) saves a `flatten_heights`
  over exactly those cells to the committed height at the road's first
  point, read once, when the row or key is pressed, as a Flatten stroke
  reads its start tile at the press ([Sculpt mode](#sculpt-mode)).
- **Grade road: Smooth** (`E`, for even out) saves a `smooth_heights`
  over exactly those cells with kernel 1. It reads only inside the active
  view ([ADR 0008](../decisions/0008-smooth-heights.md)): a road's cells
  within two tiles of the view's edge depend on where the view ends, as
  for a smooth stroke.

After them comes the [Keep walkable](#keep-walkable) row ("Keep walkable:
on  J"), the same toggle as Sculpt mode's: while it is on and the profile
has movement limits, both grades record `walkable: true` and the grade is
clamped into a ramp; without movement limits it reads "Keep walkable: no
movement". Without a height range there are no grades and it is not
shown.

Either is saved at once like every other change, and Undo and Redo take it
as one step of its own, so a graded road is two Undo steps (the grade,
then the road). Nothing new
is recorded: the sandbox runner, the MCP editing server and the World see an
ordinary `flatten_heights` or `smooth_heights` with the road's cells (and
`walkable` when kept walkable), which replays exactly. The keys work in Terrain mode only. Every refusal of
those edits applies unchanged: the granted range (a first point whose
height is outside it refuses the flatten: "Grade road refused: the road's
first point (1, 1) has height 20, outside the granted range -8 to 8; a
flatten target must lie inside it."), nothing to change, the cell cap (a
road never has more cells than an edit may cover), and a result that cannot
be drawn at this view, which is refused before saving as any edit is, with a grade's
own advice: its target and cells are the road's, so "Zoom out and grade
again, or smooth the road instead." for a flatten and "Zoom out and grade
again." for a smooth. The road stays remembered.

The rows are laid out disabled, and the line above them says why, when the
catalog grants no heights ("Grading needs editing.heights"), when no road
is remembered ("Grading: no road since last edit": grading needs a road
built since the last other change, Undo or Redo, even when an
older road is still on the map), in a blocked session
("Grading: editing unavailable", refused with "session blocked: inspect
recovery and reopen explicitly"), and while
editing is paused ("Grading: editing is paused"); the keys and controls are then
refused in the words of the cause. While a road is drawn they are fenced
like every other edit.

The remembered road is one road, the last built, and is kept only while
its cells are still what it covers:

- saving a grade of it keeps it (its cells are still the road's), so it
  can be smoothed again, or flattened and then smoothed; a refused grade
  keeps it too;
- saving any other change forgets it, and so does an Undo or a Redo of any
  step, including the road's own Undo; a Redo never brings it
  back;
- any change of the committed World that did not come from its grade
  forgets it, and so does the next action (an edit, a history action, a
  selection) made while the
  active view (plane, layer, bounds) differs from the road's: a pan that
  moves the [view window](#moving-view-window) only hides it until the view
  comes back; a World or catalog
  changed on disk pauses or blocks every edit, grades included;
- leaving Terrain mode, zooms and pans, a Reopen, a refused edit,
  drawing another road (until that one is built) and dropping it keep it.

The scripted demonstration does not grade: the neutral sample grants no
height range.

To try it by hand on a copy (the sample has no heights grant):

1. Copy `crates/tilewright-editor-testkit/fixtures/prototype-neutral` to a
   directory of your own, give the copy's `preview.jsonc` the range
   `"heights": {"min": -8, "max": 8}` inside `"editing"` and its
   `planes/main/layers/0/0_0.jsonc` a height grid of 32 rows of 32 numbers
   `x - y`, written as in the [Heights](#heights) hand test, and provision
   it as above.
2. Press T, choose "floor / sand", press F until the rule row says Road,
   press `]` once (3 x 3), click (0,1) and (5,1), and press Enter:
   the road is saved, and the sidebar's last rows read "Road from (0,
   1), 21 cells", "Grade road: Flatten  L" and "Grade road: Smooth  E".
3. Press L: the flatten is saved at once. Press H: the road's three rows from x 0 to 6 are one band, height -1, the
   height of (0,1); the inspector on (6,2) reads "Height: -1" and on (7,2)
   "Height: 5".
4. Press Z: the heights come back ((2,1) reads "Height: 1")
   and the sand stays, but the Undo forgot the road: the line above the
   grade rows reads "Grading: no road since last edit" and L is refused.
   Z again: the road goes too.

#### Road styles

A catalog may name road styles in an optional `editing.road_styles`
member, next to the grants
([ADR 0019](../decisions/0019-draw-road.md)). A style says what a styled
road paints and what it does to the heights, so a river or a cobble road
is one change and one undo step:

```json
"road_styles": [
  {"name": "river", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
   "bank": {"palette": "speckle", "width": 2}, "heights": {"carve": 3}},
  {"name": "cobble_road", "grid": "floor", "center": {"value": "sand"},
   "radius": 0, "heights": "grade"}
]
```

Each style has a `name` (a World identifier of at most 64 bytes, unique
in the catalog), a `grid` with an `editing.terrain` grant, a `center`
(`{"value": v}` with `v` granted on the grid, or `{"palette": p}` naming
one of the catalog's [scatter palettes](#scatter-palettes) on the grid), a
`radius` from 0 to 8, an optional `bank` (as `center`, with a `width` from
1 to 4) and optional `heights`: `"none"` (as when it is left out),
`"grade"` or `{"carve": depth}` with `depth` from 1 to 2,048, which need
`editing.heights`. A carve road records its riverbed heights; the depth
says how far below the ground a client puts a new bed (the desktop's
style picker samples the ground and subtracts it), and the engine uses
it only to know that the style carves, lowering and never raising. A
catalog holds at most 32 styles.

A style may also have `walls`
([ADR 0020](../decisions/0020-road-walls.md)): wall pieces placed along
the road's centre line, one object per tile, each chosen by which of its
four sides join the next wall tile. `pieces` names a prototype for every
sides mask from `"1"` to `"15"`, the sum of north 1, east 2, south 4 and
west 8 (so `"10"` is a straight run east to west, `"5"` north to south,
`"3"` a corner joining north and east, `"15"` a cross); every one needs an
`editing.objects` grant, and several masks may name the same prototype.
A style with walls needs a radius of at least 1, which keeps every piece
on the road's painted centre:

```json
{"name": "stone_wall", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
 "walls": {"pieces": {"1": "stone", "2": "stone", "3": "stone", "4": "stone",
   "5": "stone", "6": "stone", "7": "stone", "8": "stone", "9": "stone",
   "10": "stone", "11": "stone", "12": "stone", "13": "stone", "14": "stone",
   "15": "stone"}}}
```

A catalog that breaks any of these rules, or whose style or wall table
has any other member, does not load.
The member is the same in catalog formats 1 and 2; a catalog without it
loads and behaves exactly as before, and an editor from before road
styles refuses a catalog that has it. The `catalog` command and MCP tool
list the styles under `road_styles`, only when the catalog has some.

A style is drawn by the `draw_road` edit, which agents send through the
MCP editing server and the sandbox runner
([docs/ENGINE.md](ENGINE.md#draw-road)): the centre is the road's
corridor, the bank a ring around it, a grade an even slope between the
heights recorded at the points, and a carve lowers the ground to the bed
recorded at the points, never raising it, so a river through a dip stays
a dip. A style with walls places its pieces in the same change: tiles
that already hold one of its pieces are skipped, so drawing the same wall
again adds nothing, and a wall started beside the end of another of the
same style turns its first piece to join it and, in the active view,
turns that wall's end piece to match, so the joint is seamless (the
turned piece keeps its uid and contents, and undo turns it back); at a
window border the old end piece, outside the view, keeps its end cap. A wall drawn backwards covers the
same tiles. Each new piece gets its own uid and can be deleted alone.
In the desktop a style is drawn with the Road rule
([Drawing a road style](#drawing-a-road-style)).

##### Drawing a road style

While Terrain mode's Road rule is chosen and the catalog has
`road_styles`, the sidebar lists them right after the Road rule's row,
one row per style in name order ("Road style: river"), so choosing or
leaving the Road rule, or choosing a style, does not move the rule rows,
as choosing a terrain row does not. As elsewhere, a starred favourite's
Move up row, a cleared selection or the scroll stopping at the end of a
long list can still shift rows. Choosing one makes the
road's points a styled road: Enter records one `draw_road` instead of a
`paint_stroke` or `scatter_terrain`, saved at once and undone in one step.
Choosing a terrain value, Empty row or scatter palette goes back to a
plain road, and a road being drawn keeps its points either way when the
grid stays the same (a style of another grid ends it, as a terrain of
another grid does). The style is the Road rule's own: F to another rule
ends it with the road. No letter key chooses a style; there is none free.
Styles cannot be favourites: while one is chosen the star row reads
"Star: a road style is chosen", laid out disabled. Enter, Backspace, Esc
and the road fence work as for any road ([Roads](#roads)).

What the step records:

- **Points**: the clicked tiles, in click order.
- **Radius**: `null`, the style's own. A style's corridor is always
  square, so while a style is chosen the brush rows read "Brush: style
  river, square 3x3" and are laid out disabled, and `[`, `]` and `B`
  leave the brush as it is and are refused with "Road style river draws
  its own width, square 3x3: [, ] and B shape the brush for terrain and
  palette roads." The brush comes back as it was with a terrain or
  palette.
- **Heights**, for a style with heights: each point's height is sampled
  from the committed World when the point is clicked, as the Ramp tool
  samples its ends. A grade records the ground at the point. A carve
  records the riverbed: the ground less the style's `carve` depth. A click
  on a tile with no map chunk adds no point and is refused in the Ramp
  tool's words ("Road needs a point with ground: tile (34, 3) has no map
  chunk."), and so is, for a grade, a ground outside the granted range
  ("Road refused: tile (6, 0) has height 20, outside the granted range -8
  to 8; click on a tile inside it.") and, for a carve, a bed outside it
  ("Road refused: the bed under tile (7, 5) would be at height -9, its
  ground -7 less style brook's depth 2, outside the granted range -8 to
  8; click a tile whose ground is from -6 to 10."). A carve checks only
  the bed, as the engine does: ground 9 with a depth of 2 is a bed of 7,
  inside the range. Points
  clicked for a plain road keep their samples, so choosing a style with
  heights for them gives the same refusal after "Enter prepares nothing:".
  A style without heights records `heights: null`, and any tile of the
  view is a point.
- **A continued carve.** When the first point of a carve is the last point
  of the styled road this desktop just saved, and that road had the same
  style, the first height is that road's recorded bed, not the ground
  less the depth (which there is the bed already), so a river continued
  from its end joins without a step. "Just saved" means as Grade road's
  remembered road does: the last change saved, in the same view, with no
  other change, Undo or Redo since. A carve continued from anywhere else
  (another session, an older road, across a window border) starts at the
  ground less the depth like any carve, which at an old bed is a step
  down by the depth; start such a road beside the end instead, or grade
  the joint afterwards.
- **Seed**: a style whose centre or bank is a palette draws its seed once,
  at the first point (or when the style is chosen while a road is drawn),
  as a scattered road does; other styles record `seed: null`.
- **Keep walkable** (J) records `check_walkable: true` for a style with
  heights while it is on and the profile has movement limits; the engine
  then refuses a road whose graded slope cannot be walked, rather than
  changing it. For a style without heights the row reads "Keep walkable:
  not for this style", J is refused saying so, and the toggle stays as it
  is.
- **Match by terrain** (G) records `by_terrain: true` while it is on and
  the style's grid is the terrain layer, as for a paint, whether the style
  paints a value or a palette.

A styled road is not remembered for [Grade road](#grading-a-road): its
style grades or carves it, so after one is saved the Grade road rows read
"Grading: no road since last edit".

While a styled road is drawn the preview is the engine's own plan for the
step Enter saves (`Session::draw_road_changes`, the code the dispatch
runs): the ground cells it would paint are marked white at 45 %, as a
stroke's, the cells whose height it would change get Sculpt mode's ringed
magenta marks, and the points keep their amber marks above both. For a
style with walls, each tile the road places a wall piece on gets a
smaller green ringed mark and each existing piece of the style it turns
to join the new wall a blue one, over the points. The status line names
the style and counts what it changes, for example "Road style
river (seed 1234) by terrain: 2 points, 12 ground cells and 6 heights to change; Enter
builds it, Backspace removes a point, Esc drops it." (", kept walkable"
follows "by terrain" while the slope check is recorded). A style with
walls adds its pieces: "... 6 ground cells, 0 heights, 3 wall pieces and
1 turned piece to change; Enter builds it, ...", then, when there are
any, "1 wall tile already holds a piece of the style." (those tiles are
skipped) and "1 piece goes on top of other objects.". With one point it
reads "Road style river: 1 point; click the next point, ...". When
finishing would change nothing, or be refused (by the engine or by a
point's height), nothing is marked and the line gives the reason after
"Enter prepares nothing:". There is no line from the last point to the
pointer. The frame evidence's `road` member gives the points, `style`,
the recorded `heights`, `"radius": null`, `seed`, `check_walkable` and
`by_terrain` when recorded, and the counts `ground` and `height_changes`
with the first cells of each (`first`, `first_heights`), and for a style
with walls `wall_pieces`, `turned_pieces`, `skipped_wall_tiles`,
`occupied_tiles`, the first pieces' tiles (`first_pieces`) and the turned
pieces' tiles (`turned`), or `refused`.

To try it by hand on a copy (the sample has no styles or heights grant):

1. Copy `crates/tilewright-editor-testkit/fixtures/prototype-neutral` to a
   directory of your own. In the copy's `preview.jsonc`, inside
   `"editing"`, add the range `"heights": {"min": -8, "max": 8}` and

   ```json
   "road_styles": [
     {"name": "river", "grid": "floor", "center": {"value": "sand"}, "radius": 0,
      "bank": {"palette": "speckle", "width": 1}, "heights": {"carve": 2}},
     {"name": "lane", "grid": "floor", "center": {"value": "sand"}, "radius": 1,
      "heights": "grade"}
   ]
   ```

   and give its `planes/main/layers/0/0_0.jsonc` a height grid of 32 rows
   of 32 numbers `x - y`, as in the [Heights](#heights) hand test.
   Provision it as above.
2. Press T, press F until the rule row says Road, and choose "Road style:
   river". Press `]`: the brush stays and the status line says the style
   draws its own width.
3. Click (0,1) and (5,1): amber marks on both, white marks on the sand and
   speckle cells the river paints, magenta marks on the six centre tiles
   whose height it lowers, and the status line names the river and its
   seed and counts 6 heights (the ground cells depend on the seed: the
   bank's speckle draws grass on some cells that are grass already).
4. Press Enter: the river is saved. Press H: the inspector on (3,1) reads
   "Height: 0" (its ground was 2, the bed runs from -3 to 2).
5. Click (5,1) and (5,4), then Enter: the second river starts on the
   first one's bed, 2, not 0 (the ground there now, less 2), so (5,1)
   still reads "Height: 2" and there is no step at the joint.
6. Press Z: one step takes the second river away, bank, bed and all. Z
   again takes the first.
7. Choose "Road style: lane", click (0,4) and (6,4) and press Enter: a
   3-wide sand road, graded from -4 to 2 along its length.

### Deleting objects

Select an object, then press Delete or choose Delete in the toolbar or the
inspector. Deletion is offered only when the catalog's optional
`editing.objects` list has an entry for the object's prototype, and only for a
top-level object in the active view (the catalog's plane and spatial layer,
with its tile inside the view bounds); otherwise the control is disabled and
the key reports why. A focused text draft keeps the Delete key for itself. One
deletion is one World transaction with one `object.remove` addressed by uid
and guarded by the object's prototype; the object's inventory goes with it.
It is saved at once like every other edit. The status line then gives its
first warning, and the details below list them all: when the object holds
inventory objects, when a portal anywhere or an anchor in its plane targets
its tile (they keep targeting that tile), and always that its uid, and any
uids in its inventory, are removed and must not be reused. The warnings
inform and never refuse the deletion; Z undoes it. Saving retains one
inverse recovery record first;
Undo reinserts the object with its exact source bytes, and when the deletion
emptied a chunk, its file is deleted and Undo restores it.

The same `editing.objects` entry also grants movement, the
[draw order and sub-layer](#picking-within-a-stack), and edits of the fields
whose names its `fields` member lists, with the same active-view scope. The
entry carries no field values. The per-uid `movable_uids` and `fields` grants
keep their own reach and combine with it.

### Heights

World stores one whole-number height per tile and spatial layer (any 32-bit
value; 0 where a chunk has no height grid). The preview already draws them:
top-down ground shifts up by its height and isometric ground bends. To read
them, H (or the sidebar's "Show heights  H" row, in every mode under the zone
toggle) toggles a **height tint**. It is off by default and the choice is
kept across modes.

The tint colours each tile of the view whose chunk exists by its stored
height, on a fixed ramp of eight bands from dark violet (lowest) through teal
and green to pale yellow (highest). The tint is opaque, so while it shows it
hides the ground art under it; it is a toggle, and H brings the art back.
Opaque, a tile shows its band's own colour whatever the ground (light art,
dark art or a tile without ground), and each band is at least 9 CIE L*
lighter than the band below it (tested). A translucent tint let the ground
decide part of a tile's lightness, and neighbouring bands then swapped over
light and dark ground. So the order reads without telling hues apart, and
both ends are darker and lighter than any zone tint. The range is the lowest
and highest stored height among the view's tiles: the active view's bounds,
including tiles drawn outside the window (panned or zoomed away, or lifted
out of the frame); tiles of chunks that do not exist are neither tinted nor
counted. It is taken in the shown World, the committed one after every
saved change, Undo or Redo. A tile's band is the nearest of the eight evenly spaced
band positions, a half rounded up, computed in integers:
`((h - min) × 14 + (max - min)) div (2 × (max - min))`. The lowest height is
always band 0 and the highest band 7, whatever the span. A flat view (every
height the same) has no tint at all. The tint uses the stored heights, not
the stacked ones, so a profile's `layer_height` does not change it.

While the tint shows, the sidebar gives its legend under the toggle:
"Heights 0 to 12", then "Darkest: lowest, 0" and "Lightest: highest, 12" with
the two end bands as swatches. While zone tints are drawn too (the zone
overlay shows and some tile of the view has a zone), a last line says "Zone
tints cover it: O hides them", or in Zone mode, where zones always show and
O does nothing, "Zone tints cover it in Zone mode", since tiles inside zones
then do not match the swatches. A flat view reads "Heights: all 0, no tint",
and a view without chunks "Heights: no tiles in view". The tint is made like
the zone tints: unpickable copies of the prepared cell-reference quads in the
World's draw order, so objects, nearer tiles and the terrain transition art
drawn over a tile (such as the sample's grass edges on sand) still draw over
it, the semantic planes
and every pick are unchanged, and a tile the prepared cell scene does not draw
(for example ground lifted far out of the frame) has no tint either. A zone
tint of the same tile draws over it, and the brush preview over both; turn
the zones off to read the heights alone. The brush preview (white) signals
by lightness too, so on the tint a previewed tile can read as a
neighbouring, lighter band; turn the tint off while painting to read the
preview. Sculpt mode's preview is a centre mark
instead, which no band looks like ([Sculpt mode](#sculpt-mode)). When the cells' draw order cannot be computed
the status line says "Height tint unavailable for this view." (or names the
height tint with the zone overlay and stroke preview when those are wanted
too), and when the overlays would pass the scene
limits it says which were left out.

The inspector of a selected tile shows its height after its value: "Height:
7", or with a profile `layer_height` the stacked height first, then the
stored height and the layer's base: "Height: 39 (7 + base 32)" (layer ×
`layer_height` + height, computed in 128-bit integers; a narrow sidebar cuts
the line with "..." after the stacked height). A
tile of a chunk that does not exist reads "Height: none, no chunk here". The
desktop writes heights only in [Sculpt mode](#sculpt-mode), under a
[height range](#height-range) (agents can too, in their sandbox).

#### Slope and fall marks

With the tint (and only with it: there is no separate overlay) the view
shows where the profile's movement limits stop or drop a move. The rule is
World's reference rule for `movement` (`max_step`, `fall_unit`;
tilewright-world `docs/spec/FORMAT.md` section 5.1), and every edge is
judged by World's own `Movement::edges` (World 0.2.6), never by the editor:
each tile has an edge to its four side neighbours on the same plane and
layer, compared by stored height; a climb of more than `max_step` is
blocked, a drop of more than `max_step` is a fall that counts
`ceil(drop / fall_unit)` falls, and anything else is a step. So an edge is
either a step both ways, unmarked, or a fall from its higher tile and
blocked from its lower one. An edge with a tile in a missing chunk, or in
an empty one (no objects, no cell set, every height 0), is not judged. A
game may move differently; the marks are for reading the terrain.

Each marked side gets a strip inside its tile along that side, as the tile
is drawn: light where the move across it is a fall (the higher tile), dark
where it is blocked (the lower one), the badges' two tones, so each marked
edge has a light strip on its high tile and a dark one on its low tile over
any height band. Each strip follows its own tile's drawn edge: a top-down
tile shifts up by its height, and an isometric tile next to a different
height is drawn bent, so the two strips of one edge part where the two
tiles do. The edge is found on the drawn tile itself (the corners and
centre of its cell art where the renderer drew them, through its bent mesh
when it is bent), not on a shape guessed from its bounds. The side toward
`x + 1` is a top-down tile's right edge and an isometric tile's lower right
edge (`y + 1`: bottom, lower left). The strips are at most 2 scene pixels
wide (less on small tiles), above every tile and object; sculpt marks, road
points and badges draw over them. Edges to tiles just outside the view are
judged too, so a tile on the view's border shows its edge to the tile
beyond it. A tile the view does not draw has none.

Under the tint's legend the sidebar adds the rule's numbers, "Max step 12,
fall unit 50", then, while any side in view is blocked or a fall, "Edge
light: fall; dark: blocked" with both tones as swatches, and "Largest fall
in view: 3" while a fall is in view (a tile on the view's border can be
blocked toward a fall just beyond it); with nothing marked, "No blocked
edges or falls in view". A profile without `movement` has no marks, and the
legend says so once: "No marks: no profile movement". The inspector of a
selected tile, after its height line, gives each side: "Moves x+1 step, x-1
fall 2" and "Moves y+1 blocked, y-1 none" (`none`: the edge is not judged),
or "Moves: none judged here" for a tile of a missing or empty chunk;
nothing without `movement`.

The marks, like the tint, are recomputed from the shown World whenever a frame or the sidebar is built, from the
chunks the view touches and those one tile beyond it, so an edit shows at
once: in the edited chunk, along its borders, and when a chunk becomes
empty (its last raised tile back to 0 with nothing else in it) or gains
content again. The cost is that of those few chunks, never of the plane.

Hand test (the sample has no heights, so use a copy):

1. Copy `crates/tilewright-editor-testkit/fixtures/prototype-neutral` to a
   directory of your own, and give the copy's
   `planes/main/layers/0/0_0.jsonc` a height grid inside `terrain`, for
   example 32 rows of 32 numbers `3 × x - y` written as
   `"height": {"rows": [[0, 3, 6, ...], ...]}`. Provision the copy with
   `tools/provision-prototype.py --world <copy>` as above.
2. Press H: the view is tinted dark at the bottom left (-5) to light at the
   top right (21), and the legend reads "Heights -5 to 21". Press O: the zone
   tints draw over it; O again hides them.
3. Click tile (3, 2): the inspector reads "Height: 7". Press H again: the tint
   and legend go, and the frame is the one before the first H.
4. For the slope and fall marks, add `"movement": {"max_step": 2, "fall_unit":
   3}` to the copy's `profile/profile.jsonc` and reopen it. Press H: every
   edge along x (a climb of 3) is marked, dark (blocked) on each tile's
   right side and light (a fall) on the next tile's left, and the legend reads "Max step 2, fall
   unit 3" and "Largest fall in view: 1"; edges along y (a step of 1) are
   not marked. Click tile (3, 2): "Moves x+1 blocked, x-1 fall 1" and
   "Moves y+1 step, y-1 step". Without the `movement` member the legend
   reads "No marks: no profile movement" and nothing is marked.

The World pixels of the existing demonstration captures are unchanged, since
the tint is off by default; their interface changed: the sidebar has the
height toggle row, and the inspector of a selected tile has the height line.

#### Height range

A catalog may let the editor change tile heights in an optional
`editing.heights` member, next to the grants: the range of heights it may
write in the active view's plane and spatial layer. For example, to allow
heights from -64 to 64:

```json
"editing": {
  "terrain": [{"grid": "floor", "values": ["grass", "sand"]}],
  "heights": {"min": -64, "max": 64}
}
```

`min` and `max` are integers with `min < max`, both from -1,024 to 1,024,
the editor's hard bound; anything else, or any other member, refuses the
whole catalog. The bound is only a sanity limit for the arithmetic and the
wire form, not a promise that every range inside it can be drawn. A bent
isometric tile maps its ground art onto a mesh, and art taller than the
diamond magnifies the differences between corner heights, so what a view
can draw depends on the ground art and the zoom: choose a range your
views can draw. Measured on renderer 0.7.1 at zoom 8 (the largest), with
the worst pattern of ±H around a tile: top-down ground has no limit;
isometric diamond-only art (32 × 16 or 64 × 32) draws up to about ±1,430;
art twice the diamond's height (the neutral sample's 32 × 32 on a 32 × 16
diamond) up to about ±460; art four times its height (64 × 128 on 64 × 32)
up to about ±129. [ADR 0006](../decisions/0006-catalog-heights.md) has the
table. If an edit's result cannot be drawn at the current view, the
desktop refuses it before saving and says so, with the renderer's reason
("Change refused: it cannot be drawn at this view, so nothing was saved.",
then
"Zoom out, or raise or lower by less." for a height adjustment, "Zoom
out, or flatten to a height nearer the tiles around it." for a flatten,
"Zoom out." for a smooth, and "Zoom out or pan and
try again." for any other edit); editing continues. The
member is the same in catalog formats 1 and 2; a catalog without it loads
and behaves exactly as before, and an editor from before it refuses a
catalog that has it. The `catalog` command and MCP tool report it as
`heights` (`min` and `max`), only when the catalog has it. The neutral
sample has none.

Under a range, an `adjust_heights` action (an agent's `edit` or a stroke
of the desktop's [Sculpt mode](#sculpt-mode)) raises or
lowers the covered
cells of the active view by a flat amount, once each, and stops at the
range's ends ([docs/ENGINE.md](ENGINE.md#raise-and-lower)). Hand test with
the copy above, its catalog given `"heights": {"min": -8, "max": 32}`: in a
sandbox of it ([docs/SANDBOX.md](SANDBOX.md)), `edit` the action
`{"kind": "adjust_heights", "plane": "main", "layer": 0, "cells": [[3, 2]], "amount": 8}`
with its `expected` (it is published at once): `tile` at (3, 2) reports `height` 15,
and the sandbox's copy opened in the desktop shows the raised tile under
H.

A `flatten_heights` action sets the covered cells to one recorded target
height the range holds, wherever they were, also cells outside the range,
which is how a tile too far outside for a raise or lower is brought back
([docs/ENGINE.md](ENGINE.md#flatten)). In the same sandbox, `edit`
`{"kind": "flatten_heights", "plane": "main", "layer": 0, "cells": [[2, 2], [3, 2]], "target": -4}`
with its `expected`: `tile` reports `height` -4 at both.

A `smooth_heights` action moves each covered cell toward the weighted mean
of the committed heights of the 5 × 5 tiles centred on it, inside the
view, with the fixed rule `kernel` 1 ([docs/ENGINE.md](ENGINE.md#smooth)).
In the same sandbox, `edit`
`{"kind": "smooth_heights", "plane": "main", "layer": 0, "cells": [[3, 2]], "kernel": 1}`
with its `expected`: (3, 2), at -4 among heights from -4 to
15, reads 2228 / 256 = 8.7 above itself on average, so `tile` reports
`height` 5.

A `ramp_heights` action sets an even slope between two recorded tiles and
the heights recorded at them, over the corridor of a radius around the line
between them ([docs/ENGINE.md](ENGINE.md#ramp),
[ADR 0015](../decisions/0015-ramp.md)). The desktop's Ramp tool records
one per drag ([Sculpt mode](#sculpt-mode)); agents and the sandbox name the
action themselves. In the same sandbox, `edit`
`{"kind": "ramp_heights", "plane": "main", "layer": 0, "from": [0, 4], "to": [7, 4], "radius": 0, "from_height": 0, "to_height": 7}`
with its `expected`: `tile` reports `height` 0 at (0, 4), 3 at (3, 4) and
7 at (7, 4). Given the profile `"movement": {"max_step": 1, "fall_unit":
4}`, the same action with `"check_walkable": true` and `"to_height": 14`
is refused: each tile would rise 2, and the refusal says the ends must be
at least 14 tiles apart.

A `cliff_heights` action sets two flat shelves on either side of a
straight line between two recorded tiles, over the same tiles a ramp with
those points and radius would set ([docs/ENGINE.md](ENGINE.md#cliff),
[ADR 0017](../decisions/0017-cliff.md)). The desktop's Cliff tool records
one per drag ([Sculpt mode](#sculpt-mode)). In the same sandbox, `edit`
`{"kind": "cliff_heights", "plane": "main", "layer": 0, "from": [0, 1], "to": [7, 1], "radius": 1, "drop": "right", "top": 12, "bottom": -4}`
with its `expected`: the line runs toward growing x, so its right is
toward growing y, and `tile` reports `height` 12 at (3, 0) and (3, 1), on
the line, and -4 at (3, 2). Given the profile `"movement": {"max_step":
1, "fall_unit": 4}`, the same action with `"top": -3` is refused: a drop of
1 is a step, and the refusal says to use Flatten.

A `remove_objects` action removes every granted object on a set of tiles,
objects without a uid included, in one change and one undo step
([docs/ENGINE.md](ENGINE.md#remove-objects),
[ADR 0018](../decisions/0018-remove-objects.md)). The desktop records one
per drag of Place mode's [area eraser](#erasing-objects). In a sandbox of the neutral sample, `edit`
`{"kind": "remove_objects", "plane": "main", "layer": 0, "cells": [[0, 3], [1, 4]], "protos": null}`
with its `expected` removes `gate_west` and `marker_2`; its first warning
is "Removes 2 objects from 2 tiles: 1 gate, 1 marker. Freed uids
gate_west, marker_2; do not reuse them for other objects.", `tile` reports
no objects on either tile, and one `undo` brings both back. With
`"protos": ["marker"]` only `marker_2` goes; with `"protos": ["grass"]`,
which the catalog does not grant as an object, the action is refused with
grant.missing.

#### Sculpt mode

Under a catalog with a [height range](#height-range), the sidebar has a
"Sculpt heights  U" row after the height rows, in every mode; it and U enter
Sculpt mode. Without the range the row is not shown, and U is refused:
"Sculpt is unavailable: the catalog does not grant height editing
(editing.heights)." Entering the mode shows the [height tint](#heights);
H still hides it there, for the ground art, and leaving the mode puts the
tint back as it was before entering, whatever H did in between.

A drag raises or lowers the heights of the cells it covers, by a flat step,
once per stroke: the brush collects the cells exactly as the terrain brush
does (the same square or circle, `[`, `]` and B, the same clipping to the
view and 4,096-cell cap, and the same interruptions), and a cell the brush
passes twice changes once. There is no falloff and nothing accumulates
while dragging. The release saves one `adjust_heights` action
([docs/ENGINE.md](ENGINE.md#raise-and-lower)) with the stroke's cells and
the signed step, like every edit; the tint then shows the new heights, and
Undo and Redo take the whole stroke.

The sidebar's rows: above the scrolled rows, "Sculpt: Raise by 8  F" names
the tool and step (pressing it, or F, switches between Raise and Lower);
then "Granted heights -64 to 64", the brush rows, "Raise: drag lifts each
cell once" and "Lower: drag sinks each cell once", and "Step 1  1" and
"Step 8  8" (keys 1 and 8). The tool and step are kept across modes. The
status line reads "Ready. Drag to raise heights by 8."

The third tool, Flatten (F after Lower; F again goes on to Smooth), sets
every cell a drag covers to one height: the height of the tile where the
drag starts. That target is read once, at the press, from the committed
World, and stays fixed
for the whole stroke, whatever heights the drag passes over; the release
saves one `flatten_heights` action ([docs/ENGINE.md](ENGINE.md#flatten))
that records it. Its rows read "Flatten: drag levels to the start tile",
and the pinned row "Sculpt: Flatten  F", then "Sculpt: Flatten to 8  F"
while a stroke runs. The step rows are dimmed and keys 1 and 8 do nothing
for it (the step stays kept for Raise and Lower). The status line reads
"Ready. Drag to flatten heights to the start tile's height." A press on a
tile without a map chunk is refused ("Flatten needs a starting tile with
ground: tile (33, 1) has no map chunk."), and so is a press on a tile whose
height is outside the granted range ("Flatten refused: this tile's height
30 is outside the granted range -8 to 8; start on a tile inside it."):
the target would not be granted, and clamping it into the range would
flatten to a height nobody pointed at. A flatten brings any tile back
into the range, however far outside it is, but such a tile may not be
drawn where it stands, so it cannot be pointed at: press on a neighbour
inside the range and let the brush cover its cell (a 3 × 3 brush reaches
it), then read the count in the status line.

The fourth tool, Smooth (F after Flatten; F again goes on to Ramp),
evens out the heights of the cells a drag covers: each moves toward the
weighted mean of the 5 × 5 tiles centred on it, reaching two tiles out
(weights 1, 4, 6, 4, 1 across times 1, 4, 6, 4, 1 down, so the cell itself
36 of 256), rounded to a whole height, an exact half toward where the cell
was. The heights read are the committed ones, never another cell's new
height, so the result does not depend on the order or extent of the drag;
tiles outside the stroke are read too, but not those outside the view or
in chunks that do not exist, so cells within two tiles of the view's edge
depend on where the view ends. Every height read counts as if clamped
into the granted range, so a smooth never writes outside it, and a tile
far outside it is brought in. The release saves one `smooth_heights`
action ([docs/ENGINE.md](ENGINE.md#smooth)) with kernel 1, the only
version of that rule. Its row reads "Smooth: drag evens out heights", the
pinned row "Sculpt: Smooth  F", and the status line "Ready. Drag to smooth
heights toward their neighbours." It has one fixed strength: the step
rows are dimmed and keys 1 and 8 do nothing for it; a second stroke
smooths further until the ground rests (it did in every case measured).
A cell is "already even" when it
is within half a unit of the weighted mean it reads: what decides that is
how sharply the slope bends, not how large a step is, and an even slope of
any steepness is kept where all 25 tiles are read. Near the view's edge it
is not: one stroke changes a slope's end within two tiles of the edge,
where the mean is one-sided, and repeated strokes flatten it further in.
A slope of 4 across the sample's 8-wide view, smoothed whole until it
rests, ends as 10, 10, 11, 13, 15, 17, 18, 18 (its relief from 28 down to
8); across a 16-wide view as 10, 10, 11, 13, 16, 20, …, 44, 47, 49, 50, 50.
To keep a slope that runs to the view's edge, smooth with a stroke that
stays more than two tiles away from that edge: every cell it covers then
reads all 25 tiles (where their chunks exist), and an even slope stays
exactly as it is. A step of 1 is already even and a step of 2
becomes 0, 1, 1, 2. A raise of 8 smoothed once becomes 0, 2, 6, 8, a
second time 0, 1, 3, 5, 7, 8, and then rests. To see it on a copy with the
range -8 to 8: in Raise by 8 with a 7x7 brush (`]` three times from the
1x1), click tile (7, 2): columns 4 to 7 rise to 8. Press F three times
for Smooth and drag from (3, 2) to (4, 2): "Smoothing 48 cells, 12 to
change, 36 already even"; after the release every row reads 0, 0, 0, 2, 6, 8,
8, 8 (the inspector shows each tile's height). The same drag again: "24 to change, 24 already
even", then 0, 0, 1, 3, 5, 7, 8, 8. A third: "Smoothing 48 cells refused:
smooth changes no cell: 48 covered cells already even, ...".

The fifth tool, Ramp (F after Smooth; F again goes on to Cliff), draws an
even slope between two tiles. Press on the tile where the ramp starts and
release on the tile where it ends: only those two tiles count, not the
path between them. The start height is read at the press and the end
height at the release, both from the committed World, as Flatten reads
its target, and the release saves one `ramp_heights` action
([docs/ENGINE.md](ENGINE.md#ramp)) with both tiles, both heights and the
brush's radius: the ramp covers the square brush stamped along the line
between the two tiles, from the start to the end and no further, so
`[` and `]` set its width (B's circle does not apply; the corridor is
always square). Its row reads "Ramp: drag from start to end", the pinned
row "Sculpt: Ramp  F", and the status line "Ready. Drag from where the
ramp starts to where it ends." Both heights are sampled, so the step rows
are dimmed and keys 1 and 8 do nothing for it. A press, or a release, on a
tile without a map chunk is refused ("Ramp needs a starting tile with
ground: tile (33, 1) has no map chunk.", or "an end tile" at the
release), and so is one on a tile whose height is outside the granted
range ("Ramp refused: tile (30, 2) has height 30, outside the granted
range -8 to 8; start on a tile inside it.", "end on" at the release).
While Keep walkable applies (below), the ramp records `check_walkable:
true`: a ramp with a side edge steeper than `movement.max_step` is
refused, not changed, and the status line gives the engine's words,
which name the steepest edge and how far apart the ends must be ("Ramp
from (0, 1) at 0 to (5, 1) at 15, radius 1 (checked walkable) refused:
ramp too steep to walk: the side edge from (0, 0) at height 0 to (1, 0)
at height 3 rises 3, more than the profile's movement.max_step 1; ...
with its ends at least 15 tiles apart along x or y it would pass"). The
ramp's own side walls, where it meets the ground beside it, are not
checked; the [slope and fall marks](#slope-and-fall-marks) show them
after the release.

The sixth tool, Cliff (F after Ramp; F again goes back to Raise), draws a
straight drop. Press on a tile of the cliff's top edge and drag along the
edge to its other end: the top is the height of the pressed tile, read at
the press from the committed World (refused as Ramp's start is), and the
bottom is the height of the ground just across the line from the pressed
tile, on the low side, read from the committed World where the pointer
is now and again at the release. "Just across the line" is one of the
pressed tile's four side neighbours: of those strictly on the low side,
the one farthest from the line, and on a 45° line, where two are equally
far, the one farther along the drag ([ADR
0017](../decisions/0017-cliff.md), amendment). Dragged to the right from
(2, 2) that is (2, 1) for "left" and (2, 3) for "right"; dragged down and
to the right to (5, 5), (3, 2) and (2, 3). So lower the ground on the low
side first (Lower, or Flatten) and draw the cliff along its edge; the
drop is whatever lies between the two. Both heights are sampled, so the
step rows are dimmed and keys 1 and 8 do nothing for it, and the pinned
row reads "Sculpt: Cliff  F". The low side is chosen
before the drag with the row "Low side: left of the drag  I" (or I),
which switches to "right of the drag" and back; it is kept across tools
and modes. Left and right are seen from the press looking toward the
release, on the screen as drawn ([ADR 0017](../decisions/0017-cliff.md),
"The rule"): a cliff dragged to the right drops up the screen with "left"
and down it with "right"; on the isometric view the same holds along the
line as it is drawn. The release saves one `cliff_heights` action
([docs/ENGINE.md](ENGINE.md#cliff)): every tile of the brush's square
corridor between the two ends on the low side becomes the bottom and
every other one, those on the line included, the top. The brush's radius
is the cliff's, and must be at least 1 ("...radius 0 refused: a cliff
needs a radius of at least 1 so both shelves are drawn"; press `]`).
The status line reads "Ready. Drag along the cliff's top edge; it drops
to the ground just across it on the left of the drag (I switches)." A
low side tile without a map chunk, or with a height outside the granted
range, is refused before the release, as Flatten's start tile is ("Cliff
needs ground just across the line on its low side: tile (32, 1) has no
map chunk.", "Cliff refused: tile (30, 2), just across the line on its
low side, has height 30, outside the granted range -8 to 8; draw the
cliff where the low side is inside it."), and so is a low side that is
not lower than the top ("The low side is not lower than the top edge:
tile (1, 1), just across the line, stands at 0 and the top at 0. Lower it
first, or use Flatten."). When the World profile has movement limits and
the sampled drop is at most `movement.max_step`, the edge can be walked,
so it is not a cliff: the status line gives the engine's refusal ("...
refused: a cliff drop of 1 (top 0, bottom -1) is at most the profile's
movement.max_step 2, so it can be walked: that is a step; use Flatten").
Each drag draws one straight
segment: a longer or turning cliff is several drags
([ADR 0017](../decisions/0017-cliff.md), "Continuing a cliff", says where
the joins are exact). Straight on, continue from the last one's end: the
tile just across the line there is the first cliff's bottom along x or y,
and on other lines it can be the ground just beyond the first cliff's
end, which is lower too once the low side was lowered first. After a
first cliff along x or y, a turn toward the low side of up to 45° samples
its bottom shelf and is drawn: after (0, 0) to (10, 0) dropping left, a drag from (10, 0)
to (20, -3) or to (14, -4) samples (10, -1). A turn sharper than 45°
samples a tile on the first cliff's top shelf ((9, 0) for a drag to
(12, -4)), so a drag pressed at the corner is refused as not lower; draw
that segment from its far end back to the corner instead, with the other
side chosen, so both heights come from ground the first cliff did not
set (with its low side lowered first, as for any cliff). After a slanted
first cliff the threshold moves with its slope: the sampled tile depends
only on the second drag's direction, and can be the first cliff's bottom
shelf, its top shelf, or the ground just past its end.
Pressed at the view's edge, the tile just across the line is sampled even
when it lies outside the view and is not drawn.

A Ramp or Cliff drag shows its preview like the other tools (below), and
its status line says what the release would record: "Ramp from (1, 1) at
8 to (6, 1) at 0, radius 0, 4 to change; release to apply.", or "Cliff
from (1, 1) to (1, 3), top 8, bottom 0, low side right of the drag,
radius 1, 3 to change; release to apply." Before the pointer leaves the
pressed tile it says what to do next ("Ramp from (1, 1) at 8: drag to
where it ends, then release."), and a release there saves nothing ("A
ramp needs two tiles: press where it starts and release where it ends;
nothing was prepared.", and likewise "A cliff needs two tiles: ...").
The marked cells are the engine's own
answer for the action the release would record now
(`Session::ramp_changes` or `Session::cliff_changes`, with a ramp's end
height read under the pointer), so a refusal shows before the release in
the same words. The release is one change and one undo step.

While dragging, before the release, each cell the release would change
carries a mark: a magenta copy of the cell's flat shape at half its size
about its centre, ringed by a light line inside a dark navy one, so the
cell's own height band still shows around it. The ring is at least 40 CIE L*
lighter or darker than every height band (tested), so the mark separates
from the band by lightness, not by hue alone. Each ring line is 1.5 pixels,
or a quarter of the mark's own size when that is less, so the ring stays
inside its tile at every zoom; at the smallest zooms a mark too small for a
ring shows as the magenta mark alone. No height band (which fills the whole
tile, violet to pale yellow), zone tint or badge (in a corner) looks like
it. Marks draw where badges
do, above all World content, with the badges over them: no object, nearer
tile or tall art hides a mark, and while the stroke runs a mark can cover
part of an object on its tile, or of an object or nearer tile in front of
it. A mark sits on its own tile's ground, so read it by the ground around
it, not by what it covers. Cells outside the window are counted in the
status line but not marked. Each marked tile costs three quads however bent
its ground. When a very large stroke, with the height tint and zones shown,
would take the frame past what one frame can draw, all overlays (tint,
zones, badges and marks) are left out for that frame and the status line
ends "Too many cells to preview."; the release still saves every cell.
Turning the zones off (O, between strokes) or zooming in brings the marks
back.
The marked cells are the engine's own answer
(`tilewright_editor_ui::sculpt::plan`, `flatten_plan` for Flatten, or
`smooth_plan` for Smooth, on the committed World): the cells the release writes that this view draws. A changed
cell whose tile is not drawn at this view (a height far outside the range,
which only a flatten or a smooth changes) has nothing to mark; the status line counts
it ("…, 35 to change, 2 not drawn at this view; release to apply.", only
when there are any) and the release writes it too. For Flatten the status line reads
"Flattening 37 cells to 8, 35 to change, 2 already there; release to
apply.", cells already at the target being left out and counted; for
Smooth "Smoothing 37 cells, 30 to change, 7 already even; release to
apply.", cells whose height would not change being left out and
counted. The status line says what the release would do: "Raising 37
cells by 8, 35 to change, 2 at or above the top; release to apply." Cells
at or beyond the end the step moves toward ("at or above the top", "at or
below the bottom") and cells of chunks that do not exist ("without a
chunk") are left out and counted. When the engine would refuse the stroke,
nothing is marked, the status line gives its words ("Lowering 2 cells by 1
refused: cell (6, 0) has height 6, above the granted range -4 to 4: lowering
it into the range needs an amount of at least 2"), the details repeat them
whole ("Release prepares nothing: ..."), and the release is refused the same
way and prepares nothing; avoid that cell, or use the larger step. A stroke
that would change no cell is refused with the engine's count of the cells at
the end and without a chunk. A release whose result cannot be drawn at the
current view is refused before saving, as for any edit ("Change refused: ..., Zoom out,
or raise or lower by less.", for Flatten "Zoom out, or flatten to a
height nearer the tiles around it.", and for Smooth, which has no amount
to lessen though a stroke's edge can come out steeper, "Zoom out."), and
the mode carries on. While rendering
pauses editing, a press is refused with the pause's reason. A frame captured while a sculpt stroke runs has a
`sculpt_preview` member: the signed `amount`, the covered `cells`, and either
`changes`, `at_end`, `missing` and the `first` eight changed cells, or
`refused` with the engine's message. A Flatten stroke's has `target` in
place of `amount` and `at_target` in place of `at_end`; a Smooth stroke's
has `kernel` (1) in place of `amount` and `even` in place of `at_end`.
When some changed cells are not drawn, each kind's record also has
`undrawn`: their `count` and the `first` eight. A stroke kept walkable
also has `walkable` (`true`) and `held`, the cells the clamp holds. A Ramp
or Cliff drag's member has `tool` (`"ramp"` or `"cliff"`), `from`, `to`
and `radius`; a ramp's `from_height`, `to_height` (once sampled) and
`check_walkable` (`true`, only when checked); a cliff's `top`, `bottom`
(once sampled) and `drop` (`"left"` or `"right"`); then `changes` and the
`first` eight changed cells (and `undrawn`, as for the other tools, when
there are any), or `refused`.

##### Keep walkable

When the World profile has movement limits (`movement.max_step`, which
the [slope and fall marks](#slope-and-fall-marks) judge), Sculpt mode's
rows end with "Keep walkable: on  J", on by default; the row or J turns it
off ("Keep walkable: off  J") and on again, and it is kept across modes.
While it is on, every stroke of Raise, Lower, Flatten and Smooth records
`walkable: true`, and the engine clamps the tool's result into a ramp
([docs/ENGINE.md](ENGINE.md#keep-walkable)): each changed cell may differ
from an unchanged tile around it by at most `max_step` per tile of
distance through the changed cells, inside the view, so every side step
the edit touches stays a step. The clamp only ever takes part of a tool's
move away, never turns it around: a raise never lowers a cell. A cell that
cannot meet every bound is held at its height, the cells at a cliff's edge
first. So a raise of 8 on flat
ground with a 3 × 3 brush and `max_step` 2 comes out 2 on the ring and 4
in the centre, and a stroke across a cliff keeps the cliff, holding the
cells at its edge, and grades the ground on either side. The marks show the clamped plan, and the status line
says so and counts the held cells: "Raising 3 cells by 1 (kept walkable),
2 to change, 1 held to keep it walkable; release to apply." When the
clamp holds every cell the stroke is refused in the engine's words
("keeping it walkable leaves no cell to change: ..."). After the release,
the change's note says how the clamp changed the tool's result ("Kept walkable (steps of at most 2):
9 cells eased."). Without movement limits the row reads "Keep walkable: no
movement", laid out disabled, and J and the row are refused: "Keep walkable
needs movement limits in the World profile (movement.max_step): without
them there is no step to keep." Strokes then record the tool's rule
alone. The clamp reads only inside the view, so an edge from a changed
cell on the view's edge to the tile beyond it is not kept; draw away from
the edge, or move the view, where that matters.

The Ramp tool is never clamped: with the toggle on it records
`check_walkable: true`, and the engine refuses a ramp too steep to walk
rather than change it (see Ramp above). While Cliff is chosen the row
reads "Keep walkable: not for Cliff", laid out disabled, and the toggle
keeps its setting for the other tools; J is refused: "Keep walkable is
not for Cliff: a cliff's drop is what it draws, so it is never clamped or
checked; the toggle is unchanged." Do not count on J to protect a cliff
from a later smooth or flatten either: the clamp keeps a cliff's edge
only where unchanged tiles beside the edit anchor it
([ADR 0017](../decisions/0017-cliff.md), "After a cliff").

Sculpt mode's keys, while no drag runs: F cycles Raise, Lower, Flatten,
Smooth, Ramp and Cliff; 1 and 8 choose the step (Raise and Lower);
I switches Cliff's low side; J turns Keep walkable on or off (not for
Cliff); `[`, `]` and B size and shape the brush; H hides the tint. A
running drag owns the keyboard: Esc abandons it and every other key is
ignored until the release.

The scripted demonstration has no sculpt step: the neutral sample grants no
height range, and it stays that way. Hand test on a copy (every height of the
sample is 0, so the tint shows nothing, "Heights: all 0, no tint", until the
first stroke; for the look of the marks over many bands, give the copy
heights as in the [Heights](#heights) hand test):

1. Copy `crates/tilewright-editor-testkit/fixtures/prototype-neutral` to a
   directory of your own. In the copy's `preview.jsonc`, add this line inside
   `"editing": { ... }`, after its last member (put a comma after that
   member):

   ```json
   "heights": {"min": -8, "max": 8}
   ```

   Provision the copy with `tools/provision-prototype.py --world <copy>` as
   above, and press U: the pinned row reads "Sculpt: Raise by 1  F" and the
   status line "Ready. Drag to raise heights by 1." Press 8.
2. Drag from tile (1, 1) to (3, 1) with the 1x1 brush and keep the button
   down: three magenta marks with dark and light rims appear, and the status
   line reads "Raising 3 cells by 8, 3 to change; release to apply."
   Release: the stroke is saved at once, the
   three tiles turn the lightest band ("Heights 0 to 8"), and the inspector,
   on (1, 1) where the drag began, reads "Height: 8".
3. Drag from (2, 1) to (4, 1) and hold: only (4, 1) is marked, and the status
   line reads "Raising 3 cells by 8, 1 to change, 2 at or above the top;
   release to apply." Press Esc while holding, then release: nothing is
   saved.
4. Press F (the pinned row reads "Sculpt: Lower by 8  F"), then click tile
   (1, 1): a click is a one-cell stroke, saved at once, and the inspector
   shows its height going from 8 to 0. Press Z to undo it.
5. Press F (the pinned row reads "Sculpt: Flatten  F" and the step rows
   dim). Press on tile (1, 1), height 8, and drag to (1, 3) with the 1x1
   brush, holding the button: the pinned row reads "Sculpt: Flatten to 8
   F", (1, 2) and (1, 3) are marked, and the status line reads "Flattening
   3 cells to 8, 2 to change, 1 already there; release to apply."
   Release: the inspector, on (1, 1), still reads "Height:
   8", and (1, 3) now has the lightest band too.
6. Press F (the pinned row reads "Sculpt: Smooth  F"). Drag from (2, 2) to
   (4, 2) with the 1x1 brush and hold: all three are marked, and the
   status line reads "Smoothing 3 cells, 3 to change; release to apply."
   (4, 2) moves too: the raised tiles two tiles away count. Release: the
   inspector, on (2, 2), reads "Height: 3" (its 5 × 5
   mean is 768 / 256 = 3 exactly), (3, 2) reads 2 and (4, 2) 1.
7. Press F (the pinned row reads "Sculpt: Ramp  F"). Press on (1, 1),
   height 8, and drag to (6, 1), height 0, with the 1x1 brush, holding the
   button: (2, 1) to (5, 1) are marked, and the status line reads "Ramp
   from (1, 1) at 8 to (6, 1) at 0, radius 0, 4 to change; release to
   apply." Release: row 1 reads 8, 6, 5, 3, 2, 0 from (1, 1) to (6, 1).
8. Press F (the pinned row reads "Sculpt: Cliff  F" and the row "Low
   side: left of the drag  I" shows), then I ("right of the drag"). Press
   on (1, 1), height 8, and drag down to (1, 3): the ground just across
   the line on the right is (0, 1), at 0, and the status line ends "top
   8, bottom 0, low side right of the drag, radius 0 refused: a cliff
   needs a radius of at least 1 so both shelves are drawn"; the release
   saves nothing. Press `]` (3x3) and drag again: (2, 1), (2, 2) and
   (2, 3), on the top side, are marked (column 0 is already at the
   bottom), and the status line reads "Cliff from (1, 1) to (1, 3), top
   8, bottom 0, low side right of the drag, radius 1, 3 to change;
   release to apply." Release: (2, 2) reads 8 and (0, 2) still 0. Press F
   to go back to Raise, then T: the tint goes off again, as it was before
   U.

### Zones

Zone mode (the toolbar's Zone, or N) shows which zone every tile of the view
is in. World keeps a zone per tile and layer in each chunk's `zone` grid; an
empty cell, or a chunk without a zone grid, is in the plane's default zone,
and a tile with neither has no zone. A tile's display name is the first zone
walking up its parent chain that has a `name` (an unnamed child shows its
parent's name). The editor computes this walk; it stops at an unknown parent,
a repeated zone or 64 zones, although World already refuses cycles.

The overlay tints each tile of the view that has a zone; tiles without a zone,
and tiles whose chunk does not exist, get no tint. Tints are copies of the
prepared exact cell-reference quads (the quads the cell mask is rasterised
from), unpickable and placed in the World scene's draw order exactly like the
terrain stroke preview's marks, so each draws where its tile's ground is
drawn, before the objects on it, any nearer raised tile and higher ground
layers, which cover it as they cover the ground: the part of a tile an
object hides shows no tint. A tile without ground keeps its own place in
that order, so a zoned but unpainted area stays visible and is covered only
by what is on it or nearer, exactly as ground there would be. Objects on the
grid's own ground render layer (a placed object may use any granted render
layer, on sub-layer 0 or above) are drawn after their tile's tint too. A nearer tile's tint does draw
over the part of a farther object that overhangs that nearer tile, as the
nearer tile's ground would, including where the tile has no ground. When the
cells' places in the draw order cannot be computed for a view (see the
terrain brush), no tint is drawn and the status line says "Zone overlay and
stroke preview unavailable for this view." The semantic, depth and coverage planes, and so every pick,
are unchanged.

Colours come from eight fixed tints (the Okabe-Ito colour-blind-safe set with
black replaced by indigo) at 40 % opacity. They are assigned over all zone
definitions of the plane in the shown World, sorted by id: each zone prefers the tint a stable hash of its
id selects, and a zone whose preferred tint an earlier zone took gets the
next free one. A zone's colour therefore changes only when the plane's zone
definitions change, never because of a stroke or what is in view. Creating
or deleting a zone can move other zones' tints (a zone sorted after it whose
preferred tint collides); the overlay, the legend and its swatches follow the
committed definitions after every saved change, Undo or Redo. Two zones may also get similar tints
(the set has two oranges); the legend's ids and the inspector stay the
reliable cue. Zones share a tint only when the
plane defines more than eight, and the legend then says "shared tint" on
those rows. The legend's swatches are the tints drawn opaque; a translucent
tint over varied terrain does not match its swatch exactly, so the tile's
shape in the overlay and the inspector's zone line are the reliable cue.

If the overlay would take the frame past the scene limits it is left out and
the status line says so ("Zone overlay left out: too many cells for one
frame."). During a stroke the zone tints and the stroke preview are composed
together, so both are dropped together and the status line says "Too many
cells to preview."

The overlay is always on in Zone mode. In the other modes it is off by
default and O (or the sidebar's "Show zones and badges  O" row; "Show
zones  O" in Anchor mode) toggles it; the choice is kept across modes. The
anchor and portal badges (see Anchors) show wherever the zone overlay shows,
and always in Anchor mode. The World pixels of the existing demonstration captures of
other modes are therefore unchanged; their interface did change: the toolbar
buttons are narrower to make room for Zone, the sidebar has the toggle row,
and the inspector of a selected tile has zone lines.

In Zone mode the sidebar lists every zone of the plane, sorted by id, with its
tint as a swatch, its display name and how many tiles of the view it holds,
or "not in view". A last row stands for the plane's default zone. Only the
first 256 zones are listed, and then the header still counts every zone and
a row says "First 256 zones shown"; there is no filter yet. Zone ids come first in
these rows; when a row is too narrow the display name and count are dropped
first, and then the id is elided in its middle, keeping its head and its
tail, because hierarchical ids share their beginnings. The inspector shows a
selected tile's zone (marked when it is the plane default), its parent chain
outermost first (outer zones give way to `...` first; the tile's own zone is
kept whole) and its display name, in every mode that selects tiles.

Painting zones needs the catalog's optional `editing.zones` member,
`{"paint": true, "manage": false}`: capability flags, never a list of zone
ids, so the catalog keeps loading when zones change. `manage` grants zone
management (below). Without `paint` or `manage` the zone rows are disabled, a press
only selects the tile and the status line says painting is not granted.
With it, choose a zone row (or the default-zone row) and drag: the gesture,
brush size and shape keys, caps and view clipping are those of
the terrain brush. Samples come from the ground cell mask; the release writes
the `zone` grid. Tiles whose chunk does not exist are left out of a zone
stroke like tiles outside the view, because painting them would create a
chunk document holding only a zone grid; tiles of an existing chunk that
merely have no ground stay paintable, and a stroke that reaches no existing
chunk is refused, saying its tiles are in map chunks that do not exist.

One stroke is one World transaction with one `terrain.set` on the grid
`zone`, a cell entry with `expect` for every covered cell whose own value
changes, and value `null` for the default-zone row (the cell empties and
shows the plane's default zone again). Cells are compared by their own
value, not the zone they display, so painting the default zone onto an empty
cell writes it explicitly and is a change. World adds or removes the chunk's
zone palette entries and the zone grid itself as needed; Undo and Redo
restore the exact bytes. The change's notes give a neutral note per kind of change,
such as "Zones: 5 tiles move to path (Stone path).", "Zones: 1 tile returns
to the default zone, meadow (Quiet meadow)." or, for empty cells given the
default zone explicitly, "Zones: 2 tiles now hold meadow (Quiet meadow)
explicitly (they showed it as the plane default)."

While a zone stroke runs, its live preview shows the result: the cells the
release would change are drawn in the target zone's tint at 80 % opacity,
twice the resting 40 %, in place of their resting tint (the default-zone row
shows the plane default's tint, or no tint when the plane has no default).
The terrain brush keeps its white mark, which draws over a zone tint of the
same cell when the overlay is toggled on.

#### Managing zones

With `editing.zones.manage` a zone row of the Zone mode list also chooses
the zone to manage (without `paint` it only does that, and the status line
says so), and the sidebar shows it below the list: its id, marked as fixed;
its display name, or "none" and the name it inherits; its parent; how many
tiles of the view show it, and how many of those only as the plane default
(an empty cell shows the default zone without holding it); how many tiles
hold it explicitly in the whole plane ("Held by 3 tiles in the plane"), every
chunk of every layer, not only the view; chunks whose zone palette lists it with no tile; its child zones;
whether it is the plane's default zone; and its `properties`, read-only, as
compact JSON. A zone draft and the parent list belong to the zone they were
opened for: choosing another zone, leaving Zone mode, or the zone ceasing to
exist in the shown World (deleted, or its creation undone) ends them, and the
choice itself is dropped when the zone no longer exists. The draft's hint
names the zone it edits ("Name of meadow; empty = none") or the parent a new
zone goes under. Each is an
edit of the plane's `zones.jsonc` saved as one World transaction, with
one recovery record and byte-exact Undo and Redo:

- **Zone ids are fixed.** Nothing changes an id; "Edit display name" opens
  the text draft with the current name (the single-line rules of field
  drafts apply, and stored line breaks show as markers). Applying it writes one
  `set` of `["zones", {"id": X}, "name"]` expecting the old name, or an
  absent `test` and a `set` when the zone had none. An empty draft means no
  name: the member is removed (expecting the old name) and the zone shows
  the name its parents give it, if any. A name has at most 256 characters,
  as the format says.
- **Parent.** "Parent: ... (change)" lists the plane's zones except the zone
  itself and its descendants, so a cycle cannot be chosen, plus "No parent
  (top level)". Like the zone list it shows the first 256 in id order and
  then says how many there are; it is computed when it opens and again when
  zone definitions change. A choice writes one `set` or `remove` of the `parent` member,
  guarded the same way. The Session refuses a parent that is unknown, the
  zone itself or one of its descendants on its own, whatever list was
  shown; World's validation stands behind it.
- **New zone.** "New zone under X" or "New top-level zone" opens a draft:
  type the id, then optionally a space and the display name (ids cannot hold
  spaces). The name part is trimmed, and only whitespace means no name; a
  display-name draft keeps its text exactly, as field drafts do. The id must be a World identifier (`^[a-z0-9][a-z0-9_.-]{0,127}$`)
  the plane does not use; the draft stays open until it is. Applying it writes an
  absent `test` of `["zones", {"id": new}]` and an `insert` at the end of the
  `zones` array, or `document.create` of `zones.jsonc` when the plane has
  none (Undo deletes that document again). A new zone holds no tile; it is
  in the list at once and the brush paints it.
- **Delete.** Only an unused zone can be deleted: no tile of any chunk on
  any layer holds it and no chunk's zone palette lists it, no zone has it as
  parent, and it is not the plane's `default_zone`. Otherwise the row is
  disabled with those facts shown above it and one "In use: ..." line per
  reason under it, and the Session refuses with each reason and its count
  ("zone is in use and cannot be deleted: 6 tiles hold it, in 3 chunks on 2
  layers; 1 child zone (meadow.pond); it is the plane's default zone"). A
  chunk palette that lists the zone with no tile (only a hand edit leaves
  one) is its own reason, naming the first three such chunks by layer and
  chunk ("layer 0 chunk 0_0", the chunk file `layers/0/0_0.jsonc`); to drop
  the entry, paint one tile of that chunk with the zone and then back: a
  stroke drops a zone's entry when its last tile in the chunk is emptied or
  repainted, while strokes of other zones keep it. Deleting writes one `remove` of the entry,
  expecting its exact canonical JSON. Deleting the last zone leaves an empty
  `zones` array; the document stays.

The change's notes give one neutral note per definition change, worked out by
comparing the zone definitions before and after, so Undo and Redo are
described too: "Renames zone meadow from 'Quiet meadow' to 'Open meadow'.",
"Names zone X 'N'.", "Removes the display name 'N' of zone X; it shows 'M'
from zone Y." (the zone up its chain the shown name now comes from),
"Moves zone X under Y.", "Makes zone X a top-level zone.", "Creates zone X
under Y, named 'N'." and "Deletes unused zone X.". Editing `properties` or
`custom`, setting the plane's default zone, and merging or splitting zones
are not offered; a profile whose `zone_properties` schema requires a
property makes World refuse a new zone, and the refusal is shown with
nothing saved.

### Anchors

An anchor is a named tile, `{id, layer, at}` in the plane's
`planes/<p>/anchors.jsonc`; a portal on an object can lead to one. Anchor
mode (the toolbar's Anchor, or K) shows them:

- **Badges.** Every tile of the view that holds an anchor gets a small light
  badge in its first corner (top left in the top-down sample), and every tile
  that holds an object with a portal, its own or one carried in its
  inventory, a small dark badge in its last corner (top right). Each badge has
  a 1 px outline of the other tone, so the light one reads on light ground and
  the dark one on dark ground; the outline is at least 1 px measured across
  each edge, the slanted edges of an isometric diamond included. A badge is
  the tile's own exact cell shape
  scaled down toward that corner. Badges are markers, not tints: they are
  drawn over objects, above all World content (after the last World quad,
  below the interface), so an object on the tile, even one that covers the
  whole tile such as a door, never hides one. They are unpickable: they never
  reach the semantic, depth or coverage planes, and
  a click on a badged tile still picks that tile. The badges show always in
  Anchor mode and, in the other modes, whenever the zone overlay shows (Zone
  mode, or after O). In Anchor mode O adds the zone tints. Anchors on other
  layers or outside the view are listed, not drawn. Badges need none of the
  World draw-order slots the zone tints use, so they still show when the zone
  overlay cannot be drawn.
- **List.** The sidebar names what the badges mean (each legend row carries
  its badge's colour) and lists every anchor of the plane, sorted by id: its
  layer and position, "in view" or "not in view", and how many portals in the
  whole world name it. Only the first 256 are listed, with the real total in
  the header. Ids come first and are elided in the middle when a row is too
  narrow, as zone ids are. A row chooses the anchor; the chosen one shows its
  fixed id, its place and the objects whose portals name it (the first three:
  uid or "(no uid)", plane, layer and tile, "carried" for an inventory entry).
- **Inspector.** A click in Anchor mode selects the tile under the pointer
  through the exact cell mask, objects standing on it included. In every mode
  a selected tile lists its anchors and how many portals name each, and a
  selected object with a portal shows its target: a plane, layer and tile, or
  an anchor id and where that anchor is (see Portals for editing it). A
  portal without a `plane` member targets its own object's plane.

Editing needs the catalog's optional `editing.anchors` member, `{"edit":
true}`: a capability flag, never a list of anchor ids, so the catalog keeps
loading when anchors change. Without it the editing rows are absent and the
status line says anchor editing is not granted. Every edit is limited to the
active view's plane (create and move to tiles of the view; delete works on any
anchor of the plane, in view or not, as zone deletion does), and is one World transaction on
`anchors.jsonc`, saved at once with one recovery record, with byte-exact Undo
and Redo; the Session checks the grant, the plane, the view and the revision
again whatever the window offered, and World's validation stands behind it.

- **New anchor.** Select a tile of the view, press "New anchor at (x, y)",
  type the id and press Enter. The id must be a World identifier the plane does
  not use; the draft stays open until it is. The anchor is created on the
  selected tile and the view's spatial layer: an absent `test` of
  `["anchors", {"id": new}]` and an `insert` at the end of the `anchors`
  array, or `document.create` of `anchors.jsonc` when the plane has none
  (Undo deletes that document again). Two anchors may share a tile. The shared text field edits the id, by the same
  rules (see [Shared text field](#shared-text-field)).
- **Move.** Choose an anchor that is on a tile of the view, select its new
  tile and press "Move here: (x, y)": one `set` of its `at`, expecting the old
  position (its `layer` stays). Every portal that names it now leads to the
  new tile; the change's note lists them.
- **Delete.** Only an anchor no portal names can be deleted. Portals are
  looked for everywhere: every plane, layer and chunk, placed objects and
  inventory entries at any depth, with or without a uid. Otherwise the row
  reads "Delete: 1 portal names it", disabled, under the list of those
  objects, and the Session refuses with the count and the first three
  ("anchor is named by portals and cannot be deleted: 1 portal: object
  gate_east on main layer 0 (7, 0)"). Deleting writes one `remove` of the
  entry, expecting its exact canonical JSON; deleting the last anchor leaves
  an empty `anchors` array.
- **Ids are fixed in this version.** Nothing renames an anchor. To get the
  same effect, create a new anchor, point the portals at it (see Portals),
  then delete the old one.

The change's notes compare the anchors before and after, so Undo and Redo are
described too: "Creates anchor camp on layer 0 at (2, 3).", "Moves anchor
arrival from layer 0 (7, 3) to layer 0 (6, 2)." with "Portals naming it now
lead to the new tile (1 portal: object gate_east on main layer 0 (7, 0))." or
"No portal in the world names it.", and "Deletes anchor camp (layer 0, (3,
4)); no portal in the world names it.". A move or a delete also warns,
without refusing anything, that scripts or saves outside the world may refer
to the anchor id. The counts, the lists of naming objects, the Delete row and
the badges follow the World shown, so a saved portal change moves them at
once.

### Portals

A portal is the `portal` member of one object: `{"plane"?, "layer", "at"}`
leads to a tile, `{"plane"?, "anchor"}` to an anchor, and without `plane` it
leads into the object's own plane. Portals are one-ended: a way back is
another object with its own portal, so a target tile with no way back is
normal and nothing warns about it. Portals are edited one object at a time.

Select the object (in Select or Move mode a click picks it). The inspector
says where its portal leads: "Portal: none", "Portal: to main, layer 0, (-2,
2)", or "Portal: to anchor arrival" with the anchor's plane, layer and tile on
the next row ("Not defined in its plane" when the plane lacks it). With the
grant it then offers four rows; each edit is one World transaction on the
object, addressed by its uid, saved at once with one recovery record, with
byte-exact Undo and Redo:

- **Target an anchor** opens a list under it: a hint naming the object, the
  number of anchors in the whole world, then the anchors grouped by plane, the
  view's plane first and the others in id order, each with its layer and tile.
  At most 256 are listed; then "First 256 anchors shown" follows the real
  total. Ids are elided in the middle when a row is too narrow. The anchor the
  portal names already is marked and disabled. A row saves the change.
- **Target a tile in view** starts a pick step: the row reads "Click a tile
  in the view (Esc ends)" and the status line names the object. The next
  click on the view picks the tile under it through the exact cell mask,
  objects on it included, and saves a portal to that tile on the view's
  spatial layer; the object stays selected. A click that hits no tile keeps
  the step open; Esc or pressing the row again ends it.
- **Type a location** opens a one-line draft: `layer x y` for the object's
  own plane, or `plane layer x y`; spaces or commas separate the values. The
  plane must exist, the layer is a 32-bit integer and x and y are integers
  within plus or minus 2^53 - 1, as World accepts. An error (and a target
  where the portal already leads) keeps the draft open with its text. The shared text field edits the draft, by the same
  rules (see [Shared text field](#shared-text-field)).
- **Clear portal** saves its removal; disabled when there is none.

The written portal leaves `plane` out when the target is in the object's own
plane, as the format defaults it, and names it otherwise. Setting a portal on
an object without one is an absent `test` of `["portal"]` and a `set` that
adds the member at the end of the object; changing it is one `set` expecting
the committed portal's canonical JSON; clearing it is one `remove` expecting
it. World removes a last member with the separator before it, and a comment
between them goes with it; the rest of the file stays byte for byte.

An open list, pick step or typed draft is for one object and one World. It
ends with the next action of any kind (a choice, Undo, Redo, Reopen, another
selection, Clear, deleting the object), a click on the view outside a pick
step, Esc, another step or draft, and a mode switch, so none can act on an
object that changed or is gone. The rows are disabled while editing is
paused or the session is blocked.

The change's notes compare every object's portal before and after, so Undo and
Redo are described too: "gate_east now leads to anchor lookout (main, layer
0, (-2, 0)); it led to anchor arrival (main, layer 0, (7, 3)).", "gate_west
now has a portal to main, layer 0, (4, 3).", "gate_west no longer has a
portal; it led to main, layer 0, (4, 3).". World checks that a target plane
and a target anchor exist, but not that a location target has a map chunk or
ground, so the change's notes warn, never refuse, and the status line shows
the first warning after the change is saved:

- "Warning: gate_west's portal target is in a map chunk that does not exist;
  World does not check portal targets."
- "Warning: gate_west's portal target has no ground on the floor grid; World
  does not check portal targets." The grid is the one tiles are picked on when
  the view opens: the first grid the catalog grants terrain editing on, else
  the profile's first ground grid.
- "Warning: gate_west's portal leads to the tile the object stands on." (for
  anchor targets too).

A location on another plane or layer is checked the same way in the loaded
World, which holds every plane, and a note adds that the view cannot
show it.

Editing needs `"portal": true` on the `editing.objects` entry of the object's
prototype. It reaches the same objects as that entry's deletion and moves:
top-level objects of the active view (the catalog's plane and spatial layer,
inside the view bounds). The target may be anywhere. An entry without
`portal`, or with `false`, grants no portal editing and the object shows its
target only; a catalog without `editing.objects` loads and behaves as before.
The Session checks again whatever the window offered: the grant, that the
object is placed (not carried in an inventory) and in the view, the source
revision, that the target plane exists, that a
target anchor exists in that plane, and that the portal does not already
lead there; World's validation stands behind it, and a World refusal saves
nothing. Objects without a uid cannot be selected, so their portals
are not editable here; neither are carried objects' portals or those of
objects on other planes or layers. Creating a pair of portals in one step is
not offered: set each end on its own object.

### Placing objects

Choose Place in the toolbar or press P (a focused text draft keeps P for
itself). The sidebar lists the prototypes the catalog's `editing.objects`
entries grant, one row each, sorted by prototype id, with the chosen one
marked; entering Place mode chooses the first row when none is chosen, and
clicking a row (its thumbnail included) chooses it. Above them, first in
the list, the "Erase objects (brush)" row turns a press-drag into the
[area eraser](#erasing-objects) instead. Without any entry, Place
is disabled and P reports why. Click a tile, empty or not: the exact cell-reference mask
picks it, as in Terrain mode. One click is one World transaction with one
`object.insert` on that tile of the active view (the catalog's plane and
spatial layer, inside the view bounds), appended on top of the tile's
stack. The new object carries a new uid, the entry's render `layer` and the
field values of the entry's optional `defaults`; World validates it against
the profile schema before it is saved, and refuses it, writing
nothing, when the defaults do not satisfy the schema. Nothing can be placed
while editing is paused or the session is blocked. A prototype with a
catalog `facing` also gets the facing chosen for it, which R turns
([Facings and view rotation](#facings-and-view-rotation)), and one with
variants the look chosen for it, which V changes ([Looks](#looks)). The
hovered tile shows the object a click there would place, in its own art
and draw order, drawn at 70 %; nothing is written until the click.

A filter field sits at the top of the sidebar in Place mode, above the
scrolled rows. Click it, or press `/` (or keypad divide) in Place mode, to
focus it, then type; clicking always works, while `/` was only tested on
layouts where it needs no modifier. The palette keeps the prototypes whose
id contains the text, ignoring case, and its header counts the matches. Case is folded one character at a time with
Unicode's full lowercase mapping, without locale tailoring or context
(capital sigma always becomes σ, never final ς) and without normalization,
so a precomposed accent does not match a decomposed one; text still being
composed in an input method does not filter until it is committed. The field
takes the single-line rules of other inputs (control characters and U+2028
and U+2029 are refused) and holds at most 64 bytes of UTF-8. While it is
focused every key is text: P, Q, Delete and the pan and tool keys type
or edit, they do not act. Enter, or a click anywhere else, releases focus
and keeps the filter; the click also does what it normally does (a tile
click in Place mode places, a row click chooses, a toolbar click acts). Esc
clears the filter and releases focus. With the field
unfocused, Esc first clears a non-empty filter, and only the next Esc
does what it otherwise does (it drops a held copy). The filter is view state only: it is
bound to no selection or World revision, never creates a transaction, and
never changes what may be placed; while Erase objects is chosen it also
narrows what a stroke erases ([Erasing objects](#erasing-objects)). Under the filter field a pinned row, which
never scrolls and is not clickable, always names the chosen prototype in
full with its thumbnail, `Placing: crate`, so the choice stays visible when
the filter hides its palette row; it is dimmed while a blocked session
refuses placing. A hidden choice stays chosen and a tile click still places it; its
palette row is marked only while shown. When nothing matches, one neutral
"No prototype matches the filter." row stands in for the list. The filter
stays editable while editing is paused, when the rows are disabled as
before. Re-entering Place keeps the filter; switching to another tool clears
it, so Place opens with the whole palette. The shared
text field edits the filter, by the same rules (see [Shared text
field](#shared-text-field)).

Each palette row is 40 logical pixels tall, and starts with a thumbnail of
its prototype: the prototype's ready preview texture from the catalog, the
same resource the World view draws, fitted into a 36-pixel square with its
aspect ratio kept, centred and snapped to whole physical pixels. Thumbnails
are extra textured quads in the composed workspace scene and need no
renderer change. Only rows laid out in the sidebar get one, and rows are
laid out only when they fit whole, so a thumbnail never reaches the toolbar,
the status panel or the World view; scrolling never cuts one in half. They
are not pickable and are not in the World scene, so the exact semantic masks
used for selection, painting and placement are unchanged by them; a press
on a thumbnail is a press on its row. Disabled rows show a grey, faded
thumbnail.

The uid is `o.` followed by 128 random bits from the operating system in
lowercase base32 (26 characters), as the World format recommends, so uids
placed on different branches do not collide. One that already names an
object in the World is drawn again, a bounded number of times. The scripted
demonstration uses a fixed, seeded sequence instead, so its evidence is
reproducible.

The placement is saved at once. Its note names the prototype, the tile and
the new uid, and it warns, without refusing, when an object of the same
prototype already stands on the tile; the status line shows the warning,
or else the note. Saving retains one inverse recovery record first and
selects the new object. It is then an ordinary object of its prototype:
the same entry lets the author select, move, relabel and delete it. Undo
removes it with byte-exact source, and a placement that created a chunk
file is undone by deleting that file.

#### Erasing objects

Place mode's first row, "Erase objects (brush)", erases objects with the
brush, in any catalog with `editing.objects` (it is laid out with the
palette, so without any entry there is none). Choose it, then press on a
tile and drag: the tiles the brush covers are collected exactly as a
terrain stroke collects them (the same footprint, `[` and `]` for its size
and `B` for its shape, the same clipping to the view and the same 4,096
cell cap, "Brush limit reached."), and the release records one
`remove_objects` change, saved at once and undone with one Z
([docs/ENGINE.md](ENGINE.md#remove-objects),
[ADR 0018](../decisions/0018-remove-objects.md)). It removes every
top-level object of the view's plane and spatial layer on the covered
tiles whose prototype `editing.objects` grants, with its inventory;
objects the catalog does not grant stay, and so do objects of hidden
render layers, which are not drawn ([Layers](#layers)). (The engine removes objects
without a uid too, by tile and index, but the desktop's preview does not
open a World that holds one.)
No new key is needed: the row is the choice, as Terrain mode's Empty row
is, and the brush keys `[`, `]` and `B` apply in Place mode while it or a
[scatter](#scattering-objects) is chosen (elsewhere in Place mode they do
nothing).

While the row is chosen the brush rows are laid out below the palette,
no prototype row is marked, the favourites' star row reads "Star: erasing
is chosen", the pinned row reads "Erasing objects" (keeping its height) and the
status line
"Ready. Drag to erase the granted objects under the brush (square 1x1)."
A click no longer places. Choosing a prototype row or a catalog stamp
ends it, and the chosen prototype is chosen again; choosing it ends a
chosen stamp or a held copy, as a prototype row does. A finished Copy
area ends it too, since the copy becomes the chosen stamp.
Choosing or leaving Erase objects does not move the rows above the brush
rows, as choosing a prototype row does not: the pinned row keeps its
height and the favourites keep their rows. Only the rows that belong to the
chosen prototype come and go with it: its Look and Facing rows, and its
looks in the palette. The second press of a double click that then meets
another row chooses nothing
([ADR 0024](../decisions/0024-stack-picking.md)). Clearing a chosen stamp or
a held copy, or the scroll stopping at the end of a long list, can still
shift rows, as they do when switching between a stamp and a prototype.

**The palette filter narrows it.** With an empty filter the stroke records
`"protos": null`, every granted prototype. With text in the filter, it
records the palette's prototypes the filter keeps, exactly the rows it
shows (at most the palette's first 256), so typing `mark` erases only markers: the row reads
"Erase objects the filter matches", the pinned row "Erasing: marker" and
the status line "Ready. Drag to erase only marker under the brush (square
1x1): the filter's matches." The filter is read once, at the press. A
filter that keeps no granted prototype, or more than 64 (the engine's
limit for one action), erases nothing: the status line says why and a
press is refused with the same words.

**The preview is the dispatch.** While the drag runs, every covered tile
is marked in the brush preview's white, each tile the release would
remove objects from gets a red ringed mark above every tile and object
(placed like a sculpt mark), and the status line counts what would go,
from the engine's own plan (`Session::remove_objects_changes`, the code
the release runs):

- "Erasing objects on 9 tiles: 3 objects to remove (1 bush, 1 marker,
  1 stone); release to apply." Prototypes are counted in name order, at
  most 8 by name and the rest together; with a filter the head reads
  "Erasing objects on 2 tiles (only marker)".
- Objects the catalog does not grant are counted, never marked: ", 1 not
  granted stays".
- The line ends "Brush limit reached." once the brush reached its cell
  cap, and "Preview unavailable for this view." when the view cannot
  place the white tint (the red marks need nothing and still show).
- The engine's refusals, in its words: "Erasing objects on 2 tiles
  refused: object removal changes nothing: the covered tiles hold no
  object to remove." (and how many ungranted objects stay there, when any
  do); over the cap, "… refused: object removal refused: the covered
  tiles hold 1025 objects to remove, more than the 1024 one action
  removes; remove them in smaller areas." A refused release saves
  nothing, and its refusal is in the details like any other.
- The view: the brush is clipped to the view, so the engine's
  scope.outside_view never arises from a drag; in a view window outside
  the edit area a press is refused in the session's view-only words, as
  a placement is, and nothing is previewed.

After the release the status line gives the change's summary note, as for
every removal: "Changes saved. Removes 2 objects from 2 tiles: 1 gate,
1 marker. Freed uids gate_west, marker_2; do not reuse them for other
objects. Z undoes it." The details list the ungranted count and the
per-object warnings (inventory carried, portals and anchors that target a
cleared tile, freed uids). Esc during the drag abandons it and records
nothing; a press while it runs, a focus loss or a changed frame end it
the same way. Nothing can be erased while editing is paused or the
session is blocked, in the same words as a placement.

A frame captured while the drag runs has an `erase_preview` member: the
covered `cells`, the `protos` it records, `capped` when the brush limit
was reached, and either the plan (`removes`, `by_proto`, `ungranted` and
the `first` 8 tiles that lose objects) or `refused` with the engine's
words. No other frame has it, and the scripted demonstration does not
erase, so its frames show the new row in Place mode and nothing else.

To try it by hand on the neutral sample (no catalog change needed):
provision a copy, press P, choose "Erase objects (brush)" and drag from
tile (0, 3) to (1, 4) with a one-cell brush: the status line reads
"Erasing objects on 2 tiles: 2 objects to remove (1 gate, 1 marker);
release to apply.", and the release removes `gate_west` and `marker_2`.
Z brings both back.

#### Stamps

A catalog may name stamps, groups of objects put down together, in an
optional `editing.stamps` member next to the grants. Each is a `name` and
its `objects`, each a prototype and its `offset` `[dx, dy]` in plane tiles
from the tile the stamp is put down on (its anchor):

```json
"editing": {
  "objects": [{"proto": "crate", "layer": "item"}, {"proto": "lamp", "layer": "item"}],
  "stamps": [
    {"name": "camp", "objects": [
      {"proto": "crate", "offset": [0, 0]},
      {"proto": "lamp", "offset": [1, 0]},
      {"proto": "crate", "offset": [0, 1]}
    ]}
  ]
}
```

A `name` is a World identifier of at most 64 bytes, unique in the catalog.
A stamp holds 1 to 64 objects, in the order they are placed and stacked;
each `proto` must be granted by `editing.objects`, and each offset is two
integers from −4,095 to 4,095. Objects may repeat and two may share a
tile, as the engine allows. An object may name its [look](#looks) with
`mix` or `variant`, one its prototype has; without, it picks from the mix
`default`. A catalog holds at most 32 stamps. A catalog
that breaks any of these rules does not load, and its message names the
stamp and the object ("stamp camp object 2: stamp prototype is not
granted by editing.objects"); `lint` reports it as `catalog.invalid` with
that message, and warns (`catalog.stamp_unplaceable`) about a stamp that
no tile of the view can anchor with every object inside the view, in any
turn, which can never be put down whole ([lint findings](CLI.md#lint-findings)).
That is a stamp too wide or too tall for the view, or one whose objects lie
too far from the anchor: one crate at `[8, 0]` never fits an 8-wide view. The
member is the same in catalog formats 1 and 2: optional members may be
added within a version ([ADR 0004](../decisions/0004-project-art-in-the-preview.md)).
A catalog without it loads and behaves exactly as before, and an editor
from before stamps refuses a catalog that has it, as it refuses any
`editing` member it does not know ("unknown or missing catalog key"). The
`catalog` command and the MCP catalog tool do not list stamps; an agent
places a stamp with `place_objects` and its own objects
([MCP editing](MCP-EDITING.md)). The neutral sample has no stamps. The
choices behind the form and the keys are in
[ADR 0010](../decisions/0010-catalog-stamps.md).

In Place mode the sidebar lists the stamps after the prototypes, under
"Stamps: R turns, M mirrors", one row per stamp in name order with its
count first ("3 objects: camp"), so a long name is cut, never the count. The palette filter keeps the stamps whose name
matches, by the prototypes' rule, and the header then counts them
("Stamps: 1 of 3 match"). Choosing a stamp makes a tile click put the
whole stamp down instead of one prototype; choosing a prototype row goes
back to single objects. The pinned row under the filter then reads
"Stamping 3 objects: camp", and under it two buttons show and change the
layout: "Turn: 90°  R" and "Mirror: on  M". Choosing another stamp starts
it in its catalog layout; the chosen stamp and its layout stay chosen
across modes, as the prototype does. Stamps cannot be favourites yet: while a stamp is
chosen the favourites' star row reads "Star: a stamp is chosen" and is
disabled, and no favourite prototype row is marked. A favourite prototype
row then chooses its prototype and ends the stamp, as the catalog row
does.

**R and M** move the offsets, never an object's art, by one convention in
plane tiles about the anchor:

- **M flips** the layout left to right on screen, across the screen's
  vertical through the anchor. Top-down that is the anchor's column, the
  plane's `y` axis: `[dx, dy]` becomes `[-dx, dy]`. An isometric view draws
  `+x` down-right and `+y` down-left, so there `[dx, dy]` becomes
  `[dy, dx]`.
- **R turns** it a quarter turn clockwise: `[dx, dy]` becomes `[-dy, dx]`,
  so `+x` goes to `+y`. Both projections draw `+y` a quarter turn clockwise
  from `+x` (top-down: right, then down; isometric: down-right, then
  down-left), so the turn is clockwise on screen.
- Each key acts on the layout as it is shown. Four R or two M give the
  catalog layout back, and the keys reach the eight turns and mirrors of the
  square. The buttons show the state as a turn applied after an optional
  mirror, as the view shows it, so the same keys read the same in both
  projections: R then M reads "Turn: 270°" and "Mirror: on".

R and M turn and mirror only with a stamp chosen in Place mode; otherwise
R is Reopen and M does nothing, as before. To reach Reopen while
stamping, choose a prototype row or switch mode. In a blocked session (an
uncertain publication) nothing can be placed, so R keeps its old meaning,
Reopen, even with a stamp chosen; Reopen re-inspects the source but does
not unblock the session. M does nothing there, and the Turn and Mirror
buttons are disabled. A focused text draft or palette
filter takes R and M as text. A road is drawn only in Terrain mode, so a
stamp control is never laid out while one is drawn; its fence refuses them
all the same. R and M touch no World, so they work while editing is
paused. While a portal tile pick is open the next
click picks the portal's target, so no stamp is previewed or promised
then.

Over the map the stamp's preview follows the pointer: the tile of every
object a click would put down is marked in the brush preview's white, the
same copies of the exact cell quads, and the status line says where and how
many ("Stamp camp at (3, 2): 3 objects; click to place."). Objects that
would land outside the view are not drawn and are counted instead ("Stamp
camp at (7, 5): 2 of 3 objects outside the view."). The preview is the
click's own action, so the marked tiles are exactly the recorded ones.

A click saves one `place_objects` change anchored on the clicked tile,
with the turned and mirrored offsets ([ENGINE.md](ENGINE.md#stamps)), at
once like any edit: one transaction, one undo step, the same uids and
bytes as the same objects placed by an agent. Every refusal and warning is
the engine's, in its own words: a stamp that reaches outside the view is
refused whole and saves nothing; one whose objects land on occupied tiles
is saved, and the status line shows the engine's warning. In a blocked
session the rows are disabled, the pinned row is dimmed and a click saves
nothing, and while editing is paused nothing is previewed and a click is
refused with the pause's reason, as for a prototype. A saved stamp leaves
the selection as it was.

To try it by hand on a temporary copy of the neutral sample (the sample
itself has no stamps): copy `crates/tilewright-editor-testkit/fixtures/prototype-neutral`
somewhere outside the checkout, add the `stamps` member above to the copy's
`preview.jsonc` `editing` section (its `objects` already grant crate and
lamp), and provision the copy. In Place mode choose "3 objects: camp",
hover the map and press R and M to watch the marked tiles turn and flip,
click a tile, read the status line and the notes below it, then Undo.

#### Copying an area

Objects already on the map can be copied and stamped elsewhere, in any
catalog with `editing.objects` and no `editing.stamps` needed. In Place
mode press **C** (Copy area): the status line reads "Copy area: press on
a tile and drag across the objects to copy; Esc stops." Press on a tile,
drag to the opposite corner and release: the rectangle between the two
tiles, both included, is marked in the brush preview's white while it is
dragged, and the status line counts what release would copy ("Copy (0, 2)
to (3, 4), 4 x 3 tiles: 3 objects; release to copy."). A press and
release on one tile copies that tile. C again, or Esc, stops without
copying; so does a mode change, and opening a portal step (C in turn ends
an open portal step, so a press is never both). C is Place mode's own key:
elsewhere it does nothing, and a focused text draft or palette filter
takes it as text; Ctrl or Cmd with C never arms it.

What a copy holds:

- **The rectangle is clipped to the view.** Its corners are tiles of the
  view (the catalog's plane, spatial layer and bounds), picked through the
  exact cell mask; when the pointer leaves the map, or crosses map pixels
  that show no tile, the corner stays on the last tile it was over. A
  press that hits no tile starts nothing.
- **Which objects count:** every top-level object placed on a tile of the
  rectangle, on the view's plane and spatial layer. Objects of other
  layers or planes, carried (inventory) objects and anything outside the
  view never count, nor do objects of hidden render layers, which are not
  drawn: they are left out and counted ([Layers](#layers)).
- **Order and anchor:** the objects are listed tile by tile, row by row
  (`y`, then `x`), and on one tile in its stacking order, so each tile's
  stack comes out as it was. The rectangle's tile with the smallest `x`
  and `y` (top-left top-down, the top corner in an isometric view) is the
  anchor: each object's offset is from it, and a click puts that tile of
  the copy on the clicked tile.
- **Prototype, position and look only.** The copy records each object's
  prototype and offset, and the [look](#looks) it names, never its uid, its
  field values, its render layer, `sub_layer` or `z`, or its portal. Every object a stamped copy puts down
  is new: a new uid, the grant's render `layer` and the grant's `defaults`,
  exactly what one Place click of that prototype and look writes, without the
  [facing](#facings-and-view-rotation) a click may add.
- **1 to 64 objects.** A rectangle with no object, more than 64 (the
  engine's limit), or
  any prototype `editing.objects` does not grant
  copies nothing: the status line says so while it is dragged ("…: 65
  objects, more than 64; release copies nothing.", "…: not granted:
  marker; release copies nothing."), and the release is refused with the
  reason in the details ("Nothing copied: Place cannot put down marker
  (not granted by editing.objects)."). The earlier copy or choice stays,
  and Copy area stays armed for another rectangle. Grants cannot change
  within a session, so a copy with an ungranted prototype could never be
  stamped; refusing the copy says so once, before any click, instead of on
  every click.
- Nothing can be copied while editing is paused or the session is
  blocked: a press is refused with the reason, and a release whose drag
  saw one of them arise copies nothing and says why ("Nothing copied:
  editing became unavailable during the drag; copy again."). So a copy is always of the
  committed World as shown. A focus loss in the middle of a drag ends it
  as it ends a brush stroke, copying nothing ("Copy area interrupted: the
  window lost focus, so nothing was copied."); a press while dragging
  (a missed release) copies, and a press on a control then also does what
  the control does. Copying writes nothing and records nothing.

The copy is the session's clipboard and lives only in its tool state: it
is never saved, and a new session starts without one. After a copy it is
the chosen stamp. The pinned row reads "Copied 3 objects", with the Turn
and Mirror buttons under it, and under those two more buttons, "Copy area
C" and "Drop copy  Esc" (laid out only while Copy area is armed or a copy
is held, so a session that never copies looks exactly as before). From
here it behaves exactly like a catalog stamp, through the same code: R and
M turn and mirror it by the same convention, starting from the layout as
copied; the hover marks the tiles a click would fill and the status line
says "Stamp the copy at (4, 1): 3 objects; click to place."; a click
saves one `place_objects` change, with the engine's own refusals and
warnings; Undo and the recorded step are those of any stamp, and the copy
stays chosen for the next click.
Choosing a prototype row or a catalog stamp replaces the copy, and a new
copy replaces a chosen catalog stamp. Esc drops the copy, as does the
Drop copy button; Place mode then puts down the chosen prototype
again. Esc's order is: a focused field, a running stroke or road, an open
portal step, Copy area, a non-empty palette filter, then the copy. While a copy is held the favourites' star row is disabled as for
a catalog stamp. The road fence refuses Copy area and Drop copy, and in a
blocked session Copy area is inert and its button disabled; Drop copy
still drops the session's own copy. The choices behind these rules are in
[ADR 0010](../decisions/0010-catalog-stamps.md#capture-from-the-map).

To try it by hand on the neutral sample (no catalog change needed):
provision a copy, press P, then C, and drag from tile (0, 2) to tile
(3, 4): "Copied 3 objects" (the two markers and the west gate). Hover the
map, press R and M, click a tile: three new objects are saved, with no
label and no portal. Undo, then press Esc to drop the copy.

Every edit, Undo and Redo is saved at once: the exact inverse is retained
before World publication, and a refused one publishes nothing. Undo and Redo
are World transactions published through the same path. Valid semantic
selections survive a saved change. Enter waits until the current frame has
been presented. An uncertain applied/durable/cleaned result blocks further
editing and preserves its record, the change it tried to publish included.
Reopen is explicit inspection/reload, never blind recovery or retry.

Some views cannot be drawn: steep heights under isometric ground art taller
than its diamond, for example, cannot be bent at a high zoom, and the
renderer refuses the whole view. A zoom or pan into such a view is refused:
the view stays at its last good zoom and position, the status line says
"Cannot zoom in: this view cannot be drawn." (or zoom out, or pan there),
the details say the view stayed where it was and give the renderer's
reason, and editing continues. A later refused input's notice replaces that
line; the next zoom, pan or control clears it.

Rendering can still pause editing, and the status line and the details say
which of three causes it is and how it ends. An edit whose result cannot be drawn at the current view is refused before it is
saved ("Change refused: it cannot be drawn at this view, so nothing was
saved.", see [Height range](#height-range)), so a saved change never
pauses editing at the view it was made at. When the session's World itself
cannot be drawn at the current view ("Editing paused: this view cannot be
drawn."), zooming out or panning rebuilds the frame; while paused, zoom and pan steps are kept even when their view
does not draw either, so stepping out one key at a time works. When the
session's catalog or its art changed on disk ("Editing paused: catalog or
art files changed."), editing resumes only when the files match what the
session loaded again: put them back, then zoom or pan once to check again
(nothing checks them on its own); otherwise quit and start a new session.
When the frame could not be composed or shown ("Editing paused: the frame
could not be shown."), the next zoom or pan tries again. Every other
action, Undo, Redo, Reopen and map clicks included, is refused with the
pause's reason ("rendering blocked editing: ..."); so are opening a text
draft and Apply or Enter in an open one, which keeps its text. The first rebuild that succeeds ends the pause and says "The view can be drawn again. Editing is possible again." The window title reads
"editing paused" meanwhile. This is separate from a blocked session (an
uncertain publication), which only Reopen ends. There a tool edit (a click
that places, paints or fills, a stroke's release, which ends the stroke, the arrow-key nudge, Delete),
opening a text draft, and Apply or Enter in an open one (which keeps its
text) are refused in dispatch's words, "session blocked: inspect recovery and
reopen explicitly"; Undo and Redo are refused too. A press or release of an armed Copy area keeps its
own words, "Nothing copied: editing is blocked, so nothing can be copied or
placed.", and Grade road says
it as above. A pause still speaks first.

The first external-map edit moves an eligible UID-bearing top-level object only
when its original block has one existing `x` and `y`, within original bounds.
Same-chunk coordinate changes use guarded generic World path transactions to
preserve source object order. Cross-chunk relocation still uses World's
`object.move` and may exceed the adapter's export allowlist; the exporter refuses
unsupported structural/order changes. Other fields, ordering and bytes are
preserved by the adapter's checked export.
The neutral sample also exposes a typed field and terrain paint operation.
External-map floors remain objects; no generic terrain capability is inferred.

Export is a separate explicit toolkit CLI operation on committed World data.
A blocked session's unpublished change is never export input. Keep the original content tree read-only
and export into a new task-owned output. See the adapter's own usage and tests
for its manifest/stale-source/unsupported-edit rejection contract.

#### Scattering objects

A brush can spread objects over the ground: trees in a wood, stones on a
field. In Place mode choose "Scatter with the brush" under the chosen
prototype, which scatters it with its chosen [look](#looks), or one of the
catalog's scatters under "Scatters: drag places". A catalog names them in an
optional `editing.scatters`:

```jsonc
"scatters": [
  {"name": "field",
   "entries": [{"proto": "stone", "weight": 2}, {"proto": "bush", "weight": 1}],
   "density": 100, "distance": 2,
   "ground": {"grid": "floor", "values": ["grass"]}}
]
```

- **`entries`**: 1 to 32 prototypes the catalog grants in
  `editing.objects`. One with weight 2 comes twice as often as one with
  weight 1. `mix` or `variant` gives the entry's look.
- **`density`**: how many of 1,000 tiles are drawn for an object, 1 to
  1,000. **`distance`**: the least distance between two objects in tiles, 1
  to 16: at 1 neighbours may touch, at 2 the eight tiles around stay free.
  The distance also keeps drawn tiles free, so a high density with a wide
  distance places fewer than the density says.
- **`ground`**, optional: the ground values objects may stand on, to keep
  them off water for example.

A catalog holds at most 32 scatters, each name 1 to 64 bytes and once.
Anything else refuses the catalog when it loads. Like stamps, scatters are
not in the `catalog` report.

With a scatter chosen the pinned row reads "Scattering: field", the brush
rows and keys work as in Terrain mode, and the rows below them make the
scatter thinner or denser and bring the objects closer together or further
apart. A prototype starts at 20 % and a distance of 2.

Press and drag to cover tiles. They are marked, and the objects the release
will place are shown in their own art; the status line counts them and says
how many drawn tiles stay free because they are blocked or too near an
object of the same kinds. A tile is blocked when an object covers it, when
it has no ground, or when its ground is not in `ground`; the editor knows
no other kind of blocked tile. The release saves one `scatter_objects`
change, undone with one Z. Every stroke has a new pattern, and a second
stroke over the same ground fills gaps without crowding. Esc drops the
stroke. More than 1,024 objects in one stroke are refused; nothing is
placed then. On a hidden layer nothing is scattered.

Choosing a prototype, a stamp or Erase objects ends it, and so does a
finished copy; Esc from Copy area goes back to it. The rule is in
[ENGINE.md](ENGINE.md#scatter-objects) and [ADR 0026](../decisions/0026-scatter-objects.md).

### Moving view window

The catalog's `view.bounds` is where a session starts: the active view, of
at most 4,096 tiles, that is drawn, picked and edited. Windows of that size
tile the plane from it, and the one under the camera's centre is the active
view ([ADR 0011](../decisions/0011-view-window-and-edit-area.md)). WASD pans
the camera one tile; while the centre's tile stays in the window nothing
else changes, and when it crosses into the next window the view moves there.
The placement depends only on where the camera is, so panning back over the
catalog's view always shows exactly that view again. Everything scoped to
the active view (drawing, picking, grants, selection and the overlays)
follows it; a selected tile outside the
new window is no longer selected.

**Edit area.** Changes are prepared only while the window lies in the
catalog's edit area: by default the catalog's own `view.bounds`, so a
catalog without the setting edits exactly where it always did, and every
other window only shows the world. The optional `editing.area` member
widens it: `"plane"` lets every window of the view's plane and spatial
layer edit, and a rectangle `[x, y, width, height]`, which must hold the
catalog's view and lie on the window grid (its corner a whole number of
views from the view's, its size whole views; otherwise the catalog is
refused), lets the windows inside it edit. Outside the area the status line
says "View only: outside the edit area. Pan back to edit; Undo and Redo
still work.", the controls that would prepare a change are disabled, and
such an action is refused ("outside the edit area: this view only shows
the world; pan back to edit"); selection, Undo, Redo and Reopen still
work. The area decides which windows may edit, not which
targets: from an editable window, a per-uid field edit still reaches its
object wherever it is, and zone management and anchor deletion the whole
plane. The member is the same in catalog formats 1 and 2:
optional members may be added within a version, and an editor from before it
refuses a catalog that has it. The sandbox's view is always the catalog's,
so agents edit under the same rule. Frame records of a window other than the
catalog's view carry a `view` member (plane, layer, bounds, `editable`).

**When it stays.** The window does not move while a road is drawn or
while a Copy area is dragged; a pan then moves the camera only up to the
window's edge, so the camera's centre is always over the window and only a
pan moves it. A pan stopped there says why: "The view stays here while a
road is drawn: Enter builds it, Esc drops it." (or "The view stays here
while an area is copied: release the drag to move on."). A
pan ends a stroke, a draft or a portal step, as it always did, and then the
window moves. A zoom keeps it. A pan whose window cannot be drawn is
refused whole: the camera, the window as it was before the pan and the
selection go back, and every other pan and zoom still works. Copy area
works in a view-only window too: copying prepares nothing. The scripted
demonstration
does not pan, so its frames do not change.

### Layers

Imported worlds often carry objects on render layers that only editors
show, such as system markers, drawn over the art. The sidebar's Layers row
shows and hides each render layer of the World profile in the view
([ADR 0021](../decisions/0021-sprite-display.md), E3). Hiding is view
state only: it lasts for the session, is never written to the World, its
catalog or any file, and each window starts with every layer shown. One
rule holds throughout: what is shown is what is edited.

- **Rows.** The Layers row sits with the other view toggles, right after
  the height toggle, in every mode: "Layers: all shown", or "Layers: 1 of
  3 hidden". A click lists one row per render layer below it, in the
  profile's order, "floor: shown" or "floor: hidden", lit while the layer
  is shown, and a second click folds them. A click on a layer's row hides
  or shows it. There is no key: every free letter is taken. In an
  isometric world the View row follows the Layers rows
  ([Facings and view rotation](#facings-and-view-rotation)), and then,
  while the catalog animates, the playback rows ([Animation](#animation)).
  The rows
  scroll with the toggles above them. While a road is drawn they still
  work and keep the road, and a toggle keeps an open text draft and a
  portal step too: the view is drawn again as after a resize.
- **What hiding does.** A hidden ground layer draws none of its terrain
  cells, and a hidden render layer none of its placed objects; neither is
  picked, so a click in Select mode reaches what is drawn below. Everything
  else is drawn and ordered as with every layer shown, and showing the
  layer again draws exactly the frame from before (tested). Portal badges
  leave out objects of hidden layers; anchor badges stay. The cell grid
  that Terrain, Zone, Sculpt and Anchor mode select tiles on, and Place
  mode aims at, is not art and stays, so a tile can still be selected in
  those modes with its ground layer hidden; the result preview's ghosts
  of derived tiles on a hidden layer are left out.
- **Status lines.** A click on a layer's row says "Layer item hidden: it
  is not drawn or picked until shown again." or "Layer item shown." on the
  status line; while any layer is hidden the details below it say "Hidden
  layers, not drawn or picked: floor, item. The Layers row lists them to
  show.", in the profile's order. A view that cannot be drawn with the
  layer shown keeps it hidden and says why.
- **Selection.** Hiding the layer of the selected object, or the ground
  layer of the selected cell, clears the selection.
- **Placing and painting on a hidden layer are refused.** An edit that
  would write to a hidden layer is refused before anything is prepared,
  and nothing is saved: placing an object, a stamp or a copy any of whose
  prototypes' grant puts it on a hidden render layer, and painting,
  filling, replacing, scattering or drawing a road on a hidden ground
  layer. The details say "Layer item is hidden: show it in the sidebar's
  Layers list to edit it. Nothing was saved." The status line says so
  before any click or stroke: "Layer item is hidden: show it in the Layers
  list to place bush." (or "to stamp camp."), and in Terrain mode on a
  hidden grid "Layer floor is hidden: show it in the Layers list to paint
  it." The layer is never shown by itself, so nothing appears that the
  person did not ask for.
- **Erasing and copying leave hidden objects out.** An area erase
  removes only the objects that are drawn: granted objects of hidden
  layers stay, the drag's status line counts them (", 1 on a hidden layer
  stays") and so does the saved change's note ("1 object on a skipped layer
  stays: skip_layers names its layer."); the preview and the
  release share one plan, so they always agree. The recorded change names
  the layers it skipped (`skip_layers`), so it removes the same objects
  wherever it is dispatched again. A copy of an area
  leaves the objects of hidden layers out too, and Place mode's status
  line says how many: "2 objects on hidden layers left out."
- **Undo and Redo may change a hidden layer.** They are never refused:
  they restore what was saved. When a step changes what a hidden layer
  holds, the status line adds "It changed a hidden layer: the Layers list
  shows it." Heights, zones and anchors write no render layer and are not
  refused. Every change is checked drawable with every layer shown, so
  hiding layers never lets a change be saved that could not be drawn once
  they are shown again.
- **CLI and MCP.** `render --hide-layers NAME[,NAME...]`
  ([docs/CLI.md](CLI.md#render)) and the MCP `render` tool's
  `hidden_layers` ([docs/MCP.md](MCP.md#tools)) draw the same way; `lint`
  is unaffected.
- **Evidence.** The scripted demonstration hides no layer, so its World
  pixels and frame records are unchanged; its frames show the folded
  Layers row after the height toggle, and every sidebar row below it one
  row lower.

## Placeholder art

A prototype in the view that the catalog does not map no longer stops the
view from being prepared
([ADR 0021](../decisions/0021-sprite-display.md)). The preview draws it
with placeholder art the editor generates (MIT, nobody's art): a grey
checker with a dark rim. Terrain gets the tile's own shape, a diamond in
isometric and a square top-down; a placed object gets an upright card
half a tile wide and a tile tall, anchored as standing art is, at the
bottom centre of its tile. It is drawn, sorted and picked by the shared
renderer like any other art, so selecting, moving, field edits and
deletion work on it as on mapped objects; only the per-prototype grants
(`editing.objects`, terrain values, stamps, road styles) still need a
mapped prototype, as before.

Each prepared view with placeholder art gives one finding,
`preview.placeholder-art`: how many objects and terrain tiles it drew,
how many distinct prototypes they use, and the first 8 of those
prototypes in byte order, then "and N more". For example: "The catalog
maps no art for 2 prototypes in the view, so placeholder art draws 1
object and 2 terrain tiles: grass, marker." The desktop prints it with
the other diagnostics; `render` (CLI and MCP) lists it in the report's
`diagnostics`; `lint` reports it as a warning for the view the desktop
opens ([docs/CLI.md](CLI.md#lint-findings)). A catalog with no prototypes at all
still loads and draws everything with placeholder art.

**Broken art.** A mapped prototype whose art file is missing, cannot be
read, or does not match its catalog entry (its SHA-256 or its ATX1 size)
is drawn with the same placeholder art, with the anchor its entry gives,
and never refuses the view. The desktop loads art when a view or a palette row first
needs it ([below](#large-sprite-libraries)), so it finds this then, not
when the world opens. Each prepared view with broken art gives one
diagnostic, `preview.broken-art`: how many art files, how many objects
and terrain tiles they draw, and the first 8 paths in byte order, each
with its reason. For example: "1 art file the view draws cannot be used,
so placeholder art draws 1 object: preview-assets/crate.atx1 (its SHA-256
differs from the catalog's)." The reasons are fixed words: it is missing,
it is a link, it cannot be read, it is over its byte limit (the size its
entry gives), it is not a valid ATX1 image, its size differs from the
catalog's, its SHA-256 differs from the catalog's. A broken file is not
read again; fixing it is a change on disk, so the next check before an
edit refuses the edit with "reopen required": reopen the world to see the
fixed art. Art that changes on disk
after it was unloaded is not checked until it is shown again, and then
shows as broken art: the trade-off of loading art on demand. A palette
row whose art is broken shows no thumbnail.
`lint` (CLI and MCP) checks every art file of the catalog, whatever a
view draws, and reports `catalog.broken_art`, a warning, so a lint run in
CI catches bad art anywhere ([docs/CLI.md](CLI.md#lint-findings)).

A mapped terrain prototype whose resource is not anchored `ground`, an
object with no render layer and an object without a uid still refuse the
view, with their own messages: those are mistakes in the catalog or the
world, not missing art.

## Large sprite libraries

A catalog lists every resource and prototype it maps, up to 16,384 of each
and 8 MiB of text, and every entry is checked when the world opens: its
path, license, digest and size. Its art is read later, as it is needed
([ADR 0021](../decisions/0021-sprite-display.md)):

- A catalog whose art fits the 64 MiB budget for loaded art whole is read
  whole when the world opens, as before.
- A larger catalog reads none at open. Preparing a view reads, hashes and
  checks the art that view draws, keeps it loaded and reserves it until the
  next view; the palette loads the art of the rows it shows, for their
  thumbnails, in the room the view leaves. When the loaded art would pass
  64 MiB, the art used least recently is unloaded first, never the view's
  for a thumbnail. Whatever a frame draws it holds itself, so unloading
  never takes art from a frame on screen.
- A view whose art alone passes the budget is refused, with a message that
  gives both sizes in KiB.
- The check before every edit, pick and publication rereads the art
  loaded now (normally including the current view's) and the broken art,
  not the whole library. If loaded art changed on disk, or a broken file
  now reads differently, the edit is refused with "preview resource
  changed: ...; reopen required". (A file that is missing, a link, over
  its limit or unreadable records nothing read, so a change among those
  is not noticed.)

On the machine ADR 0021 names, a
10,000-sprite library (381 MB of art) opens in about 55 ms, loads its
catalog in 30 ms, draws a view of 1,024 distinct sprites (49 MB of art)
in 54 ms the first time and 2 ms after, and checks it before an edit in
about 30 ms; the editor's memory stays about 82 MB.

## Sprite placement

A catalog prototype entry may set three optional members, in either
catalog format
([ADR 0021](../decisions/0021-sprite-display.md)). Each is read strictly;
a value out of its range, the wrong type or a member that does not apply
refuses the catalog when it loads, with a message that names the
prototype, and `lint` reports that as the catalog's load error.

```jsonc
{"proto": "tower", "resource": "tower", "anchor": "standing",
 "pivot": [24, 90], "scale": 0.5, "footprint": [2, 2]}
```

- **`pivot: [x, y]`**, standing art only: the foot point, in the image's
  own pixels from its top left corner, that sits on the object's tile.
  Each coordinate is a number from -8,192 to 8,192 (fractions allowed; a
  point outside the image hangs the art away from its tile). Left out, it
  is the bottom centre, `[width / 2, height]`, as before. The renderer
  puts art's bottom centre on the foot, scales it about that point and
  moves it by an offset it does not scale, so the preview gives the
  renderer the offset `[(width / 2 - x) × scale, (height - y) × scale]`.
- **`scale`**, standing art only: a number from 1/64 to 16, the same
  along both axes. Left out, it is 1. The pivot stays on the foot at every
  scale. The art's larger side times its scale (1 when left out) must
  be at most 8,191 pixels, the renderer's largest quad at zoom 1, or the
  catalog is refused (ground is checked unscaled: isometric ground art at
  its own size, top-down ground across its footprint's tiles); `lint` warns
  (`catalog.oversized_art`) about standing art past
  that at the largest zoom, 8, since views that draw it cannot be shown
  there.
- **`footprint: [w, h]`**: the tiles the object covers along x and y,
  integers from 1 to 64, from its head tile, the minimum corner, as the
  renderer counts them. Left out, it is `[1, 1]`. Standing art stands at
  the front of its footprint (the front corner in isometric views, the
  middle of the front edge top-down) and sorts by its front tile, so a
  2 × 2 building draws in front of the art behind it and behind the art
  in front of it. Top-down ground covers its footprint. Isometric ground
  covers exactly one tile: a ground entry with another footprint is
  refused in an isometric world. Terrain draws one tile per cell; the
  footprint is for placed objects.

`pivot` and `scale` are refused on a `ground` entry: the renderer draws
ground on its tile with no offset or scale, and refuses either rather
than ignoring it. Any other member is refused, as before.

**The editing tools still reason by head tile.** Moving, erasing,
removing, stamps, the edit area and "in the view" all use an object's
`at`, its head tile, whatever its footprint; footprint-aware tools are a
later choice. Picking follows what is drawn, so a click on any of the
art selects the object.

**Culling by what is drawn.** A view draws every placed object whose
footprint meets its tiles or whose art's rectangle overlaps the area those
tiles cover on screen, not only the objects whose head tile lies in the
view. Tall art standing just below or right of an isometric view, or
a footprint that starts before the view, therefore still draws, whole.
Art that only touches the view's edge is not drawn: it would cover no
pixel of the view. The object's own tile height and `z` count,
and so do the heights of the view's own tiles. The search for such
objects looks beyond the view as far as the catalog's largest footprint
and its tallest and widest art reach, and as far again as the heights and
`z` within 256 tiles of the view can lift art, at most 256 tiles on each
side, so it stays
bounded; art that reaches further than that is drawn only when its head
tile is within those 256 tiles. A ground object is drawn only when its
head tile lies in the view's height field, where the preview knows the
ground's heights: the view and one tile around it, and top-down also as
far left and up as the catalog's largest ground footprint reaches, so a
rug covering the view's first tiles stays drawn as the view moves.
Terrain is still drawn for the view's tiles only. When a `render` region's
image would be too large only because of art from outside the region, the
refusal says so with the number of those objects and the first two of
their head tiles: "The region's own tiles fit, but art of 3 object(s) from
outside it reaches in and is drawn whole, from tiles (0, 250) and
others." An object drawn this way is selected as any
other, but the per-prototype grants (`editing.objects`) treat it as
outside the view, since its head tile is; per-uid grants apply to it as
anywhere.

**Ground with a `z`.** A placed object whose art is anchored `ground` and
whose `z` is not 0 no longer stops the view: the renderer draws ground on
its tile and refuses a lift, so the preview draws it at its tile's
height, ignores `z`, and reports one `preview.ground-z-ignored` warning
with the count (`lint` reports it for the view the desktop opens).
Standing art keeps its `z`.

**Ground at its own size.** Isometric flat ground is already drawn at the
art's own pixel size, never stretched to the diamond: the art is centred
on the diamond horizontally, with its bottom `(tile_height - 1) / 2` pixels
below the diamond's centre. So 48 × 23 art on a 48 × 24 tile draws 48 × 23,
its bottom row where full-size art's is and its top row one pixel lower. Bent ground (on uneven
heights) is fitted to the tile's corners instead. Top-down ground is
stretched to its tile, or its footprint. There is no catalog member for
this.

**Render-layer order.** A profile may order render layers before its
ground layers, as the World FORMAT example does with a `sys` layer first.
The preview draws them as it draws a profile whose ground layers come
first: the ground layers are drawn as ground (top-down, in the ground pass
before everything else), and every other render layer after them, each in
the profile's order. A standing object on a `sys` layer stands over its
floor and is picked as any other. Before this, the preview refused any
view of a profile whose ground layers were not the first render layers.

## Facings and view rotation

A prototype may have art for several directions. The World stores an
object's direction in a profile object field, and a catalog prototype
entry may name that field and map its values to art with an optional
`facing` member, in either catalog format
([ADR 0022](../decisions/0022-facings.md)). Nothing changes in the World
format; the field is ordinary data that the inspector, `SetField` and MCP
already edit.

```jsonc
{"proto": "chair", "resource": "chair_s", "anchor": "standing",
 "facing": {"field": "facing",
            "resources": {"n": "chair_n", "e": "chair_e", "s": "chair_s", "w": "chair_w"},
            "order": ["n", "e", "s", "w"]}}
```

- **`field`**: a profile object field of type `string` with `values`.
- **`resources`**: 1 to 64 of the field's values, each mapped to a
  catalog resource. Every facing's art shares the entry's anchor, pivot,
  scale and footprint, and is checked as the entry's own art is.
- **`order`**, optional: 2 to 64 distinct values of the field, listed
  clockwise: 4 or 8 values evenly spaced around a full turn, or 2 values forming an axis pair (90° apart); other counts never turn with the view. Its values need not all have art. Place writes only
  values the member names (in `order` or mapped); other field values need
  a field edit.
- Anything else, a field that is not a string with values, a value that is
  not one of the field's, or a resource the catalog does not declare,
  refuses the catalog when it loads, with a message naming the prototype.

**What an object draws.** An object of such a prototype draws the art of
its field's value. With no value, a value that is not a string, or a value
without art, it draws the entry's own `resource`, and the view gives one
`preview.facing-default` warning with the count: "2 placed objects have no
art for their facing as shown; the preview draws their prototype's
default art." `lint` reports it for the view the desktop opens.

**Placing with a facing.** With such a prototype chosen in Place mode, a
"Facing: n  R" row sits under the placing row, and the status line says
"Ready. Click a tile to place chair facing n (R turns it)." R, or a click
on the row, turns the facing one step clockwise: the next value of
`order`, or without `order` the next mapped value in byte order. The
facing starts at the grant's default for the field when the member offers
it, else at the first value, and choosing the same prototype again keeps
it. When the grant has no default, the profile does not require the field
and the chosen [look](#looks) sets it, on some tiles at least, the row says
"Facing: from its look  R" and a click writes no facing, so each object
faces as its variant says, until R turns it; a full round of R leaves it to
the look again. Otherwise a tile click writes the facing into the new
object with the insert: one change, one Undo. R keeps meaning Reopen everywhere else, with a
stamp chosen it turns the stamp, and in a blocked session it is Reopen.
To turn an object already placed, edit its field in the inspector where
the grant lists the field. Stamps and copies place their objects with the
grant's defaults and never turn facings
([ADR 0010](../decisions/0010-catalog-stamps.md)).

**Turning the view.** In an isometric world the sidebar's View row,
"View: turned 0°", right after the Layers rows, turns the view a quarter
turn clockwise per click, and the fourth click turns it back; there is no
key. The status line says the new turn: "View turned 90° clockwise.
Nothing is written; the View row turns it on." It is view state only:
nothing is written, and each session starts at 0°. The preview turns the
plane before the shared renderer projects it, so draw order, height
bending, culling, footprints and picking all follow, with no renderer
change; ground art and each object's own art are drawn as they are.

- **Facings turn with the view** when `order` lists 4 or 8 values evenly
  spaced around a full turn: an object facing `n` in a view turned 90°
  shows its `e` art, so you see the side that now faces you. An `order` of
  2 values forming an axis pair (90° apart), such as `["ns", "ew"]`, swaps
  on every quarter turn. Any
  other count, or no `order`, draws each object with its stored value's
  art in every view. While the view is turned the Facing row says how it
  shows the next placement: "Facing: n (seen as e)  R". `lint` warns
  (`catalog.facing_unmapped`) about an `order` that turns with the view
  but has values without art.
- **Multi-tile objects** stand at their own head tile's height in every
  turn, and are drawn whenever their footprint meets the view. The height
  tint's slope and fall strips stay on the side toward the neighbour they
  judge; anchor and portal badges keep their screen corners.
- **Every tool keeps plane tiles.** Clicks, brushes, the cell grid,
  selection, stamps, copies, roads and the edit area pick and record plane
  tiles, as unturned. WASD pans and Move mode's nudges move by screen
  direction, as they do unturned. M still flips the shown stamp left to
  right on screen, and R still turns it clockwise on screen.
- **CLI and MCP.** `render --rotation DEGREES`
  ([docs/CLI.md](CLI.md#render)) and the MCP `render` tool's `rotation`
  draw a turned view; the report gives `image.rotation`.
- **Evidence.** The scripted demonstration's world is top-down and has no
  facing members, so its frames are unchanged.

## Looks

A World prototype may have variants, named sets of field values, and mixes,
weighted lists of those variants. An object names a mix, or one variant, or
neither, which is the mix `default`; World picks the variant of a mix from
its seed and the object's layer and tile. The editor shows what World
picks and never picks itself
([ADR 0025](../decisions/0025-looks.md)).

```jsonc
{"proto": "pine", "resource": "pine_young", "anchor": "standing",
 "variants": {"resources": {"young": "pine_young", "old": "pine_old"}}}
```

- **`resources`**: variants of the World's prototype, each mapped to a
  catalog resource or an [animation](#animation). The art shares the
  entry's anchor, pivot, scale and footprint. Anything else refuses the
  catalog when it loads, with a message naming the prototype, and so does
  an entry with both `facing` and `variants`.
- An object whose variant has no art draws the entry's own `resource`, and
  the view gives one `preview.variant-default` warning with the count.
  `lint` lists the prototypes in `catalog.variant_unmapped`.

**Placing with a look.** With such a prototype chosen in Place mode, a
"Look: mix default  V" row sits under the placing row, and its looks are
listed under its row in the palette: "mix default", its other mixes, then
"always" each variant, with the variant's picture. V, or a click on the
Look row, goes to the next one. The status line over a tile says what
would stand there and why: "pine at (5, 3) looks like old, picked by mix
default; click to place." The choice starts over when another prototype is
chosen. A click writes the object's `mix` or `variant` with the insert,
and neither for the mix `default`.

**The look of a placed object.** The inspector of a selected object says
"Look now: old" and, below it, "For this tile by mix default" or
"Fixed: stays when moved". "Change look" opens the list of
looks; a click on one saves it as one change, and the list stays open. It
needs the prototype in the catalog's `editing.objects` ("Change look: not
allowed" otherwise, or "only shown here" in a view that cannot be edited).
A field the object leaves to its variant shows the variant's value with
"(from its look)" and "Set by its look: enter your own". Its input opens
with that value; an edited one is set on the object, and one left as it is
changes nothing. A long name of a look is cut in the middle, in its rows and
in the status line.

- **Moving** an object can change its look, because a mix picks by tile.
  Choose "always" its variant to keep it.
- **Stamps and copies** keep the look each object names: a mix picks again
  for the tile the object lands on, and "always old" stays old.

## Animation

A prototype's art may be an animation: frames of separate resources, or
frames cut from a sheet or atlas, each shown for its own time. A catalog
prototype entry may give an optional `animation` member, in either catalog
format, and a facing value may map to one
([ADR 0023](../decisions/0023-animation.md)). Nothing changes in the
World format: the animation is how the preview draws the prototype.

```jsonc
// Frames of separate resources, or of a resource's rectangles.
{"proto": "torch", "resource": "torch_1", "anchor": "standing",
 "animation": {"frames": ["torch_1", "torch_2",
                          {"resource": "torch_3", "millis": 200},
                          {"resource": "fx_sheet", "rect": [32, 0, 16, 32]}],
               "millis": 120}}
// A sheet: frames row by row across one resource.
{"proto": "lantern", "resource": "lantern_still", "anchor": "standing",
 "animation": {"sheet": {"resource": "lantern_sheet", "frame_size": [16, 32],
                         "count": 4, "origin": [0, 0], "spacing": [0, 0]},
               "millis": 100, "mode": "ping_pong", "sync": true}}
```

- **`frames`**: 1 to 256 frames in order. A frame is a resource id (the
  whole resource), or `{"resource": id, "rect": [x, y, w, h],
  "millis": n}`, with `rect` (a rectangle of the resource in texels,
  inside it, at least 1 × 1) and `millis` optional.
- **`sheet`**, in place of `frames`: `count` frames (1 to 256) of
  `frame_size` texels, laid row by row across `resource` from `origin`,
  `spacing` texels apart (both `[0, 0]` by default); as many columns as
  fit across the resource. Exactly one of `frames` and `sheet`.
- **`millis`**, optional: how long each frame without its own lasts.
  Every duration is 1 to 60,000 ms. Frames with no duration at all show
  the first frame only (a one-frame animation cut from an atlas is a
  still); some timed and some not is refused.
- **`mode`**, optional: `loop` (the default), `ping_pong` (forward, then
  back through the inner frames, so neither end shows twice in a row) or
  `once` (forward once from clock 0, then the last frame for good).
  `once` needs every frame to have a duration.
- **`sync`**, optional, false by default: see the phase below.
- **Placement.** Every frame shares the entry's anchor, pivot, scale and
  footprint. The default pivot is each frame's own bottom centre; an
  entry with a `pivot` needs frames of one size. Every frame size is
  checked as the entry's own art is (the renderer's largest quad).
- **What `resource` is for.** The entry's own `resource` stays its still:
  the palette and the Placing row show it, terrain edits' result ghosts
  draw it, and `lint` and the bend limit judge it with the frames.
- The renderer's own animation check (`Animation::validate`) runs on
  every animation at load, and one animation's art must fit the art
  budget (64 MiB) on its own. Every refusal names the prototype and, where
  there is one, the frame: "prototype torch: animation frames[2]: rect is
  empty or does not lie inside its texture".

**A facing with an animation.** A value of a `facing` member's
`resources` may be an animation in the same form in place of a resource
id: `"resources": {"n": "chair_n", "e": {"frames": [...], "millis": 80}}`.
An object facing that value as the view shows it draws the animation.

**Phase.** Objects of one prototype do not move in step: each is offset by
a stable hash of its id (an object's uid; a terrain cell's plane, layer,
grid and tile), modulo the animation's period. There is no randomness, so
the same object always shows the same frame at the same clock. With
`sync: true` every object of it shows the same frame. `once` ignores the
phase and runs from clock 0, so every such object starts together.

**Playback in the desktop.** While the catalog has an animation that
changes frame, three rows follow the View row (in a top-down world, the
Layers rows), in every mode:

- "Animation: playing, 1.25 s" pauses, and "Animation: paused at 1.25 s"
  plays from there. The view plays by default; the scripted
  demonstration starts paused at 0, so its evidence is reproducible.
- "Step to the next frame" pauses, and moves the clock to the next time
  any animation the view draws changes frame.
- "Scrub: 0.40 s of 1.20 s (click along)" pauses, and sets the clock to
  where the row was clicked, across the longest period of the catalog's
  animations.

There is no key: every free letter is taken. The status line says the
clock: "Paused at 0.40 s. Nothing is written; the Animation row plays."
Playback is view state only: nothing is written to the World, and each
session starts at 0. While playing, the view is drawn again at the
earliest frame change of the animations it draws, at most about 60 times a
second; while paused, or when nothing in the view changes (stills, or
`once` animations held on their last frame), it is never drawn on a
timer, so a still view costs nothing. A redraw compiles the prepared view
again at the new clock, so a stroke, a text draft or a portal step goes
on. Picking uses the frame drawn at the current clock.

**Loading.** A view loads every frame of every animation it draws, so a
redraw never waits for art, and all of it counts against the art budget
([Large sprite libraries](#large-sprite-libraries)). A frame whose art is
broken draws the object with broken placeholder art, unanimated. The
renderer draws at most 262,144 frames and 4,096 distinct textures in a
view; a view past either is refused, and says what helps: fewer animated
objects or frames, or fewer different resources, a smaller catalog
`view.bounds`, a smaller region, or a hidden render layer.

- **CLI and MCP.** `render --clock MILLIS` ([docs/CLI.md](CLI.md#render))
  and the MCP `render` tool's `clock` draw the view at that clock, 0 by
  default, so an image is reproducible; the report gives `image.clock`
  when it is not 0. `catalog` sums each animation up as `animation:
  {mode, sync, frames, period_millis}`, and `lint` warns of animations
  with a broken frame (`catalog.animation_frame_broken`) or several frames
  and no duration (`catalog.animation_still`), naming the prototype, the
  facing value or variant and the frame.
- **Evidence.** The scripted demonstration's world has no animation, so
  its frames are unchanged.

## Project art

The preview draws the resources its `preview.jsonc` catalog lists: raw
RGBA8 images in `preview-assets/*.atx1` files inside the world. The neutral
sample's are original MIT art. A project may also show **its own art**, under
its own license, by the owner's decision of 2026-11-17
([ADR 0004](../decisions/0004-project-art-in-the-preview.md)). This is not
legal advice: the user is responsible for their art's license, for every
copy the editor makes of it (below), and for where those copies go.

**The catalog.** Format `tilewright.editor-preview/2` is format 1 with one
change: a resource's `license` may be `MIT` or `project`, exactly so and
nothing else. `project` declares art the world's project supplies under its
own license; `author` and `notice` are still required and kept as written.
The value is self-declared: the editor cannot check it. A catalog may mix
both values. A format 1 catalog keeps accepting only `MIT`, and refuses
`project` with its usual error. An editor that knows only format 1 refuses
every format 2 catalog ("unsupported preview format"), so an older editor
never shows project art unmarked. A format 2 catalog with only `MIT`
resources loads, draws and reports exactly as the same catalog in format 1.
The version rule: a format tag is a promise about what a catalog may hold,
so a change that weakens it needs a new version. Any new `license` value
does: format 2 means "every resource is `MIT` or `project`", nothing else.
Optional members may be added within a version, as the `editing` members
have been, because every format member is closed (only user-keyed maps such
as `defaults` hold names the format does not list): an older editor refuses
a catalog with a member it does not know.

**What a project does.** Its own tools, outside this repository, write the
art as ATX1 files and the catalog entries. The editor has no image decoder
and converts nothing. An ATX1 file is the four bytes `ATX1`, the width and
the height as little-endian unsigned 32-bit integers, then `width × height`
pixels of four bytes each (red, green, blue, alpha), tightly packed, row by
row from the top, as the released `tilewright-render-resources` 0.10.0 crate
defines the envelope. Width and height are at least 1. Alpha is straight,
not premultiplied: both renderers blend the stored colour by its alpha
(source over), and the values are used as stored, with no gamma conversion
(the GPU textures are `Rgba8Unorm`), so write the colours as they should
appear; the repository's
`crates/tilewright-editor-testkit/fixtures/prototype-neutral/generate_assets.py`
writes the sample's.
The catalog entry gives the file's lowercase SHA-256, which the loader
checks, and its width and height, which must match the header. Limits: a
side of at most 8,192 pixels; 16 MiB (16,777,216 bytes) per file, the
12-byte header included, so at most 4,194,301 pixels per image (a 2,048 ×
2,048 image, 12 bytes over, is refused, at load, from its catalog entry
alone; 2,048 × 2,047 fits); at most 16,384 resources, 16,384 prototypes
(and as many entries in any other list), 262,144 JSON values and 8 MiB
(8,388,608 bytes) per catalog, compact or pretty-printed. A catalog past
them is refused with a message that names the bounds. The catalog's art
as a whole has no bound: it is read as views draw it and kept under a
64 MiB budget for loaded art ([Large sprite libraries](#large-sprite-libraries)).
The provisioning helpers copy the whole world, `preview-assets/`
included, within their own limits (131,072 entries, 1 GiB, depth 32), so
uncompressed art reaches them sooner than compressed files would. Each
prototype is drawn with one whole resource, anchored `ground` or `standing`;
standing art may set a pivot and a scale and any art a footprint
([Sprite placement](#sprite-placement)). There are no atlas frames yet.

**What "project art is loaded" means.** The loaded catalog has at least one
resource with the license `project`, whether or not any is drawn in the
current view or region. The editor records nothing about the art beyond
that count; the catalog revision already identifies the catalog's text.

**What is marked.** While project art is loaded:

- the desktop shows `Project art loaded` on the status panel's top row, in
  every mode;
- every evidence frame (`<name>.png`) carries the project-art mark, and its
  `<name>.json` record gains `"project_art": {"resources": N,
  "mark_rows": R}`;
- every `render --out` file and every MCP `render` image carries the same
  mark, and its report `catalog.project_art` and `image.mark_rows`
  ([docs/CLI.md](CLI.md#render), [docs/MCP.md](MCP.md#project-art));
- `overview`, `tile`, `catalog` and `lint` report `catalog.project_art`, and
  lint a `catalog.project_art` info finding, so a reader knows before
  rendering.

The mark is one rule for every PNG the editor makes: rows added below the
image, never drawn over it, so the image's own pixels and coordinates are
unchanged. They are a dark separator and an amber band reading `PROJECT
ART: CHECK ITS LICENSE BEFORE SHARING` in black capitals from a fixed
bitmap font (`PROJECT ART` on an image narrower than 276 pixels), scaled
with the width: 12 rows on a narrow image, 24 on a 720-pixel evidence frame,
48 from 1,104 pixels. An image narrower than the 72 pixels `PROJECT ART`
needs (a one-tile `render`, say) is widened to 72 pixels with band-coloured
columns right of it, its full height, so the mark always reads whole; its
own pixels stay at the top left. Without project art nothing is marked and every frame,
record and report is as before.

**Where copies go.** The editor never bundles, uploads or copies project
art anywhere but the session and its outputs: the provisioned session copy
and sandbox copies (which persist until the user deletes them), evidence
frames, `render` files, and the images the MCP servers return to their
client. MCP `render` is always allowed: with an AI agent as the client, its
images usually go to a model provider, and whether the art's license allows
that is the user's to check. The read-only commands and the read-only MCP
server read the world in place, without a session copy.

**Never in these repositories.** Project art never enters this repository,
its fixtures, goldens, docs, issues or release packages; please do not
attach marked frames to issues. Tests use generated pixels, or the MIT
sample labelled `project` in a temporary copy of its catalog. Foundation
checks refuse any committed catalog, in any directory, that is not plain JSON
with only `MIT` licenses, and any committed `.atx1` file the asset manifest
does not list; packaging refuses a sample catalog that is not MIT only.

## Evidence and limits

`--demo-script` drives the same session actions, command history and scene
preparation as interactive input, including a placement with seeded uids and
a palette search (it types `A`, captures `palette`, then places the first
match) and, after the terrain step, a 3x3 sand drag stroke over grass and
sand captured mid-gesture as `stroke-preview` and then cancelled with Escape,
so it changes nothing. Every edit of the demonstration is saved at once, as
in the window: a frame that showed a pending change before
[ADR 0013](../decisions/0013-no-review-step.md) now shows the saved result,
so in each pair below the first frame and the second show the same saved
state, and where the demonstration cancelled a change it now undoes it. The
frame names are kept; a frame's JSON record no longer has a `pending`
member. The first steps nudge an object (`pending`, the saved nudge), undo
it (`cancel`), nudge it again (`after`), then undo and redo it (`undo`,
`redo`). When the
catalog grants zone painting it ends in Zone
mode: `zones` shows the overlay and legend, then a one-cell `path` stroke down
column 5 is captured mid-gesture with its live preview
(`zone-stroke-preview`) and released (`zone-stroke`, `zone-painted`). When
it also grants zone management, it then renames `meadow` to "Open meadow"
(`zone-rename`), creates `meadow.grove` named "Grove" under it
(`zone-create`), paints the
tile (2,4) with it (`zone-created`), shows that it cannot be deleted while
that tile holds it (`zone-delete-refused`: the Delete row disabled with its
reason, as the window shows it; a press on a disabled row does nothing),
undoes the paint and deletes it
(`zone-delete`, `zone-deleted`). When the catalog grants anchor
editing it then enters Anchor mode (`anchors`: the badges and the list),
selects the tile (2,3) and creates the anchor `camp` there (`anchor-create`,
`anchor-created`), selects (3,4) and moves `camp` there
(`anchor-move`), shows that `arrival`, which the portal of
`gate_east` names, cannot be deleted (`anchor-delete-refused`: the Delete row
disabled under the object that names it), and deletes `camp`
(`anchor-delete`, `anchor-deleted`). When an `editing.objects`
entry grants `portal`, it then selects `gate_east` (`portal`), opens its
anchor list (`portal-anchors`) and retargets it to `lookout`
(`portal-retarget`, `portal-retargeted`); selects `gate_west`,
starts the pick step (`portal-pick`) and clicks the gate's own tile
(`portal-tile-warning`: saved, with the own-tile warning on the status
line, then undone), starts it again and clicks (4,3) (`portal-tile`,
`portal-tile-set`), and clears that portal (`portal-clear`,
`portal-cleared`). The scripted move and deletion earlier take objects whose
portal is not editable, so the gates are left for this step. When the
catalog grants terrain it ends in Terrain mode: with Fill and the last
palette value it hovers (1,1) (`fill-preview`); with Replace and the first
value it hovers (5,1) (`replace-preview`), clicks there (`replace-pending`,
the saved replace) and undoes it, so the World is as it was; the brush rule
and terrain choice are restored. Those frames' JSON has a `fill_preview`
member: the rule, start
cell, terrain, `"by_terrain": true` while matching by terrain, and how
many cells are marked. When the catalog names a
scatter palette it then chooses the first (`speckle` in the sample) and
drags a 3x3 brush from (1,1) to (2,4), over 20 cells of the grass columns,
capturing the live preview mid-gesture (`scatter-preview`; the status line
names the seed) and the saved result (`scatter`, `scattered`); the brush
and the terrain choice are restored. Its seed comes
from the same seeded source as the placements' uids, so the drawn values
are the same on every run. It then draws a road: with sand, the Road rule
and a one-cell brush it clicks (0,1), (3,1) and (3,5) (`road-preview`,
whose JSON has a `road` member with the points, the brush, the terrain,
`"by_terrain": true` while matching by terrain, the covered and
changed cells, or, while editing is paused, `refused` with the pause's
words in place of the changed cells; a styled road's member is described
in [Drawing a road style](#drawing-a-road-style)) and presses Enter, which
builds it (`road`, `road-built`);
the rule and the brush are restored. The sample grants no height range, so the
demonstration does not sculpt ([Sculpt mode](#sculpt-mode)) or grade the road
([Grading a road](#grading-a-road)). It is a
deterministic scripted demonstration,
not a claim of human input. `--reference` produces composed workspace CPU
reference evidence and
must be reported separately from an actual visible native window run. Native
presentation/backend/adapter evidence cannot be inferred from passing unit tests
or CPU frames. Screenshot/video artifacts must identify which path produced
them and the exact source revision and dependencies.

Packages include the exact allowlisted OFL Unicode font pack and authored MIT sample data/resources, immutable
registry references, notices, checksums, SBOM and provenance, and at their top
level this guide and the guides it links to (`SANDBOX.md`, `MCP-EDITING.md`,
`ENGINE.md`, `MCP.md`, `CLI.md`); the design records they
link to are not included. Imported worlds,
real game maps/art, adapter baseline, recovery records and session evidence
are excluded, as is any project art ([Project art](#project-art)); the
packaged sample's catalog declares only `MIT` resources, which packaging
checks. Windows build/test/package success is not Windows durable-editing
or native D3D12 qualification.

Later work includes a full widget/text-editing system, arbitrary-root
provisioning APIs, automatic crash replay, persistent undo, additional
external-map edit forms, original art/effects qualification, broader platform
durability and game-runtime cutover. Each needs its own evidence and
authority; none is implied by this prototype.

## Explicit Unicode font preparation

The native editor requires `--font-pack ROOT`. Binary packages carry the fixed
`font-pack/` directory beside `bin/`; the provisioner forwards that explicit
absolute root. It checks the exact immutable manifest and all font/notice
bytes before creating a session. It does not search operating-system fonts or
fetch anything. Source candidate provisioning records local byte verification
and `registry_proof: false`, independently of released-consumer evidence.

Prepare fonts as a separate explicit build step after `cargo fetch --locked`:

```sh
python3 tools/prepare-font-pack.py prepare --root . --acquire \
  --output /absolute/new-prepared-font-pack
tools/package-linux.sh /absolute/new-dist 0.1.0-test.1 \
  /absolute/new-prepared-font-pack
TILEWRIGHT_PREPARED_FONT_PACK=/absolute/new-prepared-font-pack tools/validate.sh
```

Preparation obtains the manifest only from the exact checksum-verified registry
`tilewright-render-ui` crate. Public upstream downloads use the manifest's
fixed revision, paths, sizes and hashes, with redirects, proxy inheritance,
cookies and authentication disabled. A download is tried again, up to five
times and about two minutes a file, after a passing fault only: HTTP 408, 429,
500, 502, 503 or 504, a time-out or a broken connection. A `Retry-After` of up
to 60 seconds is honoured; a longer one ends the preparation. A file that takes
longer than two minutes in all is stopped, so the largest one, about 17 MB,
needs roughly 1.2 Mbit/s. Any other status, a redirect, or a wrong size or hash
ends it at once. Packaging verifies the prepared pack again, copies every original OFL notice, records the binding to
the UI archive, and checks font data identities/hashes/licenses in the binary CycloneDX SBOM.
A missing pack or notice, extra file, altered payload, link, changed manifest
or local dependency override refuses production packaging. Preparation refuses
existing destinations; inspect and remove failed partial preparations explicitly.

For a local source candidate, stage a separate review artifact explicitly:

```sh
python3 tools/prepare-font-pack.py candidate --root . \
  --candidate-ui /absolute/renderer/crates/tilewright-render-ui \
  --font-pack /absolute/renderer/assets/unicode --stage /absolute/candidate-stage
```

This mode labels its provenance as a local candidate and cannot pass the
production registry verifier. The public UI crate carries only the exact
423,554-byte metadata manifest; the approximately 39.6 MB unmodified font
payloads are distributed separately and loaded from the explicit pack root.
The pack covers a finite repertoire, including common Latin/Greek/Cyrillic,
Arabic/Hebrew, the selected Indic scripts, Thai, SC CJK, Korean Hangul and
monochrome emoji. Missing scalars and shaping/variation sequences still require
diagnostics; this is not a promise of universal font coverage.
