# Engines tools

The source-port registry and the session's target engine. Cyberdemon
supports features only some source ports have — `UZDoom` (the GZDoom
successor) first — so every port-only tool asks the registry what the
session's engine carries instead of assuming a port.

## The session engine

The session's engine is session state, like the render settings and the
texture theme: it is not part of any WAD, not undoable, and opening or
saving archives does not reset it. It starts at `vanilla` — any port, only
the features every engine shares — and `get_session_info` reports it under
`engine`. Switching it drops the cached definitions: `get_thing_types`
(and every tool that resolves thing names or validates types) answers
with the new engine's rows at once, its editor things folded in. Port-only
tools refuse with `conflict` while it lacks their feature; the refusal
names the capability, the engine the call targets and the engines that do
carry it, with a hint like:

```
pass engine: "uzdoom", or call set_engine once if the project targets UZDoom
```

## Per-call override versus `set_engine`

A port-only tool takes an optional `engine` string for a single call; the
value wins over the session's engine for that call and changes nothing
else. `set_engine` switches the session's engine itself, which is what you
want when the whole project targets one port: state it once, then every
`[UZDoom]`-marked tool accepts calls without a parameter.

## The label convention

A tool that only works for some engines starts its description with the
engine label in brackets — `[UZDoom] ` — and its result carries
`"engine": "uzdoom"`, the wire name of the engine the call ran against.
`list_engines` and `set_engine` are general: they carry no bracket and
work against any session.

## `list_engines`

- Purpose: read the engine registry — which engine the session builds for
  and every registered engine with what it carries.
- Arguments: none.
- Returns:

  ```json
  {
    "current": "vanilla",
    "engines": [
      {
        "engine": "vanilla",
        "label": "Vanilla",
        "summary": "Any port: only features every engine shares",
        "parent": null,
        "namespaces": ["doom", "heretic", "strife", "hexen"],
        "capabilities": []
      },
      {
        "engine": "uzdoom",
        "label": "UZDoom",
        "summary": "UZDoom and compatible ZDoom-family ports",
        "parent": "vanilla",
        "namespaces": ["zdoom", "zdoomtranslated", "vavoom",
                        "doom", "heretic", "strife", "hexen"],
        "capabilities": ["udmf_fields", "slopes", "... every capability ..."]
      }
    ]
  }
  ```

  `namespaces` and `capabilities` include the inherited ones: an engine's
  own rows first, then its ancestors'. `parent` is `null` at the root.
- Errors: none.

## `set_engine`

- Purpose: switch the engine the session builds for.
- Arguments:
  - `engine` (string, required): the engine's wire name,
    `"vanilla"` or `"uzdoom"`, matched case-insensitively.
- Returns:

  ```json
  {
    "engine": "uzdoom",
    "label": "UZDoom",
    "previous": "vanilla",
    "capabilities": ["udmf_fields", "slopes", "... every capability ..."]
  }
  ```

  `previous` is the engine the session built for before the call.
- Errors: `invalid_argument` for a name no registered engine carries; the
  message lists every accepted name (`"vanilla"`, `"uzdoom"`).

## Adding an engine

Engines arrive as registry rows: one label, summary, parent, lump
namespaces and capabilities each. `list_engines` answers for whatever the
registry holds; a port-only tool's bracket names the label its feature
needs, and the `conflict` refusal names the engines that do carry it.