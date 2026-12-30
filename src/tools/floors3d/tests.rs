//! The `floors3d` group's unit tests: the `kind` and `flags` wire
//! parsing, the alpha and light defaults and their byte ranges, the
//! light default reading the first target sector, and the report's
//! serialization shape (the engine wire name, the per-sector openings
//! and the flattened edit fragment).

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use serde_json::json;

use super::{
    Floor3DReport, NEXT_STEPS, check_byte, parse_flags, parse_kind, resolve_alpha, resolve_light,
};
use crate::engine::Engine;
use crate::error::CyberError;
use crate::wad::map::features::floor3d::{FloorFlag, FloorKind};
use crate::wad::map::model::{Map, Sector};

/// The message of a refusal that must be an `InvalidArgument`.
fn invalid(error: &CyberError) -> String {
    assert_eq!(error.code(), "invalid_argument", "refusal code");
    error.to_string()
}

/// A map with two sectors lit at 160 and 192.
fn two_sectors() -> Map {
    Map {
        sectors: vec![
            Sector {
                light: 160_i32,
                ..Sector::default()
            },
            Sector {
                light: 192_i32,
                ..Sector::default()
            },
        ],
        ..Map::default()
    }
}

#[test]
fn the_kind_parses_to_its_default_and_refuses_unknown_names() {
    assert_eq!(
        parse_kind(None).expect("absent"),
        FloorKind::Solid,
        "the default"
    );
    assert_eq!(parse_kind(Some("water")).expect("water"), FloorKind::Water);
    assert_eq!(
        parse_kind(Some("NONSOLID")).expect("case fold"),
        FloorKind::NonSolid,
        "names match case-insensitively"
    );
    let message = invalid(&parse_kind(Some("lava")).expect_err("no such kind"));
    assert!(
        message.contains("\"solid\"")
            && message.contains("\"water\"")
            && message.contains("\"nonsolid\""),
        "the refusal lists every kind: {message}"
    );
}

#[test]
fn the_flags_sum_their_bits_and_name_the_offending_position() {
    assert_eq!(
        parse_flags(None).expect("absent"),
        0_i32,
        "no flags, no word"
    );
    assert_eq!(
        parse_flags(Some(&[])).expect("empty"),
        0_i32,
        "an empty list too"
    );
    assert_eq!(
        parse_flags(Some(&["thin".to_owned()])).expect("one flag"),
        FloorFlag::Thin.bit(),
        "the thin bit"
    );
    assert_eq!(
        parse_flags(Some(&["no_shadow".to_owned(), "fog".to_owned()])).expect("two flags"),
        5_i32,
        "bits 1 and 4"
    );
    let all = [
        "no_shadow",
        "fog",
        "thin",
        "additive",
        "fade_walls",
        "no_damage",
    ];
    let texts: Vec<String> = all.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(
        parse_flags(Some(&texts)).expect("every flag"),
        1_i32 | 4_i32 | 8_i32 | 64_i32 | 512_i32 | 2048_i32,
        "the whole word"
    );
    let message = invalid(
        &parse_flags(Some(&["fog".to_owned(), "shadow".to_owned()])).expect_err("no such flag"),
    );
    assert!(
        message.contains("flags[1]") && message.contains("\"no_shadow\""),
        "the refusal names the position and the choices: {message}"
    );
}

#[test]
fn the_alpha_defaults_per_kind_and_stays_a_byte() {
    assert_eq!(
        resolve_alpha(FloorKind::Solid, None).expect("solid"),
        255_i32
    );
    assert_eq!(
        resolve_alpha(FloorKind::Water, None).expect("water"),
        128_i32
    );
    assert_eq!(
        resolve_alpha(FloorKind::NonSolid, None).expect("non-solid"),
        255_i32
    );
    assert_eq!(
        resolve_alpha(FloorKind::Water, Some(200_i32)).expect("given wins"),
        200_i32
    );
    assert_eq!(
        resolve_alpha(FloorKind::Solid, Some(0_i32)).expect("clear"),
        0_i32
    );
    let message = invalid(&resolve_alpha(FloorKind::Solid, Some(256_i32)).expect_err("over"));
    assert!(
        message.contains("alpha 256 is outside 0..=255"),
        "{message}"
    );
    assert!(
        invalid(&resolve_alpha(FloorKind::Solid, Some(-1_i32)).expect_err("under"))
            .contains("alpha -1"),
        "negative alphas refuse too"
    );
}

#[test]
fn the_light_defaults_to_the_first_target_and_stays_a_byte() {
    let map = two_sectors();
    let first = vec![0_usize];
    let second = vec![1_usize];
    assert_eq!(
        resolve_light(&map, &first, None).expect("absent"),
        160_i32,
        "sector 0's light"
    );
    assert_eq!(
        resolve_light(&map, &second, None).expect("absent"),
        192_i32,
        "sector 1's light"
    );
    assert_eq!(
        resolve_light(&map, &first, Some(64_i32)).expect("given wins"),
        64_i32
    );
    let message = invalid(&resolve_light(&map, &first, Some(300_i32)).expect_err("over"));
    assert!(
        message.contains("light 300 is outside 0..=255"),
        "{message}"
    );
}

#[test]
fn the_byte_checker_names_the_value_and_the_range() {
    check_byte("alpha", 0_i32).expect("the floor");
    check_byte("alpha", 255_i32).expect("the ceiling");
    let message = invalid(&check_byte("light", 256_i32).expect_err("over"));
    assert_eq!(
        message, "light 256 is outside 0..=255: alpha and light levels are byte values",
        "the exact wording"
    );
}

#[test]
fn the_report_serializes_with_the_engine_name_and_the_openings() {
    let mut openings = BTreeMap::new();
    openings.insert(0_usize, vec![(0_i32, 64_i32), (80_i32, 128_i32)]);
    let report = Floor3DReport {
        engine: Engine::Uzdoom,
        control_sector: 2_usize,
        control_line: 7_usize,
        tag: 3_i32,
        sectors: vec![0_usize, 1_usize],
        kind: "solid",
        top: 80_i32,
        bottom: 64_i32,
        openings,
        warnings: vec!["tight headroom".to_owned()],
        next_steps: NEXT_STEPS,
        edit: json!({ "map": "MAP01", "nodes_invalidated": true, "copied_to_working": false })
            .as_object()
            .expect("an object")
            .clone(),
    };
    let value = serde_json::to_value(&report).expect("the report serializes");
    assert_eq!(value["engine"], json!("uzdoom"), "the engine wire name");
    assert_eq!(value["kind"], json!("solid"), "the canonical kind");
    assert_eq!(value["tag"], json!(3_i32), "the shared tag");
    assert_eq!(
        value["openings"],
        json!({ "0": [[0_i32, 64_i32], [80_i32, 128_i32]] }),
        "per-sector gaps as pairs"
    );
    assert_eq!(
        value["warnings"],
        json!(["tight headroom"]),
        "the warnings ride along"
    );
    assert_eq!(
        value["map"],
        json!("MAP01"),
        "the edit fragment flattens in"
    );
    assert_eq!(
        value["nodes_invalidated"],
        json!(true),
        "and so do its fields"
    );
    assert_eq!(value["next_steps"], json!(NEXT_STEPS), "the next steps");
}
