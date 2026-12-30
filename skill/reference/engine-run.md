# Engine run tools

`check_with_engine` compiles the session's ZScript, DECORATE and
definition lumps in the user's own UZDoom and reports what the port says.
It is optional: everything else in the server works without it, and the
call refuses with `not_found` when no program is configured.

## Configuring the program

Cyberdemon never ships UZDoom. The program is found through:

1. `CYBERDEMON_ENGINE_UZDOOM` — an absolute path to the `uzdoom` binary;
   a relative path or a missing file refuses with `invalid_argument`;
2. otherwise, `PATH` searched for `uzdoom`.

Nothing found refuses with `not_found`: install UZDoom, or set
`CYBERDEMON_ENGINE_UZDOOM` to its full path and restart the server.

## `check_with_engine`

- Purpose: run the user's UZDoom over the session — the IWAD, the
  resource layers and the working archive staged as `project.wad` — with
  `-norun -errorlog`, and parse its output. A script check usually takes
  10 to 20 seconds; `timeout_seconds` caps the run and a killed run
  reports `timed_out: true`.
- Arguments:
  - `engine` (string, optional): the engine to run, `"uzdoom"`, matched
    case-insensitively; defaults to the session's engine. A session on
    `vanilla` refuses with `conflict` and the `set_engine` hint.
  - `timeout_seconds` (number, optional): how long to wait before
    killing the engine; default 60, range 5 to 300. Out-of-range values
    refuse with `invalid_argument` before anything runs.
- Returns:

  ```json
  {
    "engine": "uzdoom",
    "ok": true,
    "exit_code": 57,
    "timed_out": false,
    "elapsed_ms": 12340,
    "errors": [],
    "errors_omitted": 0,
    "warnings": [],
    "warnings_omitted": 0,
    "log_tail": "the last 40 lines of the engine output",
    "next_steps": []
  }
  ```

  `ok` is true when the engine exited 57 — its clean `-norun` compile
  code, `1337 & 0xFF` — with no errors; warnings never fail the check.
  Each message list is capped at 100 rows and `errors_omitted` /
  `warnings_omitted` count the rest. A message carries `severity`
  (`"error"` or `"warning"`), the `lump` it names (the file prefix
  stripped: `project.wad:ZSCRIPT` gives `ZSCRIPT`, and a PK3 source
  keeps its inner path), its `line` when the form carries one, and its
  `message` text.
- A failed check is a successful call with `ok: false` and `next_steps`:
  read the lump with `get_lump`, fix it with `edit_zscript` or
  `edit_decorate`, run the check again. Only a missing program, a
  missing IWAD or an IO failure is an error: the no-IWAD refusal is a
  `conflict` pointing at `open_iwad`, and an empty session still runs.