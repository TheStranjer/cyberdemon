//! The engine registry's unit tests: both enums' names round-trip
//! through `parse_named` (an unknown engine name lists both choices),
//! vanilla supports nothing while `UZDoom` supports every capability,
//! the namespace reads walk the lineage case-insensitively, the lineage
//! runs self first, the repeat guard stops a bad table, and every
//! profile carries a unique label and a non-empty summary.

use alloc::vec::Vec;

use serde_json::json;

use super::{Capability, Engine, chain_from, engines_with};
use crate::named::{Named as _, parse_named};

#[test]
fn engine_names_round_trip_through_parse_named() {
    for (text, engine) in [
        ("vanilla", Engine::Vanilla),
        ("uzdoom", Engine::Uzdoom),
        ("VANILLA", Engine::Vanilla),
        ("UzDoom", Engine::Uzdoom),
    ] {
        assert_eq!(
            parse_named::<Engine>("engine", text).expect(text),
            engine,
            "{text} names {engine:?}"
        );
    }
}

#[test]
fn an_unknown_engine_name_lists_both_choices() {
    let error = parse_named::<Engine>("engine", "gzdoom").expect_err("no such engine");
    assert_eq!(error.code(), "invalid_argument", "the refusal code");
    assert_eq!(
        error.to_string(),
        "unknown engine \"gzdoom\": pass one of \"vanilla\", \"uzdoom\"",
        "the uniform wording names both choices"
    );
}

#[test]
fn capability_names_round_trip_through_parse_named() {
    for capability in Capability::ALL {
        let name = capability.name();
        let parsed = parse_named::<Capability>("capability", name).expect(name);
        assert_eq!(parsed, *capability, "{name} names {capability:?}");
        let upper = name.to_ascii_uppercase();
        assert_eq!(
            parse_named::<Capability>("capability", &upper).expect(&upper),
            *capability,
            "{upper} names {capability:?} too"
        );
    }
}

#[test]
fn vanilla_supports_no_capability() {
    for capability in Capability::ALL {
        assert!(
            !Engine::Vanilla.supports(*capability),
            "vanilla carries no {capability:?}"
        );
    }
    assert!(
        Engine::Vanilla.capabilities().is_empty(),
        "vanilla's capability list is empty"
    );
}

#[test]
fn uzdoom_supports_every_capability() {
    for capability in Capability::ALL {
        assert!(
            Engine::Uzdoom.supports(*capability),
            "uzdoom carries {capability:?}"
        );
    }
    assert_eq!(
        Engine::Uzdoom.capabilities(),
        Capability::ALL.to_vec(),
        "every inherited capability, in ALL order"
    );
}

#[test]
fn namespace_reads_walk_the_lineage_case_insensitively() {
    assert!(
        Engine::Uzdoom.reads_namespace("zdoom"),
        "uzdoom's own namespace"
    );
    assert!(
        Engine::Uzdoom.reads_namespace("ZDoom"),
        "matched ASCII-case-insensitively"
    );
    assert!(
        Engine::Uzdoom.reads_namespace("zdoomtranslated"),
        "uzdoom's second namespace"
    );
    assert!(
        Engine::Uzdoom.reads_namespace("vavoom"),
        "uzdoom's third namespace"
    );
    assert!(
        Engine::Uzdoom.reads_namespace("doom"),
        "inherited from vanilla"
    );
    assert!(
        Engine::Uzdoom.reads_namespace("HEXEN"),
        "an inherited namespace, any case"
    );
    assert!(
        !Engine::Vanilla.reads_namespace("zdoom"),
        "vanilla does not read zdoom"
    );
    assert!(
        !Engine::Vanilla.reads_namespace("ZDOOM"),
        "the refusal is case-insensitive too"
    );
    assert!(
        !Engine::Vanilla.reads_namespace("strife2"),
        "an unknown namespace is refused"
    );
    assert!(
        Engine::Vanilla.reads_namespace("Strife"),
        "vanilla's own namespace, any case"
    );
}

#[test]
fn lineage_runs_self_first_then_parents() {
    assert_eq!(
        Engine::Vanilla.lineage(),
        vec![Engine::Vanilla],
        "the root profile is alone"
    );
    assert_eq!(
        Engine::Uzdoom.lineage(),
        vec![Engine::Uzdoom, Engine::Vanilla],
        "the child comes before its parent"
    );
}

#[test]
fn a_repeating_profile_stops_the_lineage_walk() {
    let cyclic = |engine: Engine| match engine {
        Engine::Vanilla => Some(Engine::Uzdoom),
        Engine::Uzdoom => Some(Engine::Vanilla),
    };
    assert_eq!(
        chain_from(Engine::Uzdoom, cyclic),
        vec![Engine::Uzdoom, Engine::Vanilla],
        "a parent cycle stops at the first repeat"
    );
    let self_parent = |engine: Engine| match engine {
        Engine::Vanilla => Some(Engine::Vanilla),
        Engine::Uzdoom => Some(Engine::Uzdoom),
    };
    assert_eq!(
        chain_from(Engine::Vanilla, self_parent),
        vec![Engine::Vanilla],
        "a profile naming itself stops at once"
    );
}

#[test]
fn engines_with_lists_the_carrying_engines() {
    assert_eq!(
        engines_with(Capability::Slopes),
        vec![Engine::Uzdoom],
        "only uzdoom has slopes"
    );
    for capability in Capability::ALL {
        assert_eq!(
            engines_with(*capability),
            vec![Engine::Uzdoom],
            "{capability:?} is carried by uzdoom alone"
        );
    }
}

#[test]
fn every_profile_carries_a_unique_label_and_a_summary() {
    let mut labels = Vec::new();
    for engine in Engine::ALL {
        let profile = engine.profile();
        assert!(
            !profile.label.trim().is_empty(),
            "{engine:?} has a non-empty label"
        );
        assert!(
            !profile.summary.trim().is_empty(),
            "{engine:?} has a non-empty summary"
        );
        assert!(
            !labels.contains(&profile.label),
            "{}'s label is unique",
            profile.label
        );
        labels.push(profile.label);
    }
}

#[test]
fn the_profiles_hold_their_documented_data() {
    assert_eq!(Engine::Vanilla.label(), "Vanilla", "the vanilla label");
    assert_eq!(
        Engine::Vanilla.profile().summary,
        "Any port: only features every engine shares",
        "the vanilla summary"
    );
    assert_eq!(Engine::Uzdoom.label(), "UZDoom", "the uzdoom label");
    assert_eq!(
        Engine::Uzdoom.profile().summary,
        "UZDoom and compatible ZDoom-family ports",
        "the uzdoom summary"
    );
    assert_eq!(
        Engine::Vanilla.profile().namespaces,
        ["doom", "heretic", "strife", "hexen"].as_slice(),
        "vanilla's namespaces"
    );
    assert_eq!(
        Engine::Uzdoom.profile().namespaces,
        ["zdoom", "zdoomtranslated", "vavoom"].as_slice(),
        "uzdoom's own namespaces"
    );
    assert_eq!(
        Engine::Vanilla.profile().parent,
        None,
        "vanilla has no parent"
    );
    assert_eq!(
        Engine::Uzdoom.profile().parent,
        Some(Engine::Vanilla),
        "uzdoom inherits vanilla"
    );
    assert!(
        Engine::Vanilla.profile().capabilities.is_empty(),
        "vanilla adds no capabilities"
    );
    assert_eq!(
        Engine::Uzdoom.profile().capabilities,
        Capability::ALL,
        "uzdoom adds every capability"
    );
    for engine in Engine::ALL {
        assert_eq!(
            engine.profile().engine,
            *engine,
            "{engine:?}'s profile names it"
        );
    }
}

#[test]
fn engines_and_capabilities_serialize_as_their_wire_names() {
    assert_eq!(
        serde_json::to_value(Engine::Vanilla).expect("serializes"),
        json!("vanilla"),
        "the vanilla wire name"
    );
    assert_eq!(
        serde_json::to_value(Engine::Uzdoom).expect("serializes"),
        json!("uzdoom"),
        "the uzdoom wire name"
    );
    for capability in Capability::ALL {
        assert_eq!(
            serde_json::to_value(*capability).expect("serializes"),
            json!(capability.name()),
            "{capability:?} serializes as its wire name"
        );
    }
}
