# Camera tools

`UZDoom` moves a camera — or any thing — along a chain of points linked
by thing ids: `InterpolationPoint` (thing 9070) nodes carry their pitch,
their travel and hold times in eighths of a second, and the low and high
bytes of the next node's tid; a `MovingCamera` (9072) or `ActorMover`
(9074) carrier rides the chain. The camera tools build those chains for
you: you give the points the cutscene should visit, the tool does the
encoding, the tids and the trigger lines.

## The engine and the map

`add_camera_path` is an `[UZDoom]` tool: it needs an engine that carries
the `udmf_fields` capability, so call `set_engine` with `"uzdoom"` once
or pass `engine: "uzdoom"` per call (see `reference/engines.md`). A
vanilla session refuses with `conflict` naming `set_engine`. The map
must be a `Hexen`-family `UDMF` block (a `zdoom`-namespace map): a
binary map refuses with `conflict` and the hint
`run convert_map_format with to: "udmf", namespace: "zdoom"`. The write
is one undoable edit; it only adds things and dresses the two lines you
name, so `nodes_invalidated` stays `false`.

## The encoding it writes

- **9070 `InterpolationPoint`** — one chain node per point: `args[0]`
  the pitch as a byte (a negative pitch stores as `256 + pitch`, a
  positive one — looking down — as itself), `args[1]` the time to get
  here from the previous point in eighths of a second, `args[2]` the
  time to stay here, `args[3]`/`args[4]` the low and high bytes of the
  next point's tid (`0, 0` on the last). The thing's angle is the view
  direction there.
- **9072 `MovingCamera`** — the camera carrier: `args[0]`/`args[1]` the
  first point's tid bytes, `args[2]` the option bits (the tool always
  sets bit 2, turn to the points' angles, and bit 4, use the points'
  pitch; bit 1, straight lines, rides `smooth: false`), `args[3]` the
  tid of the thing to look at (`look_at_tid`, `0` for none).
- **9074 `ActorMover`** — the mover carrier: the same first three
  arguments, plus bit 128 (the moved thing goes non-solid while it
  moves), and `args[3]` the tid of the thing to move (`move_tid`).
- **Line specials** — a line carries one special, so a player-triggered
  cutscene needs two lines: `start_line` is dressed with 130
  `Thing_Activate` (`args[0]` = the carrier's tid) and `view_line` with
  237 `ChangeCamera` (`args[0]` = the carrier's tid, `args[1] = 1` for
  everybody, `args[2] = 1` for the view going back when the player
  moves). Both are player-walk and once only. Without them, `next_steps`
  carries the exact `edit_linedef` special and args to wire them
  yourself.

## `add_camera_path`

- Purpose: build a cutscene camera path in one undoable edit.
- Arguments:
  - `map` (string, optional): the map to edit; defaults like every map
    tool.
  - `points` (array, required): 2 to 64 points in path order, each
    `{x, y}` in map units with the optional `z` (height above the floor
    of the sector under the point, default 56), `angle` (facing in
    degrees, default towards the next point — and along the last leg on
    the last point), `pitch` (-89 to 89, positive looking down, default
    0), `travel_seconds` (time to get here from the previous point,
    default 2, ignored on the first point) and `hold_seconds` (time to
    stay here, default 0). Times run 0 to 31.875 seconds and round to
    eighths of a second.
  - `carrier` (string, optional): `"camera"` (default) — the viewer
    rides a MovingCamera; `"mover"` — an existing thing rides the path.
  - `move_tid` (integer, optional): required for `"mover"`, forbidden
    for `"camera"`: the tid of the thing to move; a thing with that tid
    must already stand on the map.
  - `look_at_tid` (integer, optional): camera-only: the tid of the
    thing the camera looks at while it moves.
  - `smooth` (boolean, optional): default `true` — the path curves
    smoothly through the points; `false` walks straight lines.
  - `loop` (boolean, optional): default `false`; with `true` the last
    point links back to the first, looping the path.
  - `start_line`, `view_line` (integer, optional): plain linedef indices
    dressed to start and show the path. A line that already carries a
    special, or the same line twice, refuses with `conflict`.
  - `engine` (string, optional): the engine the call targets.
- Returns:

  ```json
  {
    "engine": "uzdoom",
    "points": [
      { "thing": 2, "tid": 1 },
      { "thing": 3, "tid": 2 },
      { "thing": 4, "tid": 3 },
      { "thing": 5, "tid": 4 },
      { "thing": 6, "tid": 5 }
    ],
    "carrier_thing": 7,
    "carrier_tid": 6,
    "total_seconds": 6,
    "warnings": [],
    "next_steps": [ ... ],
    "map": "MAP01",
    "nodes_invalidated": false,
    "copied_to_working": true
  }
  ```

  `points` lists every chain point in chain order with its thing index
  and fresh tid; the tids come from the lowest free run the map leaves,
  consecutive, and the carrier takes the run's last slot. `total_seconds`
  is the path's whole time — every point's travel and hold. For a smooth
  path without `loop`, the first and last rows are the two curve-only
  points the tool added itself (see below), so a three-point path
  answers five rows. `next_steps` carries the exact `edit_linedef`
  special and args for each undressed trigger line, or the playtest note
  once both are dressed.
- Errors: `conflict` for an engine without the `udmf_fields` capability,
  a non-`UDMF` map, a trigger line that already carries a special, or
  `start_line` and `view_line` naming the same line; `not_found` for an
  unknown map, a linedef index past the block, or a `move_tid` no thing
  carries; `invalid_argument` for a point count outside 2 to 64, a pitch
  outside -89 to 89, a time outside 0 to 31.875 seconds, a carrier whose
  parameters do not match it (`move_tid` without `"mover"`, a
  `"mover"` without `move_tid` or with `look_at_tid`), or a curve point
  mirrored out of the coordinate range.

## Curve points, heights and loops

You give only the points the camera should visit. The engine's smooth
curve needs one extra point before the start and one after the end, and
for a smooth path without `loop` the tool adds them itself: each is the
mirror of its neighbour through the path's first or last point (so the
curve leaves and enters the path along its own direction), asking for no
facing, pitch or time of its own. They are reported as the first and
last rows of `points`. A straight path needs no extras, and a loop
closes the curve by linking the last point back to the first — no
extras either. Note that the engine's spline wants four chain nodes, so
a smooth loop needs at least four points of its own; a straight path or
a smooth path without `loop` never hits that floor.

Points may sit outside every sector — cameras fly through walls — but
then the engine has no floor under them to measure from: their `z` is
read as an absolute height, and the result warns about every such point.
Inside a sector, `z` is the height above that sector's floor.