//! The UDMF field schema's unit tests: the three embedded tables parse,
//! are sorted and carry no duplicate names; no table name is one the map
//! model already owns or a `user_` name; every [`FieldType`] converts
//! both ways through [`to_udmf`]/[`to_json`] and refuses a wrong shape;
//! `user_` names are accepted on every kind but vertices; vanilla carries
//! no fields; and the lookup ignores case. A broken table is the parse
//! machinery's [`crate::error::CyberError::Internal`], exercised through
//! a poisoned cell.

use alloc::string::String;
use alloc::vec::Vec;

use std::sync::LazyLock;

use serde_json::json;

use super::value::{to_json, to_udmf};
use super::{
    FIELD_FIELDS, FIELD_HEADER, FieldDef, FieldTable, FieldType, USER_PREFIX, UZDOOM_LINEDEF,
    UZDOOM_LINEDEF_TSV, UZDOOM_THINGS, UZDOOM_THINGS_TSV, UZDOOM_VERTEX, UZDOOM_VERTEX_TSV, field,
    fields, is_user_field, parse_field_table, table_for,
};
use crate::defs::tsv::{Table, embedded};
use crate::engine::Engine;
use crate::wad::map::query::ElementKind;

/// The field names the map model already reads into its own columns,
/// hand-listed from the `Fields` reads in `src/wad/map/udmf_map/read.rs`.
const MODEL_OWNED: [&str; 25] = [
    "x",
    "y",
    "height",
    "angle",
    "type",
    "special",
    "id",
    "v1",
    "v2",
    "sidefront",
    "sideback",
    "arg0",
    "arg1",
    "arg2",
    "arg3",
    "arg4",
    "offsetx",
    "offsety",
    "texturefloor",
    "textureceiling",
    "texturetop",
    "texturebottom",
    "texturemiddle",
    "lightlevel",
    "sector",
];

/// A poisoned parse cell: the accessor policy must report it, not an
/// empty table.
static POISONED: LazyLock<FieldTable> =
    LazyLock::new(|| Err("column \"type\" is \"nope\"".to_owned()));

/// The field names one table text carries, in file order.
fn field_names(tsv: &str) -> Vec<String> {
    let table = Table::parse("field table", &FIELD_HEADER, tsv).expect("the header stands");
    let mut names = Vec::new();
    for row in table.rows() {
        let [name, _, _, _] = row.columns::<FIELD_FIELDS>().expect("four columns");
        names.push(name.to_owned());
    }
    names
}

/// A hand-built definition for the conversion tests.
fn def_of(name: &str, ty: FieldType) -> FieldDef {
    FieldDef {
        name: name.to_owned(),
        ty,
        default: None,
        note: String::new(),
    }
}

#[test]
fn every_table_parses_sorted_and_unique() {
    for (label, tsv) in [
        ("thing fields", UZDOOM_THINGS_TSV),
        ("linedef fields", UZDOOM_LINEDEF_TSV),
        ("vertex fields", UZDOOM_VERTEX_TSV),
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
fn the_lazy_tables_parse_on_first_use() {
    for (table, label) in [
        (&UZDOOM_THINGS, "uzdoom thing fields"),
        (&UZDOOM_LINEDEF, "uzdoom linedef fields"),
        (&UZDOOM_VERTEX, "uzdoom vertex fields"),
    ] {
        let rows = embedded(table, label).expect("the embedded table parses");
        assert!(!rows.is_empty(), "{label} carries rows");
    }
}

#[test]
fn no_table_name_is_owned_by_the_model_or_a_user_field() {
    for (label, tsv) in [
        ("thing fields", UZDOOM_THINGS_TSV),
        ("linedef fields", UZDOOM_LINEDEF_TSV),
        ("vertex fields", UZDOOM_VERTEX_TSV),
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
fn int_converts_both_ways_and_refuses_a_wrong_shape() {
    let def = def_of("score", FieldType::Int);
    assert_eq!(to_udmf(Some(&def), &json!(42_i64)).expect("42"), "42");
    assert_eq!(to_udmf(Some(&def), &json!(-7_i64)).expect("-7"), "-7");
    assert_eq!(to_json(Some(&def), "42"), json!(42_i64));
    let error = to_udmf(Some(&def), &json!("42")).expect_err("a string is no integer");
    assert_eq!(error.code(), "invalid_argument", "the refusal code");
    let message = error.message();
    assert!(message.contains("score"), "the field is named: {message}");
    assert!(message.contains("int"), "the type is named: {message}");
    assert!(message.contains('5'), "an example is given: {message}");
}

#[test]
fn float_and_angle_render_with_a_dot() {
    let gravity = def_of("gravity", FieldType::Float);
    let pitch = def_of("pitch", FieldType::Angle);
    assert_eq!(
        to_udmf(Some(&gravity), &json!(1.5_f64)).expect("1.5"),
        "1.5"
    );
    assert_eq!(to_udmf(Some(&gravity), &json!(2_i64)).expect("2"), "2.0");
    assert_eq!(
        to_udmf(Some(&gravity), &json!("1.25")).expect("1.25"),
        "1.25"
    );
    assert_eq!(to_udmf(Some(&gravity), &json!("3")).expect("3"), "3.0");
    assert_eq!(to_udmf(Some(&pitch), &json!(90_i64)).expect("90"), "90.0");
    assert_eq!(to_json(Some(&gravity), "1.5"), json!(1.5_f64));
    assert_eq!(to_json(Some(&gravity), "2.0"), json!(2.0_f64));
    let error = to_udmf(Some(&gravity), &json!(true)).expect_err("true is no number");
    let message = error.message();
    assert!(message.contains("gravity"), "the field is named: {message}");
    assert!(message.contains("float"), "the type is named: {message}");
    assert!(message.contains("1.5"), "an example is given: {message}");
    let angle_error = to_udmf(Some(&pitch), &json!("x")).expect_err("x is no number");
    assert!(
        angle_error.message().contains("an angle"),
        "the article reads right: {}",
        angle_error.message()
    );
}

#[test]
fn bool_converts_both_ways_and_refuses_a_wrong_shape() {
    let def = def_of("revealed", FieldType::Bool);
    assert_eq!(to_udmf(Some(&def), &json!(true)).expect("true"), "true");
    assert_eq!(to_udmf(Some(&def), &json!(false)).expect("false"), "false");
    assert_eq!(to_json(Some(&def), "true"), json!(true));
    assert_eq!(to_json(Some(&def), "false"), json!(false));
    let error = to_udmf(Some(&def), &json!("true")).expect_err("a string is no bool");
    let message = error.message();
    assert!(
        message.contains("revealed"),
        "the field is named: {message}"
    );
    assert!(message.contains("bool"), "the type is named: {message}");
    assert_eq!(
        to_json(Some(&def), "yes"),
        json!("yes"),
        "the literal shape stands"
    );
}

#[test]
fn string_and_texture_quote_and_escape() {
    let text = def_of("arg0str", FieldType::String);
    let texture = def_of("midtex", FieldType::Texture);
    assert_eq!(
        to_udmf(Some(&text), &json!("a\"b\\c")).expect("quotes"),
        "\"a\\\"b\\\\c\""
    );
    assert_eq!(to_json(Some(&text), "\"a\\\"b\\\\c\""), json!("a\"b\\c"));
    assert_eq!(
        to_udmf(Some(&texture), &json!("FLAT17")).expect("name"),
        "\"FLAT17\""
    );
    assert_eq!(to_json(Some(&texture), "\"FLAT17\""), json!("FLAT17"));
    let error = to_udmf(Some(&text), &json!(5_i64)).expect_err("5 is no string");
    let message = error.message();
    assert!(message.contains("arg0str"), "the field is named: {message}");
    assert!(message.contains("string"), "the type is named: {message}");
}

#[test]
fn color_renders_decimal_and_comes_back_as_rrggbb() {
    let def = def_of("fillcolor", FieldType::Color);
    assert_eq!(
        to_udmf(Some(&def), &json!("#FF00AA")).expect("hex"),
        "16711850"
    );
    assert_eq!(
        to_udmf(Some(&def), &json!("#ff00aa")).expect("lower"),
        "16711850"
    );
    assert_eq!(
        to_udmf(Some(&def), &json!(16_711_850_i64)).expect("int"),
        "16711850"
    );
    assert_eq!(to_json(Some(&def), "16711850"), json!("#ff00aa"));
    assert_eq!(to_json(Some(&def), "0xff00aa"), json!("#ff00aa"));
    for wrong in [
        json!(0x0100_0000_i64),
        json!("#GG0000"),
        json!(true),
        json!(1.5_f64),
    ] {
        let error = to_udmf(Some(&def), &wrong).expect_err("wrong shape");
        let message = error.message();
        assert!(
            message.contains("fillcolor"),
            "the field is named: {message}"
        );
    }
}

#[test]
fn enum_takes_one_of_its_words() {
    let def = def_of(
        "renderstyle",
        FieldType::Enum(vec![
            "none".to_owned(),
            "normal".to_owned(),
            "add".to_owned(),
        ]),
    );
    assert_eq!(to_udmf(Some(&def), &json!("add")).expect("add"), "\"add\"");
    assert_eq!(to_udmf(Some(&def), &json!("ADD")).expect("case"), "\"add\"");
    assert_eq!(to_json(Some(&def), "\"add\""), json!("add"));
    let error = to_udmf(Some(&def), &json!("sparkle")).expect_err("no such word");
    let message = error.message();
    assert!(
        message.contains("renderstyle"),
        "the field is named: {message}"
    );
    assert!(message.contains("enum"), "the type is named: {message}");
    assert!(
        message.contains("\"none\""),
        "the words are listed: {message}"
    );
    let number_error = to_udmf(Some(&def), &json!(1_i64)).expect_err("1 is no word");
    assert!(
        number_error.message().contains("renderstyle"),
        "the field is named: {}",
        number_error.message()
    );
}

#[test]
fn user_fields_are_accepted_everywhere_but_vertices() {
    for kind in [
        ElementKind::Things,
        ElementKind::Linedefs,
        ElementKind::Sectors,
        ElementKind::Sidedefs,
    ] {
        assert!(
            is_user_field(kind, "user_foo"),
            "{kind:?} takes user fields"
        );
        assert!(
            !is_user_field(kind, "gravity"),
            "a table name is no user field"
        );
    }
    assert!(
        !is_user_field(ElementKind::Vertices, "user_foo"),
        "vertices take no user fields"
    );
    // A `user_` name carries no table row ...
    assert!(
        field(Engine::Uzdoom, ElementKind::Things, "user_foo").is_none(),
        "a user_ name has no table row"
    );
    // ... and converts from its JSON value: the `None` path of `to_udmf`.
    assert_eq!(to_udmf(None, &json!(7_i64)).expect("7"), "7");
    assert_eq!(to_udmf(None, &json!(1.5_f64)).expect("1.5"), "1.5");
    assert_eq!(to_udmf(None, &json!(true)).expect("true"), "true");
    assert_eq!(to_udmf(None, &json!("x")).expect("x"), "\"x\"");
    let error = to_udmf(None, &json!([1_i64])).expect_err("an array has no UDMF text");
    assert_eq!(error.code(), "invalid_argument", "the refusal code");
    // And `to_json` answers an unknown field in its literal shape.
    assert_eq!(to_json(None, "1.5"), json!(1.5_f64));
    assert_eq!(to_json(None, "FLAT17"), json!("FLAT17"));
}

#[test]
fn vanilla_carries_no_fields() {
    for kind in [
        ElementKind::Things,
        ElementKind::Linedefs,
        ElementKind::Sectors,
        ElementKind::Sidedefs,
        ElementKind::Vertices,
    ] {
        assert!(fields(Engine::Vanilla, kind).is_empty(), "{kind:?}");
        assert!(
            field(Engine::Vanilla, kind, "gravity").is_none(),
            "{kind:?} has no table row"
        );
        assert!(
            field(Engine::Vanilla, kind, "user_foo").is_none(),
            "{kind:?} has no user row either"
        );
    }
    assert!(
        table_for(Engine::Uzdoom, ElementKind::Sectors).is_none(),
        "sectors have no table yet"
    );
    assert!(
        table_for(Engine::Uzdoom, ElementKind::Sidedefs).is_none(),
        "sidedefs have no table yet"
    );
}

#[test]
fn the_lookup_ignores_case_and_names_only_table_rows() {
    let gravity = field(Engine::Uzdoom, ElementKind::Things, "gravity").expect("gravity");
    assert_eq!(gravity.ty, FieldType::Float, "gravity is a float");
    assert_eq!(gravity.default.as_deref(), Some("1.0"), "its default");
    for spelling in ["GRAVITY", "Gravity", "gRaViTy"] {
        assert_eq!(
            field(Engine::Uzdoom, ElementKind::Things, spelling),
            Some(gravity),
            "{spelling} matches"
        );
    }
    assert!(
        field(Engine::Uzdoom, ElementKind::Things, "nosuchfield").is_none(),
        "an unknown name answers none"
    );
    let style = field(Engine::Uzdoom, ElementKind::Linedefs, "RenderStyle").expect("renderstyle");
    assert_eq!(
        style.ty,
        FieldType::Enum(vec!["translucent".to_owned(), "add".to_owned()]),
        "the linedef renderstyle words"
    );
    let zfloor = field(Engine::Uzdoom, ElementKind::Vertices, "ZFLOOR").expect("zfloor");
    assert_eq!(
        zfloor.ty,
        FieldType::Float,
        "the vertex slope heights are floats"
    );
}

#[test]
fn fields_lists_every_row_sorted_and_unique() {
    for kind in [
        ElementKind::Things,
        ElementKind::Linedefs,
        ElementKind::Vertices,
    ] {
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

#[test]
fn the_real_rows_convert_through_their_schema() {
    let style = field(Engine::Uzdoom, ElementKind::Things, "renderstyle").expect("renderstyle");
    assert_eq!(
        to_udmf(Some(style), &json!("translucent")).expect("word"),
        "\"translucent\""
    );
    assert_eq!(
        to_json(Some(style), "\"translucent\""),
        json!("translucent")
    );
    let fill = field(Engine::Uzdoom, ElementKind::Things, "fillcolor").expect("fillcolor");
    assert_eq!(
        to_udmf(Some(fill), &json!("#010203")).expect("hex"),
        "66051"
    );
    let moreids = field(Engine::Uzdoom, ElementKind::Linedefs, "moreids").expect("moreids");
    assert_eq!(
        to_udmf(Some(moreids), &json!("12 34")).expect("ids"),
        "\"12 34\""
    );
}

#[test]
fn a_broken_table_row_names_its_line() {
    let short = format!("{}\nbroken row\n", FIELD_HEADER.join("\t"));
    let short_error = parse_field_table("test table", &short).expect_err("a short row is broken");
    assert!(
        short_error.contains("line 2"),
        "the line is named: {short_error}"
    );
    let unknown = "field\ttype\tdefault\tnote\nx\tnope\t-\t-\n";
    let type_error = parse_field_table("test table", unknown).expect_err("nope is no type");
    assert!(
        type_error.contains("line 2"),
        "the line is named: {type_error}"
    );
    assert!(
        type_error.contains("nope"),
        "the cell is quoted: {type_error}"
    );
    let bad_header = "field\tkind\tdefault\tnote\n";
    let header_error =
        parse_field_table("test table", bad_header).expect_err("the header is wrong");
    assert!(
        header_error.contains("header"),
        "the header is named: {header_error}"
    );
}

#[test]
fn a_poisoned_cell_reports_internal_never_an_empty_table() {
    let error = embedded(&POISONED, "poisoned fields").expect_err("the cell is poisoned");
    assert_eq!(error.code(), "internal", "a build bug");
    let message = error.message();
    assert!(
        message.contains("embedded poisoned fields is malformed"),
        "the label names it: {message}"
    );
    assert!(
        message.contains("nope"),
        "the parse failure travels: {message}"
    );
}
