# ADR 0025: looks, the variants and mixes of an object

Status: proposed, 2026-12-28.

World 0.3.0 lets a prototype have `variants` (named sets of field values)
and `mixes` (weighted lists of its variants, one of them `default`). An
object names a `mix`, or one `variant`, or neither, which is the mix
`default`. World picks the variant of a mix from the mix's seed and the
object's layer and tile, so a wood of one prototype has several kinds of
tree without a line for each. This ADR adds what the editor needs for it:
art for each variant, a preview of the object a click will place, the
choice of its look, and that choice on a placed object.

"Look" is the word the desktop uses for what an object says: `mix default`,
`mix deep_wood` or `always old`.

## The editor never picks

Every variant shown, reported or previewed comes from World's
`object_variant`, with the object and the tile it stands on. The preview
of a placement asks the same with the object the click would insert, so it
shows what the compiler will write. No rule of the pick is repeated here.

## Art for a variant

A catalog prototype entry may set `variants`, an optional member in both
formats, as `facing` is ([ADR 0022](0022-facings.md)):

```jsonc
{"proto": "pine", "resource": "pine_young", "anchor": "standing",
 "variants": {"resources": {"young": "pine_young", "old": "pine_old"}}}
```

- `resources` maps variants of the World's prototype to catalog resources,
  or to an animation, as a facing's `resources` do. The art shares the
  entry's anchor, pivot, scale and footprint and is checked as the
  entry's own. Anything else refuses the catalog, naming the prototype.
- A variant without art draws the entry's own art. The view counts such
  objects in one `preview.variant-default` warning, and `lint` lists the
  prototypes in `catalog.variant_unmapped`.
- An entry sets `facing` or `variants`, not both. Art for each pair of a
  facing and a variant needs a rule of its own, and nobody has asked for
  it. A `facing` member does read its field from the object's variant when
  the object does not set the field, as World does. So Place mode writes no
  facing for a look that sets the field until somebody turns the object with
  R; a mix of directions then gives objects that face different ways. A
  grant's default for the field is still written, as every default is, and
  so is a facing the profile requires, since World wants a required field on
  the object itself.

The alternative was to name a field whose value picks the art. It would
need no new member, but two variants that differ in another field would
look alike, and the catalog would depend on how a game names its fields.

## The preview of a placement

In Place mode the hovered tile shows the object a click puts there, in its
own art at 70 % and at its own place in the draw order, for every
prototype and not only for those with variants. The tile is marked too.
It is view state: it cannot be picked and nothing is written.

The preview is not laid over the finished view. The view's own scene is
compiled again with the object in the place of the object list an insert
gives it, so the ground, the objects and the heights around it cover it, and
are covered, exactly as after the click. It plays its animation as the
placed object will, but without `sync` at another phase, since that comes
from the uid. It is made once for a tile, a frame, a clock and a choice.
When it cannot be drawn (broken art, no room beside the view's art), only
the tile is marked. There is none on a hidden layer, where a click is
refused.

For a prototype with variants the status line says the result and the
reason: "pine at (5, 3) looks like old, picked by mix default; click to
place."

## Choosing a look

- **In Place mode**, a "Look: mix default  V" row sits under the placing
  row, and the looks are listed under the prototype's own row in the
  palette: the mix `default`, the other mixes, then each variant for good,
  with its picture. A mix has no one picture. V, or a click on the row,
  goes to the next. V was free in Place mode. The choice starts at the mix
  `default` and starts over when another prototype is chosen.
- **`Action::Place`** gains an optional `look`. The insert writes `mix` or
  `variant`, and neither for the mix `default`, so every step recorded
  before is byte-identical.
- **In the inspector**, a selected object says "Look now: old" and why:
  picked by its mix for this tile, or fixed. "Change look" opens the same
  list. A field the object leaves to its variant shows the variant's value
  with "(from its look)".
- **`Action::SetLook { uid, look, expected }`** is a new edit, one change
  and one undo step. It needs the prototype in `editing.objects`, as
  deleting or reordering the object does: a look is part of what the
  object is, not a field a grant could list. The mix `default` is written
  by leaving both members out, so an object set back is as it was.
- The sandbox's Action JSON and the MCP `edit` tool take `mix` or
  `variant` on `place` and `set_look`; both at once is refused by the
  decoder. The `catalog` report lists a prototype's `world_variants` and
  the art mapped for them, and `tile` gives an object's `look`, only where
  there are variants, so every other report is byte-identical.

## What follows from the format

- **Moving an object can change its look**, because its mix picks by tile.
  The inspector says "For this tile by mix default", and "always old" keeps a look.
- **Stamps and copies carry the look** each object names. An object of a
  catalog stamp and of a `place_objects` takes an optional `mix` or
  `variant`, as a scatter's entry does, so a step recorded before is
  byte-identical. A copy takes what the original names: a mix picks again
  for the tile the copy lands on, so a copied wood is not the same trees
  again, and "always old" stays old. To copy the variant a mix picked was
  the alternative; it would turn every copied mix into fixed variants.
  The rest of the original is still left behind
  ([ADR 0010](0010-catalog-stamps.md)).

## Not decided here

Art for a facing together with a variant; editing the mixes themselves.
