//! The `validate` tool group as seen by a real MCP client:
//! `validate_map`'s report over the fixtures, its breakage detection
//! through the editing tools, the severity filter, the code selection, the
//! paging limit, the definition awareness of loaded archives and the
//! session engine (a `UZDoom` special is `unknown_special` until the
//! session builds for `uzdoom`), the geometry
//! and resource checks (the flat check speaks for a plane dressed in no
//! flat at all and for a name no lump carries, and never for `F_SKY1`),
//! the node-lump warnings around `build_all_nodes`.

#[cfg(test)]
mod tests {
    use std::path::Path;

    use cyberdemon::wad::map::doom::write_doom_map;
    use rmcp::RoleClient;
    use rmcp::service::RunningService;
    use serde_json::{Value, json};

    use crate::fixtures::{
        iwad, iwad_broken_map, iwad_heretic, iwad_hexen, pwad_custom_defs, pwad_map_formats,
        pwad_zdoom_special, two_room_map,
    };
    use crate::support::{call, call_err, connect};

    /// A connected client for one test.
    type Client = RunningService<RoleClient, ()>;

    /// Load the two-room `IWAD` fixture as layer 0.
    pub(super) async fn plain_iwad(dir: &Path) -> Client {
        let client = connect().await;
        let base = iwad(dir);
        call(
            &client,
            "open_iwad",
            json!({ "path": base.display().to_string() }),
        )
        .await;
        client
    }

    /// The `code` strings of a report's issues, in report order.
    pub(super) fn issue_codes(report: &Value) -> Vec<String> {
        report["issues"]
            .as_array()
            .expect("an issue list")
            .iter()
            .map(|issue| {
                issue["code"]
                    .as_str()
                    .expect("every issue carries its code")
                    .to_owned()
            })
            .collect()
    }

    /// The issue of this code, panicking when the report has none.
    fn issue<'report>(report: &'report Value, code: &str) -> &'report Value {
        report["issues"]
            .as_array()
            .expect("an issue list")
            .iter()
            .find(|row| row["code"] == json!(code))
            .unwrap_or_else(|| panic!("no {code} issue in {report}"))
    }

    /// Delete the player 1 start of `MAP01` through the editing tool.
    async fn drop_the_start(client: &Client) {
        call(
            client,
            "remove_thing",
            json!({ "map": "MAP01", "index": 0_i32 }),
        )
        .await;
    }

    /// The generated-lump codes among `codes`, for the build before/after
    /// pair of tests.
    fn lump_codes(codes: &[String]) -> Vec<String> {
        const LUMPS: [&str; 3] = ["nodes_missing", "blockmap_missing", "reject_size_mismatch"];
        codes
            .iter()
            .filter(|code| LUMPS.contains(&code.as_str()))
            .cloned()
            .collect::<Vec<String>>()
    }

    #[tokio::test]
    async fn the_two_room_fixture_warns_only_about_the_emptied_node_block() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        let report = call(&client, "validate_map", json!({ "map": "MAP01" })).await;
        assert_eq!(report["map"], json!("MAP01"), "the map travels");
        assert_eq!(
            report["counts"]["error"],
            json!(0_u64),
            "the fixture geometry is closed, uncrossed and dressed: {report}"
        );
        assert_eq!(
            issue_codes(&report),
            vec![
                "missing_coop_starts".to_owned(),
                "nodes_missing".to_owned(),
                "blockmap_missing".to_owned(),
            ],
            "a solo map with an emptied node block deserves exactly these notes"
        );
        assert_eq!(
            issue(&report, "nodes_missing")["severity"],
            json!("warning"),
            "vanilla cannot play without a tree"
        );
        assert!(
            issue(&report, "missing_coop_starts")["message"]
                .as_str()
                .expect("text")
                .contains("add_thing"),
            "the coop row names the tool that hosts coop: {}",
            issue(&report, "missing_coop_starts")
        );
        assert!(
            issue(&report, "nodes_missing")["message"]
                .as_str()
                .expect("text")
                .contains("build_all_nodes"),
            "the message names the fix: {}",
            issue(&report, "nodes_missing")
        );
        assert_eq!(
            report["checks_run"].as_array().expect("a list").len(),
            31,
            "every registered check ran, in order"
        );
        assert_eq!(report["truncated"], json!(false), "nothing stayed behind");
    }

    #[tokio::test]
    async fn building_the_nodes_clears_every_generated_lump_warning() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        call(&client, "build_all_nodes", json!({ "map": "MAP01" })).await;
        let built = call(&client, "validate_map", json!({ "map": "MAP01" })).await;
        assert_eq!(
            built["counts"]["error"],
            json!(0_u64),
            "the map stays sound: {built}"
        );
        assert_eq!(
            built["counts"]["warning"],
            json!(0_u64),
            "the tree, the matrix and the grid are all built now: {built}"
        );
        let codes = issue_codes(&built);
        assert!(
            codes.contains(&"missing_coop_starts".to_owned()),
            "the coop note is still there: {codes:?}"
        );
        assert!(
            lump_codes(&codes).is_empty(),
            "no lump findings survive build_all_nodes: {codes:?}"
        );
    }

    #[tokio::test]
    async fn editing_a_start_and_a_sector_shows_up_in_the_report() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        drop_the_start(&client).await;
        let added = call(&client, "add_sector", json!({ "map": "MAP01" })).await;
        assert_eq!(
            added["sector"]["floor_flat"],
            json!("FLOOR1"),
            "the theme default names a flat the fixture holds"
        );
        assert_eq!(added["sector"]["ceiling_flat"], json!("FLOOR1"));
        let report = call(&client, "validate_map", json!({ "map": "MAP01" })).await;
        assert_eq!(
            report["counts"]["error"],
            json!(1_u64),
            "only the lost start errors: the theme-default flats exist: {report}"
        );
        assert_eq!(
            report["counts"]["warning"],
            json!(2_u64),
            "the orphaned sector and the missing node tree"
        );
        assert_eq!(
            report["counts"]["info"],
            json!(2_u64),
            "the coop note and the missing blockmap"
        );
        let start = issue(&report, "no_player1_start");
        assert_eq!(start["severity"], json!("error"), "nobody can spawn");
        assert!(
            start["message"].as_str().expect("text").contains("type 1"),
            "the message names the number: {start}"
        );
        let sector = issue(&report, "unused_sector");
        assert_eq!(sector["sectors"], json!([2_u64]), "the just-added sector");
        let missing_flats = report["issues"]
            .as_array()
            .expect("an issue list")
            .iter()
            .filter(|row| row["code"] == json!("missing_flat"))
            .count();
        assert_eq!(
            missing_flats, 0,
            "the theme-resolved defaults miss nothing: {report}"
        );
        let working = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "scope": "working" }),
        )
        .await;
        assert_eq!(
            working["counts"]["error"],
            json!(1_u64),
            "the copy shows too"
        );
    }

    #[tokio::test]
    async fn min_severity_hides_the_mild_rows_not_the_counts() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        drop_the_start(&client).await;
        let report = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "min_severity": "error" }),
        )
        .await;
        assert_eq!(
            issue_codes(&report),
            vec!["no_player1_start".to_owned()],
            "only the error survives the floor"
        );
        assert_eq!(
            report["counts"]["info"],
            json!(2_u64),
            "the counts keep the truth"
        );
        let warnings = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "min_severity": "WARNING" }),
        )
        .await;
        assert_eq!(
            issue_codes(&warnings),
            vec!["no_player1_start".to_owned(), "nodes_missing".to_owned()],
            "the case-insensitive floor keeps warnings and drops only info"
        );
    }

    #[tokio::test]
    async fn codes_runs_only_the_named_checks() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        drop_the_start(&client).await;
        let report = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "codes": ["no_player1_start"] }),
        )
        .await;
        assert_eq!(
            report["checks_run"],
            json!(["no_player1_start"]),
            "one check ran"
        );
        assert_eq!(
            issue_codes(&report),
            vec!["no_player1_start".to_owned()],
            "one finding"
        );
        assert_eq!(
            report["counts"]["info"],
            json!(0_u64),
            "the coop check never ran"
        );
    }

    #[tokio::test]
    async fn an_unknown_code_is_refused_with_the_valid_list() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        let (code, message, _) = call_err(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "codes": ["not_a_check"] }),
        )
        .await;
        assert_eq!(code, "invalid_argument", "a made-up code refuses");
        assert!(
            message.contains("not_a_check")
                && message.contains("duplicate_line")
                && message.contains("leave codes out"),
            "the message quotes the offender and lists the valid codes: {message}"
        );
    }

    #[tokio::test]
    async fn limit_pages_the_kept_issues() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        drop_the_start(&client).await;
        let report = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "limit": 1_u64 }),
        )
        .await;
        assert_eq!(
            issue_codes(&report),
            vec!["no_player1_start".to_owned()],
            "the first page holds the report-order leading row"
        );
        assert_eq!(
            report["truncated"],
            json!(true),
            "the coop note stayed behind"
        );
        assert_eq!(
            report["counts"]["info"],
            json!(2_u64),
            "and the counts say so"
        );
    }

    #[tokio::test]
    async fn the_broken_map_fixture_reports_its_dangling_sector() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = connect().await;
        let base = iwad_broken_map(dir.path());
        call(
            &client,
            "open_iwad",
            json!({ "path": base.display().to_string() }),
        )
        .await;
        let report = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "min_severity": "error" }),
        )
        .await;
        let broken = issue(&report, "sector_out_of_range");
        assert_eq!(broken["sidedefs"], json!([4_u64]), "sidedef 4 dangles");
        assert!(
            broken["message"]
                .as_str()
                .expect("text")
                .contains("nonexistent sector"),
            "the message explains the range: {broken}"
        );
    }

    #[tokio::test]
    async fn thing_types_follow_the_loaded_custom_definitions() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        let extra = pwad_custom_defs(dir.path());
        call(
            &client,
            "open_wad",
            json!({ "path": extra.display().to_string() }),
        )
        .await;
        let report = call(&client, "validate_map", json!({ "map": "MAP01" })).await;
        let warning = issue(&report, "unknown_thing_type");
        assert_eq!(
            warning["severity"],
            json!("warning"),
            "a moved monster warns"
        );
        assert_eq!(warning["things"], json!([1_u64]), "the imp row");
        assert!(
            warning["message"].as_str().expect("text").contains("3001"),
            "the DEHACKED moved the imp to 20000: {warning}"
        );
    }

    #[tokio::test]
    async fn a_heretic_session_does_not_know_the_doom_imp() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = connect().await;
        let base = iwad_heretic(dir.path());
        call(
            &client,
            "open_iwad",
            json!({ "path": base.display().to_string() }),
        )
        .await;
        let report = call(&client, "validate_map", json!({ "map": "E1M1" })).await;
        let unknown = issue(&report, "unknown_thing_type");
        assert_eq!(unknown["things"], json!([1_u64]), "the imp, not the start");
        assert_eq!(
            report["counts"]["error"],
            json!(0_u64),
            "type 1 is a Heretic row"
        );
    }

    /// One `Hexen`-family map of the format fixture validates as cleanly
    /// as its `Doom` original: the family decides tables and tag checks.
    /// A `UDMF` block carries no node lumps at all (ports build them),
    /// the binary `Hexen` one keeps the emptied `BLOCKMAP` marker, so the
    /// expected info rows differ.
    async fn family_map_validates(client: &Client, map: &str, expected: &[&str]) {
        let report = call(client, "validate_map", json!({ "map": map })).await;
        assert_eq!(
            report["counts"]["error"],
            json!(0_u64),
            "{map} stays in range"
        );
        assert_eq!(
            report["counts"]["warning"],
            json!(0_u64),
            "{map} needs no tag and its non-empty NODES counts as built"
        );
        assert_eq!(
            issue_codes(&report),
            expected
                .to_vec()
                .iter()
                .map(|code| (*code).to_owned())
                .collect::<Vec<String>>(),
            "{map}: the same clean two-room shape, whatever the family"
        );
    }

    #[tokio::test]
    async fn hexen_family_maps_validate_against_their_own_tables() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        let extra = pwad_map_formats(dir.path());
        call(
            &client,
            "open_wad",
            json!({ "path": extra.display().to_string() }),
        )
        .await;
        family_map_validates(&client, "MAP03", &["missing_coop_starts"]).await;
        family_map_validates(
            &client,
            "MAP04",
            &["missing_coop_starts", "blockmap_missing"],
        )
        .await;
    }

    /// A `zdoom` `UDMF` map using the `UZDoom`-only special 160 answers
    /// `unknown_special` — naming the engine and `set_engine` — until the
    /// session builds for `uzdoom`, whose table holds the row.
    #[tokio::test]
    async fn an_engine_special_is_unknown_until_the_engine_is_set() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        let extra = pwad_zdoom_special(dir.path());
        call(
            &client,
            "open_wad",
            json!({ "path": extra.display().to_string() }),
        )
        .await;
        let report = call(&client, "validate_map", json!({ "map": "MAP05" })).await;
        let unknown = issue(&report, "unknown_special");
        let message = unknown["message"].as_str().expect("a message");
        assert!(
            message.contains("160")
                && message.contains("Sector_Set3DFloor")
                && message.contains("UZDoom")
                && message.contains("set_engine"),
            "the message names the number, the row, the engine and the fix: {message}"
        );
        call(&client, "set_engine", json!({ "engine": "uzdoom" })).await;
        let after = call(&client, "validate_map", json!({ "map": "MAP05" })).await;
        assert!(
            !issue_codes(&after).contains(&"unknown_special".to_owned()),
            "the engine's table knows 160: {after}"
        );
    }

    #[tokio::test]
    async fn a_duplicated_linedef_reports_the_pair_and_the_shared_side() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        call(
            &client,
            "copy_map",
            json!({ "from": "MAP01", "to": "MAP02" }),
        )
        .await;
        let hexed = duplicated_linedefs_hex();
        call(
            &client,
            "replace_lump",
            json!({ "name": "LINEDEFS", "hex": hexed }),
        )
        .await;
        let report = call(&client, "validate_map", json!({ "map": "MAP02" })).await;
        let duplicate = issue(&report, "duplicate_line");
        assert_eq!(
            duplicate["severity"],
            json!("error"),
            "two lines, one place"
        );
        assert_eq!(
            duplicate["linedefs"],
            json!([0_u64, 7_u64]),
            "both rows named"
        );
        assert_eq!(
            duplicate["vertices"],
            json!([0_u64, 5_u64]),
            "the shared ends"
        );
        let shared = issue(&report, "shared_sidedef");
        assert_eq!(shared["sidedefs"], json!([0_u64]), "the side they share");
        assert_eq!(shared["linedefs"], json!([0_u64, 7_u64]), "named as users");
        assert_eq!(
            report["counts"]["error"],
            json!(3_u64),
            "the duplicate, the boundary it unbalances and the stretch it overlaps"
        );
        assert!(
            issue_codes(&report).contains(&"unclosed_sector".to_owned())
                && issue_codes(&report).contains(&"overlapping_lines".to_owned()),
            "both geometry checks see the copy: {report}"
        );
    }

    /// The fixture map's `LINEDEFS` bytes with linedef 0 appended again,
    /// hex-encoded for `replace_lump` (no linedef editing tool exists yet).
    fn duplicated_linedefs_hex() -> String {
        let mut map = two_room_map();
        let first = map
            .linedefs
            .first()
            .expect("the fixture map has linedefs")
            .clone();
        map.linedefs.push(first);
        let lumps = write_doom_map(&map).expect("the fixture map serializes");
        let lump = lumps
            .iter()
            .find(|candidate| candidate.name.as_bytes() == b"LINEDEFS")
            .expect("the encoded block carries LINEDEFS");
        lump.data
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<String>>()
            .join(" ")
    }

    /// The fixture map's `SECTORS` bytes with sector 0's floor flat set to
    /// `"-"` and sector 1's ceiling flat left empty: `put_name` writes both
    /// as the all-`NUL` field a hand-built or imported block carries and the
    /// reader gives both back as the `"-"` placeholder. Hex-encoded for
    /// `replace_lump`, because `edit_sector` refuses a `"-"` flat.
    fn undressed_sectors_hex() -> String {
        let mut map = two_room_map();
        map.sectors[0].floor_flat = "-".to_owned();
        map.sectors[1].ceiling_flat = String::new();
        let lumps = write_doom_map(&map).expect("the fixture map serializes");
        let lump = lumps
            .iter()
            .find(|candidate| candidate.name.as_bytes() == b"SECTORS")
            .expect("the encoded block carries SECTORS");
        lump.data
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<String>>()
            .join(" ")
    }

    /// Requires a bare-plane row to name the field to set and the tool that
    /// sets it: "sector N has no {plane} flat" plus `edit_sector` and
    /// `{plane}_flat`.
    fn names_its_field_and_the_editor(row: &Value) {
        let text = row["message"].as_str().expect("text");
        let plane = text
            .split(" has no ")
            .nth(1)
            .expect("the plane")
            .split(' ')
            .next()
            .expect("the plane word");
        assert!(
            text.contains(&format!("{plane}_flat")) && text.contains("edit_sector"),
            "the message names the field to set and the tool that sets it: {row}"
        );
    }

    #[tokio::test]
    async fn a_sector_whose_plane_names_no_flat_reports_that_plane() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        call(
            &client,
            "copy_map",
            json!({ "from": "MAP01", "to": "MAP02" }),
        )
        .await;
        let hexed = undressed_sectors_hex();
        call(
            &client,
            "replace_lump",
            json!({ "name": "SECTORS", "hex": hexed }),
        )
        .await;
        let report = call(
            &client,
            "validate_map",
            json!({ "map": "MAP02", "codes": ["missing_flat"] }),
        )
        .await;
        assert_eq!(
            report["checks_run"],
            json!(["missing_flat"]),
            "one check ran"
        );
        assert_eq!(
            report["counts"]["error"],
            json!(2_u64),
            "sector 0's bare floor and sector 1's bare ceiling: {report}"
        );
        let rows = report["issues"].as_array().expect("an issue list");
        let floor = rows.first().expect("the floor row");
        assert_eq!(
            floor["severity"],
            json!("error"),
            "an undressed plane is broken"
        );
        assert_eq!(floor["sectors"], json!([0_u64]), "sector 0's floor");
        assert!(
            floor["message"]
                .as_str()
                .expect("text")
                .contains("has no floor flat"),
            "the plane is named: {floor}"
        );
        let ceiling = rows.get(1).expect("the ceiling row");
        assert_eq!(ceiling["sectors"], json!([1_u64]), "sector 1's ceiling");
        names_its_field_and_the_editor(floor);
        names_its_field_and_the_editor(ceiling);
    }

    #[tokio::test]
    async fn an_unknown_flat_reports_and_the_sky_never_does() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        call(
            &client,
            "edit_sector",
            json!({ "map": "MAP01", "index": 0_i32, "floor_flat": "NOSUCHFL" }),
        )
        .await;
        let report = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "codes": ["missing_flat"] }),
        )
        .await;
        assert_eq!(
            report["counts"]["error"],
            json!(1_u64),
            "the one name no lump carries: {report}"
        );
        let unknown = issue(&report, "missing_flat");
        assert!(
            unknown["message"]
                .as_str()
                .expect("text")
                .contains("floor flat \"NOSUCHFL\""),
            "the message quotes the name: {unknown}"
        );
        let sky = call(
            &client,
            "edit_sector",
            json!({ "map": "MAP01", "index": 0_i32, "floor_flat": "F_SKY1" }),
        )
        .await;
        assert_eq!(
            sky["sectors"][0]["floor_flat"],
            json!("F_SKY1"),
            "the sky flat is a legal name for a plane"
        );
        let cleaned = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "codes": ["missing_flat"] }),
        )
        .await;
        assert!(
            issue_codes(&cleaned).is_empty(),
            "the sky stays valid even where no F_SKY1 lump is carried: {cleaned}"
        );
    }

    /// Load the Hexen `IWAD` fixture as layer 0.
    async fn hexen_iwad(dir: &Path) -> Client {
        let client = connect().await;
        let base = iwad_hexen(dir);
        call(
            &client,
            "open_iwad",
            json!({ "path": base.display().to_string() }),
        )
        .await;
        client
    }

    /// Wear `sky_name` on both two-room map ceilings and raise sector 0's
    /// to 192: the bare upper of the step line's front side then needs
    /// exactly the sky exemption.
    async fn two_sky_ceilings(client: &Client, sky_name: &str) {
        call(
            client,
            "edit_sector",
            json!({
                "map": "MAP01", "index": 0_i32,
                "ceiling_height": 192_i32, "ceiling_flat": sky_name,
            }),
        )
        .await;
        call(
            client,
            "edit_sector",
            json!({ "map": "MAP01", "index": 1_i32, "ceiling_flat": sky_name }),
        )
        .await;
    }

    /// Validate the sky-relevant checks of `MAP01`.
    async fn sky_checks(client: &Client) -> Value {
        call(
            client,
            "validate_map",
            json!({
                "map": "MAP01",
                "codes": ["missing_flat", "missing_required_texture"],
            }),
        )
        .await
    }

    #[tokio::test]
    async fn a_hexen_session_reads_f_sky_as_the_sky_flat() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = hexen_iwad(dir.path()).await;
        two_sky_ceilings(&client, "F_SKY").await;
        let report = sky_checks(&client).await;
        assert_eq!(
            report["counts"]["error"],
            json!(0_u64),
            "F_SKY is the Hexen sky: exempt from the flat check, though no F_SKY lump \
             is carried: {report}"
        );
        assert_eq!(
            report["counts"]["warning"],
            json!(0_u64),
            "no hall of mirrors between two F_SKY sectors: {report}"
        );
    }

    #[tokio::test]
    async fn a_hexen_session_reads_f_sky1_as_a_plain_missing_flat() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = hexen_iwad(dir.path()).await;
        two_sky_ceilings(&client, "F_SKY1").await;
        let report = sky_checks(&client).await;
        assert_eq!(
            report["counts"]["error"],
            json!(2_u64),
            "both vanilla markers are just uncarried flats to a Hexen session: {report}"
        );
        assert_eq!(
            report["counts"]["warning"],
            json!(1_u64),
            "and they do not exempt the step line's upper: {report}"
        );
        let flat_rows: Vec<&Value> = report["issues"]
            .as_array()
            .expect("an issue list")
            .iter()
            .filter(|row| row["code"] == json!("missing_flat"))
            .collect();
        assert_eq!(flat_rows.len(), 2, "both ceiling planes report: {report}");
        assert!(
            flat_rows.iter().all(|row| row["message"]
                .as_str()
                .unwrap_or_default()
                .contains("ceiling flat \"F_SKY1\"")),
            "the ceiling rows name the flat: {flat_rows:?}"
        );
    }

    #[tokio::test]
    async fn a_doom_session_reads_f_sky_as_a_plain_missing_flat() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        two_sky_ceilings(&client, "F_SKY").await;
        let report = sky_checks(&client).await;
        assert_eq!(
            report["counts"]["error"],
            json!(2_u64),
            "F_SKY is no sky to a DOOM II session and no such flat is carried: {report}"
        );
        assert_eq!(
            report["counts"]["warning"],
            json!(1_u64),
            "so the bare upper between the two F_SKY ceilings is a hall of mirrors: \
             {report}"
        );
    }

    #[tokio::test]
    async fn the_shared_map_parameters_are_enforced_as_documented() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        let defaults = call(&client, "validate_map", json!({})).await;
        assert_eq!(
            defaults["map"],
            json!("MAP01"),
            "the only map is the default"
        );
        let (missing_code, _, _) =
            call_err(&client, "validate_map", json!({ "map": "MAP99" })).await;
        assert_eq!(missing_code, "not_found", "no such block");
        let (scope_code, _, _) =
            call_err(&client, "validate_map", json!({ "scope": "nope" })).await;
        assert_eq!(scope_code, "invalid_argument", "not a scope");
        let (severity_code, severity_message, _) =
            call_err(&client, "validate_map", json!({ "min_severity": "fatal" })).await;
        assert_eq!(severity_code, "invalid_argument", "not a severity");
        assert!(
            severity_message.contains("\"warning\""),
            "the message names the values: {severity_message}"
        );
        let (limit_code, _, _) =
            call_err(&client, "validate_map", json!({ "limit": 5001_u64 })).await;
        assert_eq!(limit_code, "invalid_argument", "past the largest page");
        let (layer_code, _, _) = call_err(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "scope": "layer:5" }),
        )
        .await;
        assert_eq!(layer_code, "not_found", "an unloaded layer is not there");
    }

    #[tokio::test]
    async fn a_renamed_wall_texture_reports_missing_texture() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        call(
            &client,
            "edit_sidedef",
            json!({ "map": "MAP01", "index": 0_i32, "middle": "NOPE" }),
        )
        .await;
        let report = call(&client, "validate_map", json!({ "map": "MAP01" })).await;
        let missing = issue(&report, "missing_texture");
        assert_eq!(missing["severity"], json!("error"), "an undefined wall");
        assert_eq!(missing["sidedefs"], json!([0_u64]), "the edited side");
        assert!(
            missing["message"]
                .as_str()
                .expect("text")
                .contains("\"NOPE\""),
            "the message quotes the name: {missing}"
        );
        assert_eq!(
            report["counts"]["error"],
            json!(1_u64),
            "exactly the one face"
        );
    }

    #[tokio::test]
    async fn moving_a_vertex_to_cross_the_floor_line_reports_it() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        call(
            &client,
            "move_vertex",
            json!({ "map": "MAP01", "index": 5_i32, "x": 512_i32, "y": -256_i32 }),
        )
        .await;
        let report = call(
            &client,
            "validate_map",
            json!({ "map": "MAP01", "codes": ["crossing_lines"] }),
        )
        .await;
        assert_eq!(
            report["checks_run"],
            json!(["crossing_lines"]),
            "one check ran"
        );
        let crossing = issue(&report, "crossing_lines");
        assert_eq!(crossing["severity"], json!("error"), "an X in the walls");
        assert_eq!(
            crossing["linedefs"],
            json!([1_u64, 6_u64]),
            "the moved hall top now crosses the back room's bottom: {crossing}"
        );
    }

    #[tokio::test]
    async fn codes_accepts_every_new_check_by_name() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let client = plain_iwad(dir.path()).await;
        let report = call(
            &client,
            "validate_map",
            json!({
                "map": "MAP01",
                "codes": ["unclosed_sector", "ceiling_below_floor", "missing_flat", "nodes_missing"],
            }),
        )
        .await;
        assert_eq!(
            report["checks_run"],
            json!([
                "unclosed_sector",
                "ceiling_below_floor",
                "missing_flat",
                "nodes_missing"
            ]),
            "table order, requested subset"
        );
        let codes = issue_codes(&report);
        assert!(
            codes.contains(&"nodes_missing".to_owned()),
            "the fixture block was built empty: {report}"
        );
        assert!(
            !codes.iter().any(|code| code == "unclosed_sector"),
            "the two-room ring closes: {codes:?}"
        );
    }
}

#[cfg(test)]
#[path = "validate/misuse.rs"]
mod misuse;
