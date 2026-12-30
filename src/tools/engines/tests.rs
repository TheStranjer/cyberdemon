//! Unit tests of the engines group: the three routing helpers over a real
//! session and the three map shapes `require_udmf` refuses or accepts, the
//! `set_run` swap and the `list_engines` rows with their inheritance.
//!
//! The maps are hand-built with the library's own types: a binary `Doom`
//! block, a `UDMF` `doom` map, a `UDMF` `zdoom` map and the namespace
//! shapes the guard reads.

use super::{
    SetEngineParams, engine_row, list_report, require_capability, require_udmf, resolve_engine,
    set_run, supporter_hint,
};
use crate::engine::{Capability, Engine};
use crate::session::Session;
use crate::wad::classify::MapFormat;
use crate::wad::map::Map;
use crate::wad::name::LumpName;

/// A parsed test name.
fn name(text: &str) -> LumpName {
    LumpName::parse(text).expect("test names are valid")
}

/// A binary `Doom` map: the block every non-`UDMF` feature refuses.
fn doom_binary() -> Map {
    Map::new_empty(name("MAP01"), MapFormat::Doom)
}

/// A `UDMF` map declaring `namespace`.
fn udmf(namespace: &str) -> Map {
    let mut map = Map::new_empty(name("MAP01"), MapFormat::Udmf);
    map.udmf_namespace = Some(namespace.to_owned());
    map
}

#[test]
fn resolve_engine_answers_the_session_choice_or_the_call_value() {
    let session = Session::default();
    assert_eq!(
        resolve_engine(&session, None).expect("the default"),
        Engine::Vanilla,
        "no call value: the session's engine"
    );
    assert_eq!(
        resolve_engine(&session, Some("uzdoom")).expect("the call value"),
        Engine::Uzdoom,
        "a given value wins over the session"
    );
    assert_eq!(
        resolve_engine(&session, Some("VANILLA")).expect("case fold"),
        Engine::Vanilla,
        "names match case-insensitively"
    );
    let error = resolve_engine(&session, Some("gzdoom")).expect_err("no such engine");
    assert_eq!(error.code(), "invalid_argument", "the refusal code");
    assert_eq!(
        error.to_string(),
        "unknown engine \"gzdoom\": pass one of \"vanilla\", \"uzdoom\"",
        "the uniform refusal names both engines"
    );
}

#[test]
fn require_capability_answers_the_supporting_engine() {
    let session = Session::default();
    assert_eq!(
        require_capability(&session, Some("uzdoom"), Capability::Slopes)
            .expect("the call engine carries it"),
        Engine::Uzdoom,
        "a per-call value passes the guard"
    );
    assert_eq!(
        require_capability(&session, None, Capability::UdmfFields)
            .expect_err("vanilla carries nothing")
            .code(),
        "conflict",
        "the session engine fails the guard"
    );
}

#[test]
fn require_capability_refuses_with_the_capability_and_the_carriers() {
    let session = Session::default();
    let error =
        require_capability(&session, None, Capability::Slopes).expect_err("vanilla has no slopes");
    assert_eq!(error.code(), "conflict", "the refusal code");
    assert_eq!(
        error.to_string(),
        "slopes need an engine that supports them; this call targets Vanilla",
        "the message names the capability and the targeted engine"
    );
    let hint = error.hint();
    assert!(
        hint.contains("pass engine: \"uzdoom\""),
        "the hint names the per-call value: {hint}"
    );
    assert!(
        hint.contains("set_engine") && hint.contains("UZDoom"),
        "the hint names the session switch: {hint}"
    );
    assert_eq!(
        supporter_hint(&[], Capability::Slopes),
        "no registered engine supports slopes",
        "an empty carrier list says so instead of naming one"
    );
}

#[test]
fn require_udmf_refuses_a_binary_map_and_names_the_conversion() {
    let error = require_udmf(&doom_binary(), Engine::Uzdoom).expect_err("binary doom");
    assert_eq!(error.code(), "conflict", "the refusal code");
    assert!(
        error.to_string().contains("MAP01") && error.to_string().contains("doom"),
        "the message names the map and its layout: {error}"
    );
    assert_eq!(
        error.hint(),
        "run convert_map_format with to: \"udmf\", namespace: \"zdoom\"",
        "the hint is the shared conversion instruction"
    );
}

#[test]
fn require_udmf_refuses_a_namespace_the_engine_does_not_read() {
    let error = require_udmf(&udmf("zdoom"), Engine::Vanilla).expect_err("vanilla reads no zdoom");
    assert_eq!(error.code(), "conflict", "the refusal code");
    assert!(
        error.to_string().contains("\"zdoom\"") && error.to_string().contains("Vanilla"),
        "the message names the namespace and the engine: {error}"
    );
    assert_eq!(
        error.hint(),
        "run convert_map_format with to: \"udmf\", namespace: \"zdoom\"",
        "the same shared hint"
    );
}

#[test]
fn require_udmf_refuses_a_doom_family_udmf_map() {
    let error = require_udmf(&udmf("doom"), Engine::Uzdoom).expect_err("doom family");
    assert_eq!(error.code(), "conflict", "the refusal code");
    assert!(
        error.to_string().contains("Doom flag tables") && error.to_string().contains("zdoom"),
        "the message names the family problem: {error}"
    );
    assert_eq!(
        error.hint(),
        "run convert_map_format with to: \"udmf\", namespace: \"zdoom\"",
        "the same shared hint"
    );
}

#[test]
fn require_udmf_accepts_the_hexen_family_maps_an_engine_reads() {
    require_udmf(&udmf("zdoom"), Engine::Uzdoom).expect("the zdoom map");
    require_udmf(&udmf("zdoomtranslated"), Engine::Uzdoom).expect("the translated map");
    require_udmf(&udmf("hexen"), Engine::Uzdoom).expect("the inherited hexen map");
    let bare = Map::new_empty(name("MAP01"), MapFormat::Udmf);
    require_udmf(&bare, Engine::Uzdoom).expect("no namespace writes as zdoom");
}

#[test]
fn set_run_adopts_the_engine_and_reports_the_swap() {
    let mut session = Session::default();
    let args = SetEngineParams {
        engine: "uzdoom".to_owned(),
    };
    let report = set_run(&mut session, &args).expect("a registered engine");
    assert_eq!(report.engine, Engine::Uzdoom, "the new engine");
    assert_eq!(report.label, "UZDoom", "its label");
    assert_eq!(report.previous, Engine::Vanilla, "the old engine");
    assert!(
        report.capabilities.contains(&Capability::Slopes),
        "the new engine's capabilities"
    );
    assert_eq!(session.engine(), Engine::Uzdoom, "the session adopted it");
    let unknown = SetEngineParams {
        engine: "gzdoom".to_owned(),
    };
    let error = set_run(&mut session, &unknown).expect_err("no such engine");
    assert_eq!(error.code(), "invalid_argument", "the refusal code");
    assert_eq!(
        session.engine(),
        Engine::Uzdoom,
        "a refusal changes nothing"
    );
}

#[test]
fn list_report_rows_every_registered_engine_with_its_inheritance() {
    let session = Session::default();
    let report = list_report(&session);
    assert_eq!(report.current, Engine::Vanilla, "the session's engine");
    assert_eq!(report.engines.len(), 2, "both registered engines");
    let vanilla = report.engines.first().expect("the first row");
    assert_eq!(vanilla.engine, Engine::Vanilla, "the row's engine");
    assert_eq!(vanilla.label, "Vanilla", "its label");
    assert_eq!(vanilla.parent, None, "the root has no parent");
    assert!(vanilla.capabilities.is_empty(), "vanilla carries none");
    assert!(
        vanilla.namespaces.contains(&"doom"),
        "vanilla reads the classic namespaces"
    );
    let uzdoom = report.engines.get(1).expect("the second row");
    assert_eq!(uzdoom.parent, Some(Engine::Vanilla), "uzdoom inherits");
    assert!(
        uzdoom.namespaces.contains(&"zdoom") && uzdoom.namespaces.contains(&"doom"),
        "its own and its ancestor's namespaces: {:?}",
        uzdoom.namespaces
    );
    assert!(
        uzdoom.capabilities.contains(&Capability::Slopes),
        "uzdoom carries every capability"
    );
}

#[test]
fn engine_row_folds_the_lineage_namespaces_nearest_first() {
    let row = engine_row(Engine::Uzdoom);
    assert_eq!(
        row.namespaces,
        vec![
            "zdoom",
            "zdoomtranslated",
            "vavoom",
            "doom",
            "heretic",
            "strife",
            "hexen"
        ],
        "the engine's namespaces before its parent's, each once"
    );
    let root = engine_row(Engine::Vanilla);
    assert_eq!(
        root.namespaces,
        vec!["doom", "heretic", "strife", "hexen"],
        "the root stands alone"
    );
}
