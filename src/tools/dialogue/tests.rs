//! Unit tests of the dialogue group: the mode parse, the request
//! checks with their wire paths, the merge fold and its counts, the
//! `DIALOGUE` lump read, store and drop over [`Map::other`], and the
//! known-class warnings with their skip-when-empty rule.
//!
//! The maps are hand-built `UDMF` blocks carrying (or not carrying) the
//! lump; the documents are hand-written `USDF` texts the writer and
//! parser of [`crate::wad::usdf`] round-trip.

use super::plan::{
    Counts, Mode, actor_warnings, known_classes, merge_conversations, parse_mode, store_dialogue,
    stored_dialogue, validate, warnings_for,
};
use crate::defs::CustomSources;
use crate::error::CyberError;
use crate::wad::archive::Lump;
use crate::wad::classify::MapFormat;
use crate::wad::lumps;
use crate::wad::map::Map;
use crate::wad::name::LumpName;
use crate::wad::usdf::{Choice, Conversation, Dialogue, ItemAmount, Page, parse_usdf, write_usdf};
use alloc::collections::BTreeSet;

/// A parsed test name.
fn name(text: &str) -> LumpName {
    LumpName::parse(text).expect("test names are valid")
}

/// A `UDMF` `zdoom` map, carrying a `DIALOGUE` lump of `lump` when given.
fn dialogue_map(lump: Option<&str>) -> Map {
    let mut map = Map::new_empty(name("MAP01"), MapFormat::Udmf);
    map.udmf_namespace = Some("zdoom".to_owned());
    if let Some(text) = lump {
        map.other
            .push(Lump::new(lumps::DIALOGUE, text.as_bytes().to_vec()));
    }
    map
}

/// A one-page conversation named `actor` with the optional `id`.
fn conversation(actor: &str, id: Option<i64>) -> Conversation {
    Conversation {
        actor: actor.to_owned(),
        id,
        ..Default::default()
    }
}

/// A conversation of `pages` one-dialog pages.
fn with_pages(actor: &str, pages: usize) -> Conversation {
    let mut conversation = conversation(actor, None);
    for index in 0..pages {
        conversation.pages.push(Page {
            dialog: format!("page {index}"),
            ..Default::default()
        });
    }
    conversation
}

/// The merchant document the worked example builds: two pages, the
/// first with a costing choice, the second the goodbye.
fn merchant() -> Conversation {
    Conversation {
        actor: "Merchant".to_owned(),
        id: Some(1),
        pages: vec![
            Page {
                name: "Greeting".to_owned(),
                dialog: "Looking to buy?".to_owned(),
                choices: vec![Choice {
                    text: "Sell me something".to_owned(),
                    cost: vec![ItemAmount {
                        item: "Gold".to_owned(),
                        amount: 10,
                    }],
                    nextpage: Some(2),
                    ..Default::default()
                }],
                ..Default::default()
            },
            Page {
                dialog: "Fare well.".to_owned(),
                goodbye: "Until next time.".to_owned(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

/// The refusal message of an `InvalidArgument`, asserting the code.
fn refusal(error: &CyberError) -> String {
    assert_eq!(error.code(), "invalid_argument", "refusal code");
    error.to_string()
}

#[test]
fn the_mode_parse_defaults_to_merge_and_reads_both_names() {
    assert_eq!(
        parse_mode(None).expect("absent"),
        Mode::Merge,
        "the default"
    );
    assert_eq!(
        parse_mode(Some("merge")).expect("the name"),
        Mode::Merge,
        "explicit merge"
    );
    assert_eq!(
        parse_mode(Some("REPLACE_ALL")).expect("the case fold"),
        Mode::ReplaceAll,
        "case-insensitive"
    );
    let error = parse_mode(Some("replace")).expect_err("no such mode");
    assert_eq!(
        refusal(&error),
        "unknown mode \"replace\": pass one of \"merge\", \"replace_all\"",
        "the uniform refusal lists both modes"
    );
}

#[test]
fn validate_accepts_the_worked_example() {
    validate(&[merchant()]).expect("a well-formed conversation");
}

#[test]
fn validate_refuses_an_empty_actor_naming_its_path() {
    let mut blank = with_pages("", 1);
    blank.pages[0].dialog = "Hello.".to_owned();
    let error = validate(&[blank]).expect_err("no actor");
    assert_eq!(
        refusal(&error),
        "conversations[0]: the conversation has no actor: pass the class name that speaks it",
        "the path leads"
    );
    let second = validate(&[merchant(), conversation("", None)]).expect_err("the second row");
    assert!(
        refusal(&second).starts_with("conversations[1]:"),
        "the path names the row: {}",
        refusal(&second)
    );
}

#[test]
fn validate_refuses_a_choice_without_text() {
    let mut silent = with_pages("Merchant", 1);
    silent.pages[0].choices.push(Choice::default());
    let error = validate(&[silent]).expect_err("no text");
    assert!(
        refusal(&error).contains("conversations[0].pages[0].choices[0]"),
        "the full path: {}",
        refusal(&error)
    );
    assert!(
        refusal(&error).contains("the choice has no text"),
        "the message says what to pass: {}",
        refusal(&error)
    );
}

#[test]
fn validate_refuses_over_five_arguments() {
    let mut heavy = with_pages("Merchant", 1);
    let mut choice = Choice {
        text: "Go".to_owned(),
        ..Default::default()
    };
    choice.args = (0_i64..6_i64).collect();
    heavy.pages[0].choices.push(choice);
    let error = validate(&[heavy]).expect_err("six arguments");
    let message = refusal(&error);
    assert!(
        message.contains("conversations[0].pages[0].choices[0]"),
        "the path: {message}"
    );
    assert!(
        message.contains("at most five arguments") && message.contains("carries 6"),
        "the cap and the count: {message}"
    );
    let mut five = Choice {
        text: "Go".to_owned(),
        ..Default::default()
    };
    five.args = (0_i64..5_i64).collect();
    let mut light = with_pages("Merchant", 1);
    light.pages[0].choices.push(five);
    validate(&[light]).expect("five arguments fit");
}

#[test]
fn validate_refuses_out_of_range_page_references_with_their_values() {
    let mut far = with_pages("Merchant", 2);
    let choice = Choice {
        text: "Go".to_owned(),
        nextpage: Some(3),
        ..Default::default()
    };
    far.pages[0].choices.push(choice);
    let error = validate(&[far]).expect_err("nextpage 3 of 2 pages");
    let message = refusal(&error);
    assert!(
        message.contains("conversations[0].pages[0].choices[0]"),
        "the choice path: {message}"
    );
    assert!(
        message.contains("nextpage 3 is outside the conversation's 2 pages"),
        "the value and the range: {message}"
    );
    assert!(
        message.contains("pages are numbered 1..=2"),
        "the numbering hint: {message}"
    );

    let mut leaping = with_pages("Merchant", 1);
    leaping.pages[0].link = Some(2);
    let link_error = validate(&[leaping]).expect_err("link 2 of 1 page");
    let link_message = refusal(&link_error);
    assert!(
        link_message.contains("conversations[0].pages[0]: link 2 is outside"),
        "the page path and the field: {link_message}"
    );
}

#[test]
fn validate_reads_negative_page_references_by_magnitude_and_zero_as_none() {
    let mut closing = with_pages("Merchant", 2);
    let choice = Choice {
        text: "Leave".to_owned(),
        nextpage: Some(-2),
        ..Default::default()
    };
    closing.pages[0].choices.push(choice);
    validate(&[closing]).expect("negative two names page two");

    let mut zeroed = with_pages("Merchant", 2);
    let zero_choice = Choice {
        text: "Nowhere".to_owned(),
        nextpage: Some(0),
        ..Default::default()
    };
    zeroed.pages[0].choices.push(zero_choice);
    let error = validate(&[zeroed]).expect_err("zero names no page");
    assert!(
        refusal(&error).contains("nextpage 0 is outside"),
        "the zero refusal: {}",
        refusal(&error)
    );
}

#[test]
fn merge_replaces_the_matching_row_and_keeps_the_others() {
    let stored = Dialogue {
        namespace: "ZDoom".to_owned(),
        includes: vec!["SCRIPT01".to_owned()],
        conversations: vec![
            with_pages("Merchant", 1),
            with_pages("Guard", 1),
            with_pages("Merchant", 1),
        ],
        ..Default::default()
    };
    let incoming = vec![conversation("merchant", None)];
    let (merged, counts) = {
        let outcome = merge_conversations(Some(stored), incoming, Mode::Merge);
        assert_eq!(
            outcome.dialogue.namespace, "ZDoom",
            "the namespace is forced"
        );
        assert_eq!(
            outcome.dialogue.includes,
            vec!["SCRIPT01".to_owned()],
            "the includes carry over"
        );
        (outcome.dialogue.conversations, outcome.counts)
    };
    assert_eq!(
        counts,
        Counts {
            added: 0,
            replaced: 1,
            removed: 0
        }
    );
    assert_eq!(merged.len(), 3, "the two other rows stay");
    assert_eq!(
        merged[0].actor, "merchant",
        "the replaced slot holds the incoming row, in its position"
    );
    assert_eq!(merged[1].actor, "Guard", "the other actor stays");
    assert_eq!(
        merged[2].pages.len(),
        1,
        "the second Merchant row is untouched"
    );
}

#[test]
fn merge_matches_ids_exactly_and_appends_everything_else() {
    let stored = Dialogue {
        conversations: vec![conversation("Merchant", Some(1))],
        ..Default::default()
    };
    let incoming = vec![
        conversation("Merchant", Some(2)),
        conversation("Guard", None),
        conversation("Merchant", Some(1)),
    ];
    let outcome = merge_conversations(Some(stored), incoming, Mode::Merge);
    assert_eq!(
        outcome.counts,
        Counts {
            added: 2,
            replaced: 1,
            removed: 0
        },
        "the id-2 and the new actor append, the id-1 replaces"
    );
    assert_eq!(
        outcome.dialogue.conversations.len(),
        3,
        "one stored, two added"
    );
    assert_eq!(
        outcome.dialogue.conversations[0].id,
        Some(1),
        "the stored slot holds the replacement, in its position"
    );
    assert_eq!(
        outcome.dialogue.conversations[1].id,
        Some(2),
        "the appended id-2 row follows"
    );
}

#[test]
fn replace_all_swaps_the_whole_list_and_counts_both_ends() {
    let stored = Dialogue {
        conversations: vec![with_pages("Merchant", 1), with_pages("Guard", 1)],
        ..Default::default()
    };
    let incoming = vec![conversation("Newcomer", None)];
    let outcome = merge_conversations(Some(stored), incoming, Mode::ReplaceAll);
    assert_eq!(
        outcome.counts,
        Counts {
            added: 1,
            replaced: 0,
            removed: 2
        },
        "every stored row goes, the incoming list is the whole dialogue"
    );
    assert_eq!(
        outcome.dialogue.conversations.len(),
        1,
        "only the incoming row stays"
    );

    let emptied = merge_conversations(
        Some(Dialogue {
            conversations: vec![conversation("Merchant", None)],
            ..Default::default()
        }),
        Vec::new(),
        Mode::ReplaceAll,
    );
    assert!(
        emptied.dialogue.conversations.is_empty(),
        "the empty list empties the dialogue"
    );
    assert_eq!(
        emptied.counts.removed, 1,
        "the stored row counts as removed"
    );
}

#[test]
fn merge_from_nothing_adds_every_incoming_row() {
    let outcome = merge_conversations(
        None,
        vec![conversation("Merchant", None), conversation("Guard", None)],
        Mode::Merge,
    );
    assert_eq!(
        outcome.counts,
        Counts {
            added: 2,
            replaced: 0,
            removed: 0
        },
        "an absent lump starts from nothing"
    );
    assert_eq!(
        outcome.dialogue.namespace, "ZDoom",
        "the fresh document declares the namespace"
    );
}

#[test]
fn the_lump_read_answers_none_present_parsed_or_refused() {
    assert!(
        stored_dialogue(&dialogue_map(None))
            .expect("no lump")
            .is_none(),
        "a block without the lump reads as absent"
    );
    let text = write_usdf(&Dialogue {
        namespace: "ZDoom".to_owned(),
        conversations: vec![merchant()],
        ..Default::default()
    });
    let read = stored_dialogue(&dialogue_map(Some(&text)))
        .expect("the written document reads")
        .expect("present");
    assert_eq!(read.conversations.len(), 1, "one conversation");
    assert_eq!(
        read.conversations[0].actor, "Merchant",
        "the actor survives the round trip"
    );

    let broken = dialogue_map(Some("conversation { actor = ; }"));
    let error = stored_dialogue(&broken).expect_err("the grammar refuses");
    assert_eq!(
        error.code(),
        "format_error",
        "a broken lump is a format error"
    );
    assert!(
        error.hint().contains("replace_all"),
        "the hint names the overwrite: {}",
        error.hint()
    );

    let mut binary = dialogue_map(None);
    binary
        .other
        .push(Lump::new(lumps::DIALOGUE, vec![0xFF, 0xFE]));
    let bytes_error = stored_dialogue(&binary).expect_err("no UTF-8");
    assert_eq!(bytes_error.code(), "format_error", "the bytes refuse");
    assert!(
        bytes_error.to_string().contains("UTF-8"),
        "the message names the problem: {bytes_error}"
    );
}

#[test]
fn the_lump_write_replaces_in_place_or_appends() {
    let mut fresh = dialogue_map(None);
    store_dialogue(
        &mut fresh,
        &Dialogue {
            conversations: vec![merchant()],
            ..Default::default()
        },
    );
    assert_eq!(fresh.other.len(), 1, "the first write appends");
    assert_eq!(fresh.other[0].name, lumps::DIALOGUE, "under the lump name");

    let mut updated = fresh.clone();
    updated.other.push(Lump::marker(name("EXTRA")));
    let second = Dialogue {
        conversations: vec![conversation("Guard", None)],
        ..Default::default()
    };
    store_dialogue(&mut updated, &second);
    assert_eq!(updated.other.len(), 2, "the second write stays one lump");
    assert_eq!(
        updated.other[0].name,
        lumps::DIALOGUE,
        "the stored slot keeps its position"
    );
    let reread = stored_dialogue(&updated).expect("reads").expect("present");
    assert_eq!(
        reread.conversations[0].actor, "Guard",
        "the slot holds the new document"
    );
}

#[test]
fn the_known_classes_come_from_every_custom_reader() {
    assert!(
        known_classes(&CustomSources::default()).is_empty(),
        "no sources, no names"
    );
    let sources = CustomSources {
        decorate: vec!["actor Shopkeep { radius 20 }".to_owned()],
        zscript: vec!["class Merchant : Actor { Default { Radius 20; } }".to_owned()],
        mapinfo: vec!["DoomEdNums {\n 12345 = Townsfolk\n}".to_owned()],
        ..CustomSources::default()
    };
    let known = known_classes(&sources);
    assert!(known.contains("shopkeep"), "the DECORATE actor");
    assert!(known.contains("merchant"), "the ZScript class");
    assert!(known.contains("townsfolk"), "the MAPINFO entry");
    assert_eq!(known.len(), 3, "three names, lowercased: {known:?}");
}

#[test]
fn the_actor_warnings_skip_an_empty_set_and_name_the_unknown_ones() {
    let known = known_classes(&CustomSources {
        decorate: vec!["actor Shopkeep { }".to_owned()],
        ..CustomSources::default()
    });
    assert!(
        actor_warnings(&[conversation("Anyone", None)], &BTreeSet::default()).is_empty(),
        "an empty known set skips the check"
    );
    let warnings = actor_warnings(
        &[
            conversation("Shopkeep", None),
            conversation("shopkeep", None),
            conversation("Ghost", None),
            conversation("", None),
        ],
        &known,
    );
    assert_eq!(
        warnings.len(),
        1,
        "only the unknown, non-empty actor warns: {warnings:?}"
    );
    assert!(
        warnings[0].contains("conversations[2]") && warnings[0].contains("Ghost"),
        "the path and the actor: {}",
        warnings[0]
    );
    assert!(
        warnings[0].contains("shopkeep"),
        "the warning names what the session does know: {}",
        warnings[0]
    );
}

#[test]
fn the_warnings_fold_the_checks_and_the_actor_rows() {
    let mut pageless = conversation("Shopkeep", None);
    pageless.pages.clear();
    let known = known_classes(&CustomSources {
        decorate: vec!["actor Shopkeep { }".to_owned()],
        ..CustomSources::default()
    });
    let warnings = warnings_for(
        &Dialogue {
            conversations: vec![pageless, conversation("Ghost", None)],
            ..Default::default()
        },
        &known,
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("conversations[0]") && warning.contains("no pages")),
        "the check's row: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("conversations[1]") && warning.contains("Ghost")),
        "the actor row: {warnings:?}"
    );
}

#[test]
fn the_written_document_round_trips_through_the_parser() {
    let written = write_usdf(&Dialogue {
        namespace: "ZDoom".to_owned(),
        conversations: vec![merchant()],
        ..Default::default()
    });
    let read = parse_usdf(&written).expect("the writer's output parses");
    assert_eq!(read.namespace, "ZDoom", "the namespace");
    assert_eq!(read.conversations.len(), 1, "the conversation");
    let merchant = &read.conversations[0];
    assert_eq!(merchant.id, Some(1), "the id");
    assert_eq!(merchant.pages.len(), 2, "both pages");
    let cost = &merchant.pages[0].choices[0].cost[0];
    assert_eq!(cost.item, "Gold", "the nested cost item");
    assert_eq!(cost.amount, 10, "and its amount");
    assert_eq!(
        merchant.pages[0].choices[0].nextpage,
        Some(2),
        "the choice's jump"
    );
    assert_eq!(merchant.pages[1].goodbye, "Until next time.", "the goodbye");
}
