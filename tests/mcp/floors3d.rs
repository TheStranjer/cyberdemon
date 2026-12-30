//! The `floors3d` tool group as seen by a real MCP client: the solid
//! slab build on the `UDMF` `zdoom` fixture `MAP03` (the control sector
//! drawn outside the map, the special-160 line, the minted tag and the
//! openings), the second slab stacking on the shared tag in its own
//! cell, the two-target build with its `moreids` stamp, the water
//! defaults, the refusal catalogue (vanilla engine, binary and
//! `doom`-namespace maps, heights, targets, ranges and wire names), the
//! overlap warning, the untouched rest of the map, the one-step undo and
//! `validate_map` health.

use std::path::Path;

use rmcp::RoleClient;
use rmcp::service::RunningService;
use serde_json::{Value, json};

use crate::fixtures::{iwad, pwad_map_formats};
use crate::support::{call, call_err, connect, path_arg};

/// A connected client for one test.
type Client = RunningService<RoleClient, ()>;

/// Open the map-format fixture (`UDMF` `MAP03`, binary `Hexen` `MAP04`)
/// and set the engine to `UZDoom`.
async fn uzdoom_formats(dir: &Path) -> Client {
    let client = connect().await;
    let extra = pwad_map_formats(dir);
    call(&client, "open_iwad", path_arg(&extra)).await;
    call(&client, "set_engine", json!({ "engine": "uzdoom" })).await;
    client
}

/// The base arguments: `MAP03`, sector 0, a solid slab at 64..80 wearing
/// explicit dressings (the fixture archive carries no flats or textures,
/// so the theme would answer `"-"` there).
fn base_args() -> Value {
    json!({
        "map": "MAP03",
        "sectors": 0,
        "bottom": 64,
        "top": 80,
        "top_flat": "SLABTOP",
        "bottom_flat": "SLABOTM",
        "side_texture": "BRIDGE",
    })
}

/// The rows of one `assemble_map` block (`sectors`, `linedefs`,
/// `things`) for `map` at `scope`.
async fn rows(client: &Client, map: &str, scope: &str, include: &str) -> Vec<Value> {
    let report = call(
        client,
        "assemble_map",
        json!({"map": map, "scope": scope, "include": [include]}),
    )
    .await;
    report[include]
        .as_array()
        .expect("the block is an array")
        .clone()
}

/// The row at the index a report field names, or a refusal naming it.
fn row_at<'rows>(rows: &'rows [Value], index: &Value, field: &str) -> &'rows Value {
    let position = usize::try_from(index.as_u64().expect("an index")).expect("the index fits");
    rows.get(position)
        .unwrap_or_else(|| panic!("{field} names the missing row {position}"))
}

/// Every warning string of a result, in order.
fn warnings_of(result: &Value) -> Vec<String> {
    result["warnings"]
        .as_array()
        .expect("warnings is an array")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// Requires `add_3d_floor` to refuse `args` with `code` and a message
/// carrying `needle`, and hands back the refusal's `(message, hint)`
/// pair for the tests that check either beyond the needle.
async fn refuse(client: &Client, args: Value, code: &str, needle: &str) -> (String, String) {
    let (got_code, message, hint) = call_err(client, "add_3d_floor", args).await;
    assert_eq!(got_code, code, "the refusal code for {needle:?}");
    assert!(
        message.contains(needle),
        "the refusal for {needle:?} must carry it: {message}"
    );
    (message, hint)
}

#[tokio::test]
async fn a_solid_slab_lands_in_the_target_sector() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let out = call(&client, "add_3d_floor", base_args()).await;
    assert_eq!(out["engine"], json!("uzdoom"), "the engine echo");
    assert_eq!(out["map"], json!("MAP03"), "the edited map");
    assert_eq!(out["kind"], json!("solid"), "the canonical kind");
    assert_eq!(out["top"], json!(80_i32), "the slab top");
    assert_eq!(out["bottom"], json!(64_i32), "the slab bottom");
    assert_eq!(out["sectors"], json!([0_i32]), "the targets echo back");
    assert_eq!(
        out["tag"],
        json!(2_i32),
        "a fresh tag above the fixture's 1"
    );
    assert_eq!(
        out["control_sector"],
        json!(2_i32),
        "the control sector is appended"
    );
    assert_eq!(
        out["openings"],
        json!({ "0": [[0_i32, 64_i32], [80_i32, 128_i32]] }),
        "the gaps under and above the slab"
    );
    let warnings = warnings_of(&out);
    assert_eq!(warnings.len(), 1_usize, "the 48-unit ceiling gap warns");
    assert!(
        warnings[0].contains("sector 0"),
        "the warning names the sector: {}",
        warnings[0]
    );
    assert_eq!(
        out["nodes_invalidated"],
        json!(true),
        "the square is new geometry"
    );
    assert_eq!(
        out["copied_to_working"],
        json!(true),
        "the block was copied in"
    );
    assert_eq!(
        out["next_steps"].as_array().map(Vec::len),
        Some(2_usize),
        "the result hands the next steps"
    );
}

#[tokio::test]
async fn the_solid_slab_dresses_the_control_sector_and_its_first_line() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let out = call(&client, "add_3d_floor", base_args()).await;
    let lines = rows(&client, "MAP03", "working", "linedefs").await;
    let line = row_at(&lines, &out["control_line"], "control_line");
    assert_eq!(
        line["special"],
        json!(160_i32),
        "the Sector_Set3DFloor special"
    );
    assert_eq!(
        line["args"],
        json!([2_i32, 1_i32, 0_i32, 255_i32, 0_i32]),
        "tag, solid style, no flags, opaque, zero high byte"
    );
    assert_eq!(
        line["front"]["sector"],
        json!(2_i32),
        "the control sector fronts the special line"
    );
    assert_eq!(
        line["front"]["middle"],
        json!("BRIDGE"),
        "the side texture dresses the slab's side"
    );

    let sectors = rows(&client, "MAP03", "working", "sectors").await;
    assert_eq!(sectors.len(), 3_usize, "two rooms plus the control");
    let control = sectors.get(2).expect("the control sector");
    assert_eq!(
        control["floor_height"],
        json!(64_i32),
        "the control's floor"
    );
    assert_eq!(
        control["ceiling_height"],
        json!(80_i32),
        "the control's ceiling"
    );
    assert_eq!(control["floor_flat"], json!("SLABOTM"), "the bottom flat");
    assert_eq!(control["ceiling_flat"], json!("SLABTOP"), "the top flat");
    assert_eq!(control["light"], json!(160_i32), "the first target's light");
    assert_eq!(control["tag"], json!(0_i32), "the control carries no tag");
    assert_eq!(
        sectors.first().expect("sector 0")["tag"],
        json!(2_i32),
        "the minted tag went into the free slot"
    );
}

#[tokio::test]
async fn two_slabs_stack_on_the_shared_tag_in_different_cells() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let first = call(&client, "add_3d_floor", base_args()).await;
    let mut second_args = base_args();
    second_args["bottom"] = json!(96_i32);
    second_args["top"] = json!(112_i32);
    let second = call(&client, "add_3d_floor", second_args).await;
    assert_eq!(second["tag"], first["tag"], "the shared tag is reused");
    assert_ne!(
        second["control_sector"], first["control_sector"],
        "two control sectors in different cells"
    );
    assert_ne!(second["control_line"], first["control_line"]);
    assert_eq!(
        second["openings"],
        json!({ "0": [[0_i32, 64_i32], [80_i32, 96_i32], [112_i32, 128_i32]] }),
        "three gaps between the two slabs"
    );
    let sectors = rows(&client, "MAP03", "working", "sectors").await;
    assert_eq!(sectors.len(), 4_usize, "two rooms plus two controls");
    let first_cell = row_at(&sectors, &first["control_sector"], "control_sector")["bbox"].clone();
    let second_cell = row_at(&sectors, &second["control_sector"], "control_sector")["bbox"].clone();
    assert_ne!(first_cell, second_cell, "the two cells differ");
}

#[tokio::test]
async fn an_overlap_with_an_existing_solid_slab_warns() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    call(&client, "add_3d_floor", base_args()).await;
    let mut args = base_args();
    args["bottom"] = json!(72_i32);
    args["top"] = json!(96_i32);
    let out = call(&client, "add_3d_floor", args).await;
    let warnings = warnings_of(&out);
    assert!(
        warnings
            .iter()
            .any(|warning| { warning.contains("overlaps the existing solid slab 64..80") }),
        "the overlap warning rides along: {warnings:?}"
    );
}

#[tokio::test]
async fn two_target_sectors_share_one_control_and_the_taken_tag_gains_moreids() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let mut args = base_args();
    args["sectors"] = json!([0_i32, 1_i32]);
    let out = call(&client, "add_3d_floor", args).await;
    assert_eq!(out["tag"], json!(2_i32), "the mixed tags mint one");
    assert_eq!(out["sectors"], json!([0_i32, 1_i32]), "both targets echo");
    assert_eq!(
        out["openings"],
        json!({
            "0": [[0_i32, 64_i32], [80_i32, 128_i32]],
            "1": [[32_i32, 64_i32], [80_i32, 128_i32]],
        }),
        "both rooms hold the slab"
    );
    let warnings = warnings_of(&out);
    assert_eq!(
        warnings.len(),
        3_usize,
        "sector 0's ceiling gap and sector 1's two gaps: {warnings:?}"
    );
    let sectors = rows(&client, "MAP03", "working", "sectors").await;
    assert_eq!(
        sectors[0]["tag"],
        json!(2_i32),
        "the free-tag target takes it directly"
    );
    assert_eq!(
        sectors[1]["tag"],
        json!(1_i32),
        "the taken tag stays on its sector"
    );
    let textmap = call(
        &client,
        "get_lump",
        json!({ "name": "TEXTMAP", "scope": "working", "format": "text" }),
    )
    .await;
    let text = textmap["text"].as_str().expect("the TEXTMAP text");
    assert!(
        text.contains("moreids = \"2\""),
        "the minted tag rides moreids: {text}"
    );
}

#[tokio::test]
async fn a_second_build_over_taken_tags_keeps_them_and_stamps_moreids() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    // The first build mints tag 2 into sector 0's free tag slot.
    call(&client, "add_3d_floor", base_args()).await;
    // The second build targets both rooms: sector 0 carries 2 and sector
    // 1 carries 1, so a fresh tag 3 mints and both taken tags stay while
    // the new one rides `moreids`.
    let mut args = base_args();
    args["sectors"] = json!([0_i32, 1_i32]);
    let out = call(&client, "add_3d_floor", args).await;
    assert_eq!(out["tag"], json!(3_i32), "one above the highest tag 2");
    let sectors = rows(&client, "MAP03", "working", "sectors").await;
    assert_eq!(sectors[0]["tag"], json!(2_i32), "sector 0 keeps its tag");
    assert_eq!(sectors[1]["tag"], json!(1_i32), "sector 1 keeps its tag");
    let textmap = call(
        &client,
        "get_lump",
        json!({ "name": "TEXTMAP", "scope": "working", "format": "text" }),
    )
    .await;
    let text = textmap["text"].as_str().expect("the TEXTMAP text");
    assert_eq!(
        text.matches("moreids = \"3\"").count(),
        2_usize,
        "both taken-tag sectors carry the minted tag in moreids: {text}"
    );
}

#[tokio::test]
async fn water_defaults_to_swimmable_semi_transparent_and_draws_inside() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let args = json!({
        "map": "MAP03",
        "sectors": 0,
        "bottom": 64,
        "top": 80,
        "kind": "water",
    });
    let out = call(&client, "add_3d_floor", args).await;
    assert_eq!(out["kind"], json!("water"), "the kind echo");
    let lines = rows(&client, "MAP03", "working", "linedefs").await;
    let line = row_at(&lines, &out["control_line"], "control_line");
    assert_eq!(
        line["args"],
        json!([2_i32, 6_i32, 0_i32, 128_i32, 0_i32]),
        "swimmable plus the draw-inside bit, alpha 128"
    );
    assert_eq!(
        out["openings"],
        json!({ "0": [[0_i32, 128_i32]] }),
        "water blocks nothing, so the room stays whole"
    );
    let sectors = rows(&client, "MAP03", "working", "sectors").await;
    let control = row_at(&sectors, &out["control_sector"], "control_sector");
    assert_eq!(
        control["floor_flat"],
        json!("-"),
        "the theme's floor flat answers \"-\" in this archive"
    );
    assert_eq!(
        control["ceiling_flat"],
        json!("-"),
        "bottom_flat defaults to top_flat, and the theme's top flat too"
    );
}

#[tokio::test]
async fn a_vanilla_session_is_refused_naming_the_capable_engines() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = connect().await;
    let extra = pwad_map_formats(dir.path());
    call(&client, "open_iwad", path_arg(&extra)).await;
    let (message, hint) = refuse(&client, base_args(), "conflict", "three_d_floors").await;
    assert!(
        message.contains("Vanilla"),
        "the refusal names the targeted engine: {message}"
    );
    assert!(
        hint.contains("uzdoom"),
        "the hint names the engine that carries it: {hint}"
    );
}

#[tokio::test]
async fn a_binary_map_is_refused_naming_the_conversion() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let mut args = base_args();
    args["map"] = json!("MAP04");
    let (_message, hint) = refuse(&client, args, "conflict", "MAP04 is a binary hexen map").await;
    assert!(
        hint.contains("convert_map_format"),
        "the hint leads to the conversion: {hint}"
    );
}

#[tokio::test]
async fn a_doom_namespace_udmf_map_is_refused() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = connect().await;
    let base = iwad(dir.path());
    call(&client, "open_iwad", path_arg(&base)).await;
    call(&client, "set_engine", json!({ "engine": "uzdoom" })).await;
    call(
        &client,
        "convert_map_format",
        json!({ "map": "MAP01", "to": "udmf" }),
    )
    .await;
    let args = json!({ "map": "MAP01", "sectors": 0, "bottom": 64, "top": 80 });
    refuse(&client, args, "conflict", "Doom flag tables").await;
}

#[tokio::test]
async fn the_height_and_byte_range_refusals_carry_their_instructions() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let mut upside_down = base_args();
    upside_down["bottom"] = json!(80_i32);
    upside_down["top"] = json!(64_i32);
    refuse(
        &client,
        upside_down,
        "invalid_argument",
        "top 64 is not above bottom 80",
    )
    .await;
    for (field, value, needle) in [
        ("alpha", 300_i32, "alpha 300 is outside 0..=255"),
        ("light", -1_i32, "light -1 is outside 0..=255"),
    ] {
        let mut args = base_args();
        args[field] = json!(value);
        refuse(&client, args, "invalid_argument", needle).await;
    }
}

#[tokio::test]
async fn the_target_refusals_carry_their_instructions() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let mut above = base_args();
    above["bottom"] = json!(200_i32);
    above["top"] = json!(250_i32);
    refuse(&client, above, "conflict", "does not touch sector 0").await;

    let stray = json!({ "map": "MAP03", "sectors": 9, "bottom": 64, "top": 80 });
    refuse(&client, stray, "not_found", "sector 9").await;

    let empty = json!({ "map": "MAP03", "sectors": [], "bottom": 64, "top": 80 });
    refuse(&client, empty, "invalid_argument", "index list is empty").await;

    let first = call(&client, "add_3d_floor", base_args()).await;
    let selfish = json!({
        "map": "MAP03",
        "sectors": first["control_sector"],
        "bottom": 96,
        "top": 112,
    });
    refuse(
        &client,
        selfish,
        "conflict",
        "is itself a 3D-floor control sector",
    )
    .await;
}

#[tokio::test]
async fn the_wire_refusals_list_their_accepted_names() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let mut lava = base_args();
    lava["kind"] = json!("lava");
    refuse(
        &client,
        lava,
        "invalid_argument",
        "unknown kind \"lava\": pass one of \"solid\", \"water\", \"nonsolid\"",
    )
    .await;

    let mut shadow = base_args();
    shadow["flags"] = json!(["shadow"]);
    refuse(
        &client,
        shadow,
        "invalid_argument",
        "unknown flags[0] \"shadow\": pass one of \"no_shadow\", \"fog\", \"thin\", \"additive\", \"fade_walls\", \"no_damage\"",
    )
    .await;

    let mut blank = base_args();
    blank["side_texture"] = json!("");
    refuse(&client, blank, "invalid_argument", "texture name is empty").await;

    let mut gzdoom = base_args();
    gzdoom["engine"] = json!("gzdoom");
    refuse(
        &client,
        gzdoom,
        "invalid_argument",
        "unknown engine \"gzdoom\": pass one of \"vanilla\", \"uzdoom\"",
    )
    .await;

    let nowhere = json!({ "map": "MAP99", "sectors": 0, "bottom": 64, "top": 80 });
    refuse(&client, nowhere, "not_found", "no map block named MAP99").await;
}

#[tokio::test]
async fn the_rest_of_the_map_is_untouched() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    let before_sectors = rows(&client, "MAP03", "merged", "sectors").await;
    let before_things = rows(&client, "MAP03", "merged", "things").await;
    let before_lines = rows(&client, "MAP03", "merged", "linedefs").await;
    call(&client, "add_3d_floor", base_args()).await;
    let after_sectors = rows(&client, "MAP03", "working", "sectors").await;
    let after_things = rows(&client, "MAP03", "working", "things").await;
    let after_lines = rows(&client, "MAP03", "working", "linedefs").await;

    assert_eq!(
        after_things, before_things,
        "the room's things are untouched"
    );
    assert_eq!(before_lines.len(), 7_usize, "the fixture's seven lines");
    assert_eq!(
        after_lines.len(),
        11_usize,
        "the seven originals plus the control square's four"
    );
    assert_eq!(after_sectors.len(), 3_usize, "two rooms plus the control");
    for (before, after) in before_sectors
        .iter()
        .zip(after_sectors.iter().take(2_usize))
    {
        for field in [
            "floor_height",
            "ceiling_height",
            "floor_flat",
            "ceiling_flat",
            "light",
        ] {
            assert_eq!(
                after[field], before[field],
                "the room's {field} survives the build"
            );
        }
    }
}

#[tokio::test]
async fn the_slab_undoes_as_one_step() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    call(&client, "add_3d_floor", base_args()).await;
    let undone = call(&client, "undo", json!({})).await;
    assert_eq!(
        undone["undone"],
        json!(["add 3d solid floor to sectors 0"]),
        "the whole build rolls back together"
    );
    let (code, _, _) = call_err(
        &client,
        "assemble_map",
        json!({"map": "MAP03", "scope": "working", "include": ["sectors"]}),
    )
    .await;
    assert_eq!(code, "not_found", "the copy went with it");
    let merged = call(
        &client,
        "assemble_map",
        json!({"map": "MAP03", "scope": "merged", "include": ["sectors"]}),
    )
    .await;
    let sectors = merged["sectors"].as_array().expect("sectors");
    assert_eq!(sectors.len(), 2_usize, "the fixture is back");
    assert_eq!(
        sectors[0]["tag"],
        json!(0_i32),
        "the minted tag is gone with the build"
    );
}

#[tokio::test]
async fn validate_map_reports_no_new_errors() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let client = uzdoom_formats(dir.path()).await;
    call(&client, "add_3d_floor", base_args()).await;
    let report = call(
        &client,
        "validate_map",
        json!({ "map": "MAP03", "scope": "working" }),
    )
    .await;
    let errors: Vec<String> = report["issues"]
        .as_array()
        .expect("an issue list")
        .iter()
        .filter(|issue| issue["severity"] == json!("error"))
        .filter_map(|issue| issue["code"].as_str().map(str::to_owned))
        .collect();
    assert!(errors.is_empty(), "no new errors: {errors:?}");
}
