# Dialogue tools

`UZDoom` shows Strife-style NPC conversations in any game. They live in a
map block's `DIALOGUE` lump as `USDF`, a `UDMF`-like text with nested
blocks. The two dialogue tools let you write those conversations as JSON:
`set_dialogue` stores them, `get_dialogue` reads them back. Actors and
items are `ZScript`/`DECORATE` class names such as `Clip`, `RedCard`,
`Medikit` or `Zombieman`.

## The lump and the engine

The lump sits in a `UDMF` map block between `TEXTMAP` and `ENDMAP`; the
block's directory order after a write is `TEXTMAP`, `DIALOGUE`, `ENDMAP`.
Both tools are `[UZDoom]` tools: they need an engine that carries the
`dialogue` capability, so call `set_engine` with `"uzdoom"` once, or pass
`engine: "uzdoom"` per call (see `reference/engines.md`). A vanilla
session refuses with `conflict` naming `set_engine`.

`set_dialogue` additionally requires the map to be a `Hexen`-family
`UDMF` block: a binary map refuses with `conflict` and the hint
`run convert_map_format with to: "udmf", namespace: "zdoom"`. The write
always declares namespace `ZDoom` and is one undoable edit that never
invalidates nodes (`nodes_invalidated` stays `false`). `get_dialogue`
reads any map: a block without the lump — including every binary block —
answers `present: false` with the empty dialogue.

## Worked example: a merchant

A merchant with two pages: the first greets and offers a trade that costs
10 gold and jumps to the second, the second says goodbye.

```json
{
  "conversations": [
    {
      "actor": "Merchant",
      "id": 1,
      "pages": [
        {
          "name": "Greeting",
          "dialog": "Looking to buy?",
          "choices": [
            {
              "text": "Trade",
              "cost": [{ "item": "Gold", "amount": 10 }],
              "nextpage": 2
            }
          ]
        },
        {
          "dialog": "Fare well.",
          "goodbye": "Until next time."
        }
      ]
    }
  ]
}
```

Pass that object to `set_dialogue` (with `map` when the session does not
default to it) and the tool reports:

```json
{
  "engine": "uzdoom",
  "conversations": 1,
  "added": 1,
  "replaced": 0,
  "removed": 0,
  "warnings": [],
  "map": "MAP01",
  "nodes_invalidated": false,
  "copied_to_working": false
}
```

`get_dialogue` then returns the same document under `dialogue`, with
`present: true`. Pages are numbered from 1 in written order; `nextpage`
and `link` name those numbers.

## Attaching a conversation to a thing

A conversation reaches the player one of three ways:

- **Class match**: the player starts it by using a thing whose actor
  class matches the conversation's `actor` — provided the actor is not
  hostile (e.g. a `friend` thing or a non-monster). No per-thing wiring
  is needed: every thing of a matching class starts the conversation.
- **Line special 18** (`StartConversation`, TID and face-talker
  arguments): wire a linedef with `edit_linedef` (`special: 18`,
  `args: [<tid>, <face talker>]`) and the line starts the conversation
  with the thing carrying that TID.
- **The UDMF `conversation` thing field**: a conversation with an `id`
  can be given to a single thing through its `conversation` field. Map
  edits preserve that field (unmodelled `UDMF` thing fields ride along
  in the map model), but no cyberdemon tool writes it yet — a map that
  already carries it keeps it through every edit.

## `get_dialogue`

- Purpose: read one map's conversation document.
- Arguments:
  - `map` (string, optional): the map to read; defaults like every map
    tool (the active map, else the merged view's only map).
  - `engine` (string, optional): the engine the call targets.
- Returns:

  ```json
  {
    "engine": "uzdoom",
    "map": "MAP01",
    "present": true,
    "dialogue": { "namespace": "ZDoom", "conversations": [ ... ] },
    "warnings": [ ... ]
  }
  ```

  Without the lump, `present` is `false` and `dialogue` is the empty
  document. `warnings` carries the checks' rows (see below).
- Errors: `conflict` for an engine without the `dialogue` capability;
  `not_found` for an unknown map; `format_error` when the stored lump is
  no readable `USDF` — the hint names `set_dialogue` with
  `mode: "replace_all"` as the overwrite.

## `set_dialogue`

- Purpose: write one map's conversation document as a single undoable
  edit.
- Arguments:
  - `map` (string, optional): the map to write; defaults like every map
    tool.
  - `conversations` (array, required): the conversations, in the order
    they should appear; the merchant shape above per row.
  - `mode` (string, optional): `"merge"` (default) — a conversation
    replaces the stored one with the same `actor` and `id` (the actor
    matched case-insensitively), the others stay; `"replace_all"` — the
    list becomes the whole dialogue, and an empty list removes the lump.
    The stored document's `include` lines and unknown top-level fields
    carry over in both modes.
  - `engine` (string, optional): the engine the call targets.
- Returns: `engine`, `map`, `conversations` (the total after the step),
  `added`, `replaced`, `removed`, `warnings`, and the standard edit
  fragment (`map`, `nodes_invalidated`, `copied_to_working`). `added`
  counts appended conversations, `replaced` stored ones an incoming
  conversation took over, `removed` stored ones the step dropped
  (`replace_all` only).
- Errors:
  - `invalid_argument` for an unknown `mode`, listing `"merge"` and
    `"replace_all"`;
  - `invalid_argument` naming the wire path for a conversation that can
    never be stored: an empty `actor`
    (`conversations[0]: ...`), a choice without `text`
    (`conversations[0].pages[0].choices[0]: ...`), over five arguments,
    or a `nextpage`/`link` outside the conversation's pages;
  - `conflict` for an engine without the `dialogue` capability, or for a
    map that is not a `Hexen`-family `UDMF` block.

## Checks and warnings

The tools refuse only the four shapes a dialogue can never hold (the
`invalid_argument` list above). Everything else `check` finds comes back
as a warning, never a refusal: a conversation without pages, a page
without `dialog` and without choices, and conversations that share one
actor while none of them carries an `id`. Each warning names its path,
e.g. `conversations[0].pages[1]`.

One more warning class: an `actor` that is not a known class. The check
gathers the class names the session's custom sources define — the
`DECORATE` actors, the `ZScript` classes and the MAPINFO `DoomEdNums`
entries — and warns for every conversation whose actor none of them
names. When the session defines no custom classes at all, the check is
skipped rather than guessed, so a stock-actor map stays warning-free.
