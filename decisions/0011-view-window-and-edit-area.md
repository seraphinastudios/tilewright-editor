# ADR 0011: the moving view window and the catalog's edit area

Status: accepted, 2026-11-30 (large worlds, survey option B; editor#126).

Until this change the desktop showed and edited one fixed view, the
catalog's `view.bounds` (at most 4,096 tiles). The camera panned inside it,
and nothing outside it was ever shown or editable. Worlds larger than that
view could not be looked at in the editor.

## Owner decisions

1. 2026-11-28: the view window follows the camera within the existing cell
   budget, so worlds larger than one view can be panned.
2. 2026-11-30: a separate **edit area**. The catalog's view bounds stay the
   edit area by default. An optional catalog setting lets a project allow
   editing on the whole plane or in a larger rectangle. The desktop and the
   sandbox read the same rule. Outside the edit area the moving window only
   shows the world.
3. 2026-11-30: the window's placement is a fixed grid anchored at the
   catalog's bounds, so panning back returns exactly to the catalog's view.

## Implementation decisions (this pull request, not the owner's)

These were chosen by the implementing agent; the owner can revisit any of
them.

- **Placement.** Windows the size of the catalog's view tile the plane from
  it, and the one holding the tile under the camera's centre is shown
  (`tilewright_editor_preview::follow_camera`). It is a pure function of the
  catalog's bounds and that tile, so how the camera got there plays no part.
  The catalog's own view is shown whenever that tile is inside it. Windows
  do not overlap, so an edit never crosses a window border.
- **One active view.** The session's catalog carries the shown window as its
  active view (`PreviewCatalog::with_view_bounds`, which keeps the catalog's
  revision). Everything that was scoped to the view (drawing, picking,
  grants, fills, strokes, the overlays, a proposal's highlight and step
  words) follows the window without a change of its own.
- **Form.** An optional `editing.area` member: `"plane"`, or a rectangle
  `[x, y, width, height]` that holds the catalog's `view.bounds` and lies on
  the window grid: its corner a whole number of views from the view's, its
  size whole views. A rectangle that does not, or is empty, is refused when
  the catalog loads, so no part of an area is one no window can edit.
  Absent, the edit area is the catalog's `view.bounds`.
- **Rule.** The active view is editable when it lies entirely inside the edit
  area. When it is not, the session refuses every action that would prepare
  a change, with `scope.outside_view` ("outside the edit area"); selection,
  Accept, Cancel, Undo, Redo and Reopen still work. The desktop disables
  the controls that would prepare a change there and says "View only:
  outside the edit area" on its status line. The sandbox's view never
  moves, so it is always inside the area and edits as before.
- **Windows, not targets.** The area decides which windows may prepare
  changes, not which tiles or objects a change may reach. Grants that are
  not bounded by the view are unchanged: from an editable window, a per-uid
  field edit still applies to its object wherever it is, and zone
  management and anchor deletion still apply to the whole plane.
- **When the window stays.** It does not move while a change is pending, a
  road is drawn or a Copy area is dragged. A pan then moves the camera only
  as far as the window's edge (the status line says what holds it): its
  centre stays over the window, so the camera and the window never part,
  and only a pan ever moves the window.
  A pan ends a stroke, a draft or a portal step, as it always did, and the
  window then moves. A zoom keeps the camera's centre, so it keeps the
  window. A pan whose window cannot be drawn is refused whole: the camera,
  the window (as it was before the pan) and the selection go back, and
  every other pan and zoom still works from there.
- **Copy area in a view-only window.** Copying prepares nothing, so it is
  allowed there; stamping the copy is an edit, made where the window may
  edit.
- **Evidence.** A frame record whose window is not the catalog's view has a
  `view` member (plane, layer, bounds, `editable`); other records are as
  before.
- **Versioning (ADR 0004).** `editing.area` is an optional member in both
  catalog formats, `tilewright.editor-preview/1` and `/2`: optional members
  may be added within a version, because every format member is closed. An
  editor from before it refuses a catalog with the member ("unknown or
  missing catalog key") instead of ignoring it. A catalog without it loads,
  reports, lints, draws and edits exactly as before.
