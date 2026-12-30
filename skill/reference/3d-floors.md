# 3D floors tools

Floors above floors: bridges, platforms and water inside a sector, the
`UZDoom` way. `add_3d_floor` drops a slab at whole-unit heights into
one or more sectors in one undoable edit, and hides the control-sector
bookkeeping `UZDoom` needs to draw it.

## What a 3D floor is

`UZDoom` builds a slab inside a sector with the `Sector_Set3DFloor`
linedef special (160) on a line of a separate **control sector**:

- the control sector's **ceiling** is the slab's **top** and its
  **floor** the slab's **bottom**;
- its ceiling and floor flats dress the slab's top and bottom faces, and
  its light level is the slab's;
- the special line's arguments name the **target sectors by tag** — the
  slab lands in every sector carrying that tag;
- the line's front middle texture dresses the slab's side.

The control sector is ordinary geometry, but it lives **outside the
map** (a 32×32 square in a column 128 units right of the map's right
edge), so it never draws over your rooms: **the room's own lines and
things are never touched** by `add_3d_floor`. Only `UZDoom`-family ports
read the special; on other ports the slab simply does not exist.

## `add_3d_floor`

`{map?, sectors: index | [indices], bottom, top, kind? = "solid",
top_flat?, bottom_flat?, side_texture?, alpha?, light?, flags? = [],
draw_inside?, engine?}` →
`{engine, map, control_sector, control_line, tag, sectors, kind, top,
bottom, openings, warnings, next_steps, nodes_invalidated,
copied_to_working}`

Drops one slab into the target sectors as one `undo` step.

**Engine**: the tool is marked `[UZDoom] ` and needs an engine carrying
the `three_d_floors` capability — `set_engine` with `"uzdoom"` (or a
per-call `engine`). The map must be `UDMF` in a `Hexen`-family
namespace such as `zdoom`; a binary map or a `doom`-namespace map is
refused `conflict` with the `convert_map_format` hint.

**Where**: `sectors` is one index or a list of them — the rooms the
slab lands in. Every target must be a room the slab actually touches: a
slab wholly above a sector's ceiling or below its floor is refused
`conflict`, and so is a target that is itself a control sector (a slab
cannot land in the sector shaping another slab).

**Heights**: `bottom` and `top` are whole map units. `top` must be
above `bottom` unless the `thin` flag is passed (a zero-thickness layer
sits at one height).

**Kind**: `"solid"` (default) blocks like a floor — bridges and
platforms; `"water"` is swimmable (the player swims through it);
`"nonsolid"` blocks nothing.

**Dressing**: `top_flat` and `bottom_flat` dress the slab's faces and
`side_texture` its side; each defaults to the session theme (the floor
flat for the flats, the wall texture for the side), and `bottom_flat`
defaults to `top_flat`. Names are validated like every texture
argument.

**Slab values**: `alpha` (0..=255; 255 opaque, 0 draws nothing)
defaults to 255 — or 128 for water. `light` (0..=255) defaults to the
first target sector's light. `draw_inside` (default true for water,
false otherwise) draws the slab's inside too. `flags` is a list of
rendering flags: `"no_shadow"` (1), `"fog"` (4), `"thin"` (8),
`"additive"` (64), `"fade_walls"` (512) and `"no_damage"` (2048).

**The tag**: the targets need one shared tag. When they all carry the
same non-zero tag and no other sector holds it, that tag is reused;
otherwise a fresh one is minted and given to each target — into `tag`
when it is free, else appended to the sector's `moreids` list (the
sector keeps its own tag). The result reports the tag.

**The result**: `control_sector` and `control_line` name the drawn
control sector and its special-160 line; `openings` gives, per target
sector, the vertical gaps the slabs leave (`[low, high]` pairs, bottom
to top — the space a player can occupy); `warnings` collects the tight
spots (see below). The edit invalidates the node lumps (the control
square is new geometry): `next_steps` leads with `build_all_nodes`, and
`render_view` from inside a target sector shows the slab.

**Warnings** (the edit still lands):

- less than 56 units (a player's height) between a sector's floor and
  the slab's `bottom`, or between the slab's `top` and its ceiling —
  the space is too tight to stand in, and the warning names the sector;
- the slab overlaps an existing solid slab in the target;
- a target sector with a sloped floor or ceiling (the slab is flat).

## Recipes

**A bridge** across a room: draw the room, then drop a walkable slab
over part of it. Players walk on the slab's top; the space under it
stays open (check `openings`):

```json
{ "map": "MAP01", "sectors": [0, 1], "bottom": 128, "top": 144,
  "kind": "solid", "top_flat": "FLOOR4_8" }
```

Sectors 0 and 1 both carry the slab; the gap under it (0..128) stays
walkable. Keep at least 56 units of headroom under the slab or the
result warns.

**A two-storey room**: the same room twice — a ground floor and a
platform above it, connected by `add_stairs` or `add_lift`:

```json
{ "map": "MAP01", "sectors": [0], "bottom": 96, "top": 112, "kind": "solid" }
```

The ground floor (the sector's own floor) and the slab at 96..112 are
two storeys; call `add_3d_floor` again for further slabs — the second
call reuses the shared tag and draws its control sector in the next
free cell, so one sector can hold any number of slabs.

**A pool**: water you can swim in, with the room's floor as its bottom:

```json
{ "map": "MAP01", "sectors": [3], "bottom": 0, "top": 32, "kind": "water" }
```

`kind: "water"` defaults to alpha 128 and draws its inside; the player
swims through the slab. For a surface layer that blocks nothing but
draws, use `"nonsolid"`.

## Refusals

- `conflict` — the vanilla engine (the hint names `uzdoom`), a binary
  or `doom`-namespace map (the hint leads to `convert_map_format`), a
  slab that touches no part of a target, a target that is itself a
  control sector.
- `invalid_argument` — `top` not above `bottom` without `thin`, an
  empty `sectors` list, an `alpha` or `light` outside 0..=255, an
  unknown `kind`, `flags` name or texture name.
- `not_found` — an unknown `map` or an out-of-range sector index.
