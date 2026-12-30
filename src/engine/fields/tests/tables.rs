//! The `UZDoom` sidedef and sector field tables' unit tests: both tables
//! parse, are sorted and carry no duplicate names and no model-owned
//! name; the per-tier and plane-equation expansions are spot-checked
//! through the lookup; the glow color's `-1` off value converts both
//! ways; each table stays under the 64 KiB include budget; and the exact
//! row counts pin both tables against accidental deletion.

use alloc::vec::Vec;

use serde_json::json;

use super::super::value::{to_json, to_udmf};
use super::super::{
    FieldType, USER_PREFIX, UZDOOM_SECTOR, UZDOOM_SECTOR_TSV, UZDOOM_SIDEDEF, UZDOOM_SIDEDEF_TSV,
    field, fields, parse_field_table, table_for,
};
use super::{MODEL_OWNED, field_names};
use crate::defs::tsv::embedded;
use crate::engine::Engine;
use crate::wad::map::query::ElementKind;

/// The exact number of data rows `fields_sidedef.tsv` carries, so an
/// accidental deletion fails.
const SIDEDEF_ROWS: usize = 70;

/// The exact number of data rows `fields_sector.tsv` carries, so an
/// accidental deletion fails.
const SECTOR_ROWS: usize = 106;

/// The embedded include budget every `data/` table stays under: the
/// 64 KiB `max-include-file-size` clippy threshold.
const INCLUDE_BUDGET: usize = 0x0001_0000;

#[test]
fn the_new_tables_parse_sorted_and_unique() {
    for (label, tsv) in [
        ("sidedef fields", UZDOOM_SIDEDEF_TSV),
        ("sector fields", UZDOOM_SECTOR_TSV),
    ] {
        let parsed = parse_field_table(label, tsv).expect("the embedded table parses");
        assert!(!parsed.is_empty(), "{label} carries rows");
        let names = field_names(tsv);
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "{label} is sorted by name");
        let mut seen = Vec::new();
        for name in &names {
            assert!(!seen.contains(name), "{label} repeats {name}");
            seen.push(name.clone());
            assert!(parsed.contains_key(name), "{label} parsed {name}");
        }
    }
}

#[test]
fn no_new_table_name_is_owned_by_the_model() {
    for (label, tsv) in [
        ("sidedef fields", UZDOOM_SIDEDEF_TSV),
        ("sector fields", UZDOOM_SECTOR_TSV),
    ] {
        for name in field_names(tsv) {
            assert!(
                !MODEL_OWNED.contains(&name.as_str()),
                "{label} names {name}, which the map model owns"
            );
            assert!(
                !name.starts_with(USER_PREFIX),
                "{label} carries the user field {name}"
            );
        }
    }
}

#[test]
fn the_expansions_reach_the_lookup() {
    // The `_T` pattern keeps the underscore the pattern carries ...
    let useowncolors =
        field(Engine::Uzdoom, ElementKind::Sidedefs, "useowncolors_mid").expect("useowncolors_mid");
    assert_eq!(
        useowncolors.ty,
        FieldType::Bool,
        "useowncolors_mid is a bool"
    );
    // ... while the bare T suffix carries none, and the lookup matches
    // the spelling case-insensitively.
    let xscroll =
        field(Engine::Uzdoom, ElementKind::Sidedefs, "XScrollBottom").expect("xscrollbottom");
    assert_eq!(
        xscroll.ty,
        FieldType::Float,
        "xscrollbottom is a float, matched case-insensitively"
    );
    let plane =
        field(Engine::Uzdoom, ElementKind::Sectors, "ceilingplane_d").expect("ceilingplane_d");
    assert_eq!(plane.ty, FieldType::Float, "ceilingplane_d is a float");
    let nopass = field(Engine::Uzdoom, ElementKind::Sectors, "portal_floor_nopass")
        .expect("portal_floor_nopass");
    assert_eq!(nopass.ty, FieldType::Bool, "portal_floor_nopass is a bool");
}

#[test]
fn the_glow_color_accepts_minus_one_both_ways() {
    let glow =
        field(Engine::Uzdoom, ElementKind::Sectors, "floorglowcolor").expect("floorglowcolor");
    assert_eq!(glow.ty, FieldType::Color, "the glow color is a color");
    assert_eq!(
        to_udmf(Some(glow), &json!(-1_i64)).expect("-1"),
        "-1",
        "the off value renders as -1"
    );
    assert_eq!(
        to_json(Some(glow), "-1"),
        json!(-1_i64),
        "it reads back as the integer -1"
    );
    let ceiling =
        field(Engine::Uzdoom, ElementKind::Sectors, "ceilingglowcolor").expect("ceilingglowcolor");
    assert_eq!(
        ceiling.ty,
        FieldType::Color,
        "the ceiling glow is a color too"
    );
    assert_eq!(
        to_udmf(Some(ceiling), &json!(-1_i64)).expect("-1"),
        "-1",
        "its off value too"
    );
    let error = to_udmf(Some(glow), &json!(-2_i64)).expect_err("-2 is no color");
    assert_eq!(error.code(), "invalid_argument", "the refusal code");
    assert!(
        error.message().contains("floorglowcolor"),
        "the field is named: {}",
        error.message()
    );
}

#[test]
fn each_new_table_stays_under_the_include_budget() {
    assert!(
        UZDOOM_SIDEDEF_TSV.len() < INCLUDE_BUDGET,
        "the sidedef table stays under 64 KiB"
    );
    assert!(
        UZDOOM_SECTOR_TSV.len() < INCLUDE_BUDGET,
        "the sector table stays under 64 KiB"
    );
}

#[test]
fn the_row_counts_pin_the_tables() {
    let sidedef =
        parse_field_table("sidedef fields", UZDOOM_SIDEDEF_TSV).expect("the sidedef table parses");
    assert_eq!(
        sidedef.len(),
        SIDEDEF_ROWS,
        "the sidedef table's exact row count"
    );
    let sector =
        parse_field_table("sector fields", UZDOOM_SECTOR_TSV).expect("the sector table parses");
    assert_eq!(
        sector.len(),
        SECTOR_ROWS,
        "the sector table's exact row count"
    );
}

#[test]
fn the_new_lazy_tables_parse_on_first_use() {
    for (table, label) in [
        (&UZDOOM_SIDEDEF, "uzdoom sidedef fields"),
        (&UZDOOM_SECTOR, "uzdoom sector fields"),
    ] {
        let rows = embedded(table, label).expect("the embedded table parses");
        assert!(!rows.is_empty(), "{label} carries rows");
    }
}

#[test]
fn the_new_kinds_answer_through_the_lookup() {
    for kind in [ElementKind::Sidedefs, ElementKind::Sectors] {
        assert!(
            table_for(Engine::Uzdoom, kind).is_some(),
            "{kind:?} carries a table"
        );
        let rows = fields(Engine::Uzdoom, kind);
        assert!(!rows.is_empty(), "{kind:?} carries rows");
        let names: Vec<&str> = rows.iter().map(|def| def.name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "{kind:?} is sorted by name");
        let mut seen = Vec::new();
        for name in names.iter().copied() {
            assert!(!seen.contains(&name), "{kind:?} repeats {name}");
            seen.push(name);
        }
    }
}
