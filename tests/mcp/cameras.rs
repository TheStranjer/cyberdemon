//! The `cameras` tool group as seen by a real MCP client: the cutscene
//! camera paths `add_camera_path` builds on the map-formats fixture's
//! `UDMF` `MAP03` — the three-point camera with both trigger lines and
//! every row it lands, the mover and look-at carriers, the loop and
//! straight shapes, the absolute-height warning, the line conflicts, the
//! point-count and `move_tid` refusals, the undo, and the vanilla
//! refusal.

use std::path::Path;

use rmcp::RoleClient;
use rmcp::service::RunningService;
use serde_json::{Value, json};

use crate::fixtures::pwad_map_formats;
use crate::support::{call, call_err, connect, path_arg};

/// A connected client for one test.
type Client = RunningService<RoleClient, ()>;

/// Open the map-format fixture's `UDMF` `MAP03` over a fresh working
/// archive and put the session on `UZDoom`.
async fn camera_session(dir: &Path) -> Client {
    let client = connect().await;
    let extra = pwad_map_formats(dir);
    call(&client, "open_iwad", path_arg(&extra)).await;
    call(&client, "new_wad", json!({})).await;
    call(&client, "set_engine", json!({"engine": "uzdoom"})).await;
    client
}

/// The three-point hall arguments: a bend across `MAP03`'s hall, every
/// point strictly inside sector 0.
fn three_point_args() -> Value {
    json!({
        "map": "MAP03",
        "points": [
            {"x": 96_i32, "y": 128_i32},
            {"x": 160_i32, "y": 64_i32},
            {"x": 224_i32, "y": 128_i32}
        ]
    })
}

/// The working `MAP03` graph's included kinds.
async fn working_graph(client: &Client, include: &[&str]) -> Value {
    call(
        client,
        "assemble_map",
        json!({"map": "MAP03", "scope": "working", "include": include}),
    )
    .await
}

/// The working `MAP03` thing rows, in order.
async fn working_things(client: &Client) -> Vec<Value> {
    working_graph(client, &["things"]).await["things"]
        .as_array()
        .expect("things is an array")
        .clone()
}

/// The working `MAP03` linedef rows, in order.
async fn working_linedefs(client: &Client) -> Vec<Value> {
    working_graph(client, &["linedefs"]).await["linedefs"]
        .as_array()
        .expect("linedefs is an array")
        .clone()
}

/// The thing count of `MAP03` in `scope`.
async fn thing_count(client: &Client, scope: &str) -> Value {
    call(
        client,
        "get_map_summary",
        json!({"map": "MAP03", "scope": scope}),
    )
    .await["counts"]["things"]
        .clone()
}

/// Adds a thing with `tid` to `MAP03`, for the carriers to name.
async fn seed_tid(client: &Client, tid: i32, x: i32, y: i32) {
    call(
        client,
        "add_thing",
        json!({"map": "MAP03", "type": 2001_i32, "x": x, "y": y, "tid": tid}),
    )
    .await;
}

/// The three-point call with both trigger lines dressed, run on a fresh
/// session; answers the client and the report.
async fn camera_with_lines(dir: &Path) -> (Client, Value) {
    let client = camera_session(dir).await;
    let mut args = three_point_args();
    args["start_line"] = json!(0_usize);
    args["view_line"] = json!(2_usize);
    let report = call(&client, "add_camera_path", args).await;
    (client, report)
}

#[tokio::test]
async fn a_three_point_camera_reports_its_frame() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (_client, report) = camera_with_lines(dir.path()).await;
    assert_eq!(report["engine"], json!("uzdoom"), "the engine echo");
    assert_eq!(report["map"], json!("MAP03"), "the edit fragment's map");
    assert_eq!(report["nodes_invalidated"], json!(false), "a property edit");
    assert_eq!(report["copied_to_working"], json!(true), "copy-on-write");
    let points = report["points"].as_array().expect("points is an array");
    assert_eq!(
        points.len(),
        5_usize,
        "the smooth path adds two curve points"
    );
    let tids: Vec<Value> = points.iter().map(|row| row["tid"].clone()).collect();
    assert_eq!(
        tids,
        vec![
            json!(1_i32),
            json!(2_i32),
            json!(3_i32),
            json!(4_i32),
            json!(5_i32)
        ],
        "the lowest free run in chain order"
    );
    assert_eq!(report["carrier_tid"], json!(6_i32), "the run's last tid");
    assert_eq!(
        report["total_seconds"],
        json!(6_i32),
        "three 2-second travels"
    );
    assert!(
        report["warnings"].as_array().expect("warnings").is_empty(),
        "every point stands in a sector"
    );
    let steps = report["next_steps"].as_array().expect("next_steps");
    assert_eq!(steps.len(), 1_usize, "both lines are dressed already");
}

#[tokio::test]
async fn a_three_point_camera_lands_its_points_and_carrier() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (client, _report) = camera_with_lines(dir.path()).await;
    let things = working_things(&client).await;
    assert_eq!(things.len(), 8_usize, "two fixture things plus the path");
    for row in things.iter().take(7).skip(2) {
        assert_eq!(row["type"], json!(9070_i32), "every placed row is a point");
    }
    let carrier = things.get(7).expect("the carrier row");
    assert_eq!(carrier["type"], json!(9072_i32), "the camera carrier");
    assert_eq!(carrier["tid"], json!(6_i32), "the carrier's tid");
    assert_eq!(
        carrier["args"],
        json!([1_i32, 0_i32, 6_i32, 0_i32, 0_i32]),
        "first point tid 1, angles+pitches bits, nothing to look at"
    );
    assert_eq!(
        carrier["x"],
        json!(96_i32),
        "it stands at the client's first point"
    );
    assert_eq!(carrier["y"], json!(128_i32), "on its y");
    assert_eq!(
        things[2]["args"],
        json!([0_i32, 0_i32, 0_i32, 2_i32, 0_i32]),
        "the first curve point links to tid 2 and asks nothing"
    );
    assert_eq!(
        things[3]["args"],
        json!([0_i32, 16_i32, 0_i32, 3_i32, 0_i32]),
        "the client's first point travels the default 16 eighths"
    );
    assert_eq!(
        things[6]["args"],
        json!([0_i32, 0_i32, 0_i32, 0_i32, 0_i32]),
        "the last curve point links to nothing"
    );
}

#[tokio::test]
async fn a_three_point_camera_dresses_its_trigger_lines() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (client, _report) = camera_with_lines(dir.path()).await;
    let lines = working_linedefs(&client).await;
    let start = lines.first().expect("linedef 0");
    assert_eq!(start["special"], json!(130_i32), "Thing_Activate starts it");
    assert_eq!(
        start["args"],
        json!([6_i32, 0_i32, 0_i32, 0_i32, 0_i32]),
        "the carrier's tid"
    );
    let start_names: Vec<&str> = start["flag_names"]
        .as_array()
        .expect("flag names")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        start_names.contains(&"playercross"),
        "the start line is walked over: {start_names:?}"
    );
    assert!(
        !start_names.contains(&"repeatspecial"),
        "and fires once only: {start_names:?}"
    );
    let view = lines.get(2).expect("linedef 2");
    assert_eq!(view["special"], json!(237_i32), "ChangeCamera shows it");
    assert_eq!(
        view["args"],
        json!([6_i32, 1_i32, 1_i32, 0_i32, 0_i32]),
        "everybody, back on move"
    );
}

#[tokio::test]
async fn a_mover_carrier_moves_an_existing_thing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    seed_tid(&client, 5_i32, 64_i32, 192_i32).await;
    let mut args = three_point_args();
    args["carrier"] = json!("mover");
    args["move_tid"] = json!(5_i32);
    let report = call(&client, "add_camera_path", args).await;
    let carrier_index = usize::try_from(
        report["carrier_thing"]
            .as_u64()
            .expect("the carrier thing index"),
    )
    .expect("the index fits");
    let points = report["points"].as_array().expect("points");
    let first_tid = i32::try_from(points[0]["tid"].as_u64().expect("a tid")).expect("the tid fits");
    let things = working_things(&client).await;
    let carrier = things.get(carrier_index).expect("the carrier row");
    assert_eq!(carrier["type"], json!(9074_i32), "the ActorMover carrier");
    assert_eq!(carrier["tid"], report["carrier_tid"], "the run's last tid");
    assert_eq!(
        carrier["args"],
        json!([first_tid, 0_i32, 134_i32, 5_i32, 0_i32]),
        "first point's tid, angles+pitches+non-solid, moves tid 5"
    );
}

#[tokio::test]
async fn a_camera_carrier_looks_at_its_tid() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    seed_tid(&client, 7_i32, 320_i32, 128_i32).await;
    let mut args = three_point_args();
    args["look_at_tid"] = json!(7_i32);
    let report = call(&client, "add_camera_path", args).await;
    let carrier_index = usize::try_from(
        report["carrier_thing"]
            .as_u64()
            .expect("the carrier thing index"),
    )
    .expect("the index fits");
    let things = working_things(&client).await;
    let carrier = things.get(carrier_index).expect("the carrier row");
    assert_eq!(carrier["type"], json!(9072_i32), "the camera carrier");
    assert_eq!(
        carrier["args"],
        json!([1_i32, 0_i32, 6_i32, 7_i32, 0_i32]),
        "args[3] names the thing to look at"
    );
}

#[tokio::test]
async fn a_loop_links_the_last_point_back_to_the_first() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    let mut args = three_point_args();
    args["loop"] = json!(true);
    let report = call(&client, "add_camera_path", args).await;
    let points = report["points"].as_array().expect("points");
    assert_eq!(points.len(), 3_usize, "a loop needs no curve points");
    let things = working_things(&client).await;
    let last = things.get(4).expect("the last point row");
    assert_eq!(
        last["args"],
        json!([0_i32, 16_i32, 0_i32, 1_i32, 0_i32]),
        "the last point's next bytes name the first point's tid 1"
    );
    let carrier = things.get(5).expect("the carrier row");
    let carrier_first = Value::Array(vec![carrier["args"][0].clone(), carrier["args"][1].clone()]);
    assert_eq!(
        carrier_first,
        json!([1_i32, 0_i32]),
        "and the carrier starts the loop at the first point"
    );
}

#[tokio::test]
async fn a_straight_path_walks_lines_and_sets_the_straight_bit() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    let mut args = three_point_args();
    args["smooth"] = json!(false);
    let report = call(&client, "add_camera_path", args).await;
    let points = report["points"].as_array().expect("points");
    assert_eq!(
        points.len(),
        3_usize,
        "a straight path needs no curve points"
    );
    let things = working_things(&client).await;
    let carrier = things.get(5).expect("the carrier row");
    assert_eq!(
        carrier["args"][2],
        json!(7_i32),
        "straight plus the angles and pitches bits"
    );
}

#[tokio::test]
async fn a_point_outside_every_sector_warns_that_its_z_is_absolute() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    let mut args = three_point_args();
    args["smooth"] = json!(false);
    args["points"][1]["x"] = json!(1000_i32);
    args["points"][1]["y"] = json!(1000_i32);
    let report = call(&client, "add_camera_path", args).await;
    let warnings = report["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 1_usize, "one point floats in the void");
    let warning = warnings[0].as_str().expect("a warning string");
    assert!(
        warning.contains("outside every sector") && warning.contains("absolute"),
        "the warning says what z means there: {warning}"
    );
}

#[tokio::test]
async fn too_few_points_are_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    let (code, message, _) = call_err(
        &client,
        "add_camera_path",
        json!({"map": "MAP03", "points": [{"x": 64_i32, "y": 64_i32}]}),
    )
    .await;
    assert_eq!(code, "invalid_argument", "the refusal code");
    assert!(
        message.contains("points holds 1"),
        "the message names the count: {message}"
    );
}

#[tokio::test]
async fn an_unknown_move_tid_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    let mut args = three_point_args();
    args["carrier"] = json!("mover");
    args["move_tid"] = json!(999_i32);
    let (code, message, _) = call_err(&client, "add_camera_path", args).await;
    assert_eq!(code, "not_found", "the refusal code");
    assert!(
        message.contains("no thing with tid 999"),
        "the message names the tid: {message}"
    );
}

#[tokio::test]
async fn a_trigger_line_that_carries_a_special_is_a_conflict() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    call(
        &client,
        "edit_linedef",
        json!({"map": "MAP03", "index": 0_usize, "special": 124_i32}),
    )
    .await;
    let mut args = three_point_args();
    args["start_line"] = json!(0_usize);
    let (code, message, _) = call_err(&client, "add_camera_path", args).await;
    assert_eq!(code, "conflict", "the refusal code");
    assert!(
        message.contains("already carries special 124"),
        "the message names the special: {message}"
    );
}

#[tokio::test]
async fn undo_takes_the_whole_path_back() {
    let dir = tempfile::tempdir().expect("temp dir");
    let client = camera_session(dir.path()).await;
    assert_eq!(
        thing_count(&client, "merged").await,
        json!(2_i32),
        "the start"
    );
    call(&client, "add_camera_path", three_point_args()).await;
    assert_eq!(
        thing_count(&client, "working").await,
        json!(8_i32),
        "the path"
    );
    call(&client, "undo", json!({})).await;
    let (code, _, _) = call_err(
        &client,
        "get_map_summary",
        json!({"map": "MAP03", "scope": "working"}),
    )
    .await;
    assert_eq!(code, "not_found", "the undo sheds the copied block again");
    assert_eq!(
        thing_count(&client, "merged").await,
        json!(2_i32),
        "the map itself"
    );
}

#[tokio::test]
async fn a_vanilla_session_refuses_with_the_capability_conflict() {
    let client = connect().await;
    let (code, message, hint) = call_err(&client, "add_camera_path", three_point_args()).await;
    assert_eq!(code, "conflict", "the refusal code");
    assert!(
        message.contains("udmf_fields"),
        "the message names the capability: {message}"
    );
    assert!(
        hint.contains("uzdoom"),
        "the hint points at set_engine: {hint}"
    );
}
