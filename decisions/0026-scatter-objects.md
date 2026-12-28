# ADR 0026: a brush that scatters objects

Status: proposed, 2026-12-28.

Placing a wood tree by tree is slow, and a stamp repeats itself. This ADR
adds a brush for it: a drag covers tiles, and its release places objects of
one or several prototypes on some of them, by weight, density and least
distance, as one change and one undo step.

## One action that carries its settings

`Action::ScatterObjects { plane, layer, cells, scatter, seed, expected }`
records the covered tiles, the settings and the seed, not the objects, as a
terrain scatter does ([ADR 0005](0005-catalog-palettes.md)). The settings
are copied into the action, as a stamp's objects are
([ADR 0009](0009-place-objects.md)), so a recorded step does not change
when the catalog does. They are:

- **`entries`**: 1 to 32 prototypes, each with a weight from 1 to 10,000
  and optionally a mix or a variant ([ADR 0025](0025-looks.md)). Without
  one, World's mix `default` decides, so one entry already gives a mixed
  wood.
- **`density`**: how many of 1,000 covered tiles are drawn.
- **`distance`**: the least distance between two objects, 1 to 16 tiles.
- **`ground`**, optional: a ground grid and the values objects may stand
  on.

Expanding the plan into a list of placements in the front end would need no
new action, but each front end would then have its own rule, and the
`place_objects` limit of 64 is too small for it.

## The rule

It is written down in `tilewright_editor_ui::scatter_objects`, where it is
frozen for this action, and in
[ENGINE.md](../docs/ENGINE.md#scatter-objects). The draws are terrain
scatter's, from the seed, the layer and the tile alone.

- **Same stroke, same seed, same world, same result.** Neither the order of
  the tiles nor the pointer's path matters.
- **Blocked tiles.** World has no notion of a blocked tile; what may be
  walked on is the game's matter. Here a tile is blocked when another
  top-level object covers it by its catalog footprint, when it has no
  ground, or when `ground` is given and it holds another value. The last is
  how a catalog keeps trees off water. An object with a footprint of
  several tiles needs all of them free.
- **Distance** is measured straight between the nearest tiles two objects
  cover. It holds among the new objects and to every object of the
  scatter's own prototypes already there, also outside the view, so two
  strokes side by side join without a crowded seam. Objects of other
  prototypes only keep their own tiles.
- **Who wins** when two drawn tiles are too near: the one with the lower
  draw, judged against all drawn tiles at once. A tile can lose to one that
  itself loses, so a dense scatter leaves some gaps, and the same stroke
  again fills a few. The other way, to take the tiles from the lowest draw
  up and skip those too near to one already taken, gives up to 1.8 times as
  many objects, but whether a tile gets one then depends on tiles any
  distance away: a stroke one tile longer could change all of it, also in
  the preview while it is dragged.

## The cap

At most 1,024 objects in one stroke, refused whole with input.budget and
never cut short. An object is one `object.insert`, as a road's wall piece
is, and the bound is the same for the same reason
([ADR 0020](0020-road-walls.md)). The largest one, in a small world, takes
0.6 s from dispatch to published on the development machine, in a release
build. Planning 4,096 tiles takes 1 to 7 ms for objects of one tile, 4 ms
for 8 x 8 and up to 0.3 s for the largest catalog footprint, 64 x 64.

## In the catalog

An optional `editing.scatters` names up to 32 scatters:

```jsonc
"scatters": [
  {"name": "pine_wood",
   "entries": [{"proto": "pine", "weight": 6},
               {"proto": "pine", "variant": "stump", "weight": 1},
               {"proto": "stone", "weight": 2}],
   "density": 300, "distance": 2,
   "ground": {"grid": "floor", "values": ["grass", "moss"]}}
]
```

Every entry must be granted in `editing.objects`, a mix or variant must
exist, and the grid must be a ground grid; anything else refuses the
catalog. An editor from before this refuses a catalog that has the member.

## In the desktop

In Place mode the chosen prototype has a row "Scatter with the brush" under
its looks, which scatters it with the chosen look. The catalog's scatters
are listed after the stamps. With either chosen, the brush rows appear, and
under them the density and the distance with a row for less and more. The
prototype starts at 20 % and 2 tiles, a catalog scatter at its own values.
A step changes the tool only, never the catalog.

While dragging, the covered tiles are marked and the objects the release
would place are shown in their own art, from the engine's plan
(`Session::scatter_objects_plan`), with the seed the action will record.
They are drawn in the scene the release would give, as a single placement's
preview is ([ADR 0025](0025-looks.md)). Only the frame of an animation
without `sync` can differ: its phase comes from the uid, which an object
gets at the release.
The status line counts them and says how many drawn tiles stay free and
why. Esc drops the stroke. The seed is drawn at the press, so each stroke
has its own pattern.

## Not decided here

Turned objects (a facing for each entry); objects placed at a part of a
tile, which the World format does not have; saving the settings of the
sidebar into the catalog; an eraser that thins out.
