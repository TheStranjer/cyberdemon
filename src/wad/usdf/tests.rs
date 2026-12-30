//! Tests for the `USDF` core: the model, the parser and the writer.
//!
//! [`parse`] and [`error_of`] run source text through [`parse_usdf`], the
//! first panicking with the message, the second answering the `Format` text
//! and panicking when the text parses. [`FULL`], [`STRIPE`] and
//! [`UNKNOWN_FIELDS`] are the documents the topics weigh: the full example
//! parsed to the expected model, the `Strife` integers that survive, and
//! the unknown fields that survive at every level; the rest of the file
//! walks the writer's identity, the checks and the refusals.

use crate::error::CyberError;
use crate::wad::usdf::{
    Choice, Conversation, Dialogue, ItemAmount, Page, check, parse_usdf, write_usdf,
};

/// The full example: one `ZDoom` conversation with two pages, a trade
/// choice with every field set and a closing page, comments included.
const FULL: &str = r#"// A trade conversation, the way UZDoom reads it.
namespace = "ZDoom";
include = "SCRIPT00";

conversation
{
    actor = "ChaingunGuy"; // Not a number!
    id = 7;
    page
    {
        name = "Chaingun Guy";
        panel = "TALK";
        voice = "DSVEND1";
        dialog = "I have a cool chaingun! I want a shotgun though...";
        drop = "Shotgun";
        userstring = "page data";
        link = 2;
        ifitem
        {
            item = "Shotgun";
            amount = 1;
        }
        choice
        {
            text = "Deal!";
            cost
            {
                item = "Shotgun";
                amount = 1;
            }
            displaycost = true;
            yesmessage = "A pleasure doing business.";
            nomessage = "No shotgun, no chaingun!";
            log = "trade";
            giveitem = "Chaingun";
            specialname = "Teleport";
            special = 80;
            arg0 = 1;
            arg1 = 2;
            nextpage = 2;
            closedialog = true;
            require
            {
                item = "BlueKey";
                amount = 1;
            }
            exclude
            {
                item = "RedKey";
                amount = 2;
            }
        }
    }
    page
    {
        name = "Chaingun Guy";
        dialog = "I love this!";
        goodbye = "Farewell.";
        choice
        {
            text = "Bye.";
            closedialog = true;
        }
    }
}
/* The end. */
"#;

/// The `Strife` document: every actor and item reference written as an
/// integer.
const STRIPE: &str = r#"namespace = "Strife";
conversation
{
    actor = 1;
    page
    {
        dialog = "Talk.";
        drop = 2;
        ifitem
        {
            item = 3;
            amount = 4;
        }
        choice
        {
            text = "Hi";
            cost
            {
                item = 5;
                amount = 6;
            }
            giveitem = 7;
            require
            {
                item = 8;
                amount = 1;
            }
            exclude
            {
                item = 9;
                amount = 1;
            }
        }
    }
}
"#;

/// The document carrying one unknown field at every level.
const UNKNOWN_FIELDS: &str = r#"namespace = "ZDoom";
topfield = 1;
conversation
{
    actor = "X";
    convfield = "c";
    page
    {
        dialog = "hi";
        pagefield = true;
        choice
        {
            text = "a";
            choicefield = "z";
        }
    }
}
"#;

/// Parses `text`, panicking with the message when it is no valid document.
fn parse(text: &str) -> Dialogue {
    match parse_usdf(text) {
        Ok(dialogue) => dialogue,
        Err(error) => panic!("expected a document, got {error}"),
    }
}

/// The `Format` message `text` fails with, panicking when it parses.
fn error_of(text: &str) -> String {
    match parse_usdf(text) {
        Ok(dialogue) => panic!(
            "expected an error, parsed {} conversations",
            dialogue.conversations.len()
        ),
        Err(CyberError::Format(message)) => message,
        Err(other) => panic!("expected a Format error, got {other:?}"),
    }
}

/// A page with only its dialog and choices set.
fn page_with(dialog: &str, choices: Vec<Choice>) -> Page {
    Page {
        dialog: dialog.to_owned(),
        choices,
        ..Page::default()
    }
}

/// A conversation with only its actor and pages set.
fn conversation_with(actor: &str, pages: Vec<Page>) -> Conversation {
    Conversation {
        actor: actor.to_owned(),
        pages,
        ..Conversation::default()
    }
}

#[test]
fn the_full_example_parses_to_its_head() {
    let dialogue = parse(FULL);
    assert_eq!(dialogue.namespace, "ZDoom");
    assert_eq!(dialogue.includes, ["SCRIPT00"]);
    assert!(
        dialogue.extra.is_empty(),
        "the example names no unknown fields"
    );
    assert_eq!(dialogue.conversations.len(), 1);
    let conversation = &dialogue.conversations[0];
    assert_eq!(conversation.actor, "ChaingunGuy");
    assert_eq!(conversation.id, Some(7));
    assert_eq!(conversation.class, None);
    assert_eq!(conversation.pages.len(), 2);
    let page = &conversation.pages[0];
    assert_eq!(page.name, "Chaingun Guy");
    assert_eq!(page.panel, "TALK");
    assert_eq!(page.voice, "DSVEND1");
    assert_eq!(
        page.dialog,
        "I have a cool chaingun! I want a shotgun though..."
    );
    assert_eq!(page.drop, "Shotgun");
    assert_eq!(page.userstring.as_deref(), Some("page data"));
    assert_eq!(page.link, Some(2));
    assert_eq!(
        page.ifitem,
        [ItemAmount {
            item: "Shotgun".to_owned(),
            amount: 1
        }]
    );
}

#[test]
fn the_full_example_parses_its_trade_choice() {
    let dialogue = parse(FULL);
    let choice = &dialogue.conversations[0].pages[0].choices[0];
    assert_eq!(choice.text, "Deal!");
    assert_eq!(
        choice.cost,
        [ItemAmount {
            item: "Shotgun".to_owned(),
            amount: 1
        }]
    );
    assert!(choice.displaycost);
    assert_eq!(choice.yesmessage, "A pleasure doing business.");
    assert_eq!(choice.nomessage, "No shotgun, no chaingun!");
    assert_eq!(choice.log, "trade");
    assert_eq!(choice.giveitem, "Chaingun");
    assert_eq!(choice.specialname.as_deref(), Some("Teleport"));
    assert_eq!(choice.special, Some(80));
    assert_eq!(choice.args, [1, 2]);
    assert_eq!(choice.nextpage, Some(2));
    assert!(choice.closedialog);
    assert_eq!(
        choice.require,
        [ItemAmount {
            item: "BlueKey".to_owned(),
            amount: 1
        }]
    );
    assert_eq!(
        choice.exclude,
        [ItemAmount {
            item: "RedKey".to_owned(),
            amount: 2
        }]
    );
}

#[test]
fn the_full_example_parses_its_tail() {
    let dialogue = parse(FULL);
    let page = &dialogue.conversations[0].pages[1];
    assert_eq!(page.name, "Chaingun Guy");
    assert_eq!(page.dialog, "I love this!");
    assert_eq!(page.goodbye, "Farewell.");
    assert!(page.ifitem.is_empty(), "the closing page has no ifitem");
    assert_eq!(page.choices.len(), 1);
    assert_eq!(page.choices[0].text, "Bye.");
    assert!(page.choices[0].closedialog);
    assert_eq!(page.choices[0].nextpage, None);
}

#[test]
fn writing_and_parsing_is_the_identity() {
    for text in [FULL, STRIPE, UNKNOWN_FIELDS] {
        let dialogue = parse(text);
        let written = write_usdf(&dialogue);
        assert_eq!(
            parse(&written),
            dialogue,
            "write then parse is identity for {text:?}"
        );
    }
}

#[test]
fn an_empty_dialogue_writes_and_parses_back() {
    let dialogue = Dialogue::default();
    let written = write_usdf(&dialogue);
    assert!(
        written.is_empty(),
        "an empty dialogue writes nothing: {written:?}"
    );
    assert_eq!(parse(&written), dialogue);
}

#[test]
fn a_hand_built_dialogue_survives_the_round_trip() {
    let mut dialogue = Dialogue {
        namespace: "Strife".to_owned(),
        includes: vec!["SCRIPT01".to_owned()],
        ..Dialogue::default()
    };
    let mut conversation = Conversation {
        actor: "12".to_owned(),
        id: Some(3),
        class: Some("Menu".to_owned()),
        ..Conversation::default()
    };
    let mut page = Page {
        name: "start".to_owned(),
        dialog: "Hi\nthere".to_owned(),
        drop: "12".to_owned(),
        userstring: Some("data".to_owned()),
        link: Some(1),
        ..Page::default()
    };
    let mut choice = Choice {
        text: "Go".to_owned(),
        displaycost: true,
        args: vec![0, 0, 7],
        nextpage: Some(-1),
        closedialog: true,
        giveitem: "12".to_owned(),
        special: Some(80),
        ..Choice::default()
    };
    page.ifitem.push(ItemAmount {
        item: "12".to_owned(),
        amount: 0,
    });
    choice.cost.push(ItemAmount {
        item: "13".to_owned(),
        amount: 2,
    });
    page.choices.push(choice);
    conversation.pages.push(page);
    dialogue.conversations.push(conversation);
    let written = write_usdf(&dialogue);
    assert!(
        written.contains("actor = 12;"),
        "Strife integers: {written}"
    );
    assert_eq!(parse(&written), dialogue, "write then parse is identity");
}

#[test]
fn strife_integers_survive_the_round_trip() {
    let dialogue = parse(STRIPE);
    let conversation = &dialogue.conversations[0];
    assert_eq!(conversation.actor, "1");
    assert_eq!(conversation.pages[0].drop, "2");
    assert_eq!(
        conversation.pages[0].ifitem[0],
        ItemAmount {
            item: "3".to_owned(),
            amount: 4
        }
    );
    let choice = &conversation.pages[0].choices[0];
    assert_eq!(
        choice.cost[0],
        ItemAmount {
            item: "5".to_owned(),
            amount: 6
        }
    );
    assert_eq!(choice.giveitem, "7");
    assert_eq!(choice.require[0].item, "8");
    assert_eq!(choice.exclude[0].item, "9");
    let written = write_usdf(&dialogue);
    assert!(
        written.contains("actor = 1;"),
        "the actor goes out bare: {written}"
    );
    assert!(!written.contains("actor = \"1\";"), "not quoted in Strife");
    assert!(
        written.contains("giveitem = 7;"),
        "the giveitem goes out bare"
    );
    assert_eq!(parse(&written), dialogue, "write then parse is identity");
}

#[test]
fn the_zdoom_namespace_quotes_digit_text() {
    let mut dialogue = parse(STRIPE);
    dialogue.namespace = "ZDoom".to_owned();
    let written = write_usdf(&dialogue);
    assert!(
        written.contains("actor = \"1\";"),
        "the ZDoom namespace quotes the reference: {written}"
    );
    assert_eq!(parse(&written), dialogue, "write then parse is identity");
}

#[test]
fn unknown_fields_survive_at_every_level() {
    let dialogue = parse(UNKNOWN_FIELDS);
    assert_eq!(dialogue.extra["topfield"], "1");
    let conversation = &dialogue.conversations[0];
    assert_eq!(conversation.extra["convfield"], "\"c\"");
    let page = &conversation.pages[0];
    assert_eq!(page.extra["pagefield"], "true");
    assert_eq!(page.choices[0].extra["choicefield"], "\"z\"");
    assert_eq!(
        parse(&write_usdf(&dialogue)),
        dialogue,
        "write then parse is identity"
    );
}

#[test]
fn field_and_block_names_are_case_insensitive() {
    let dialogue = parse(
        "namespace = \"ZDoom\";\nCONVERSATION {\nAcToR = \"X\";\nID = 3;\n\
                          PaGe {\nDiAlOG = \"hi\";\nChOiCe {\nTeXt = \"t\";\n}\n}\n}\n",
    );
    let conversation = &dialogue.conversations[0];
    assert_eq!(conversation.actor, "X");
    assert_eq!(conversation.id, Some(3));
    assert_eq!(conversation.pages[0].dialog, "hi");
    assert_eq!(conversation.pages[0].choices[0].text, "t");
}

#[test]
fn comments_are_eaten_everywhere() {
    let dialogue = parse(
        "// leading\nnamespace = \"ZDoom\"; /* inline */\n\
                         include = \"SCRIPT00\"; // tail\n\
                         conversation { actor = \"X\"; /* inside */ page { dialog = \"d\"; } }\n",
    );
    assert_eq!(dialogue.namespace, "ZDoom");
    assert_eq!(dialogue.includes, ["SCRIPT00"]);
    assert_eq!(dialogue.conversations.len(), 1);
    assert_eq!(dialogue.conversations[0].actor, "X");
    assert_eq!(dialogue.conversations[0].pages[0].dialog, "d");
}

#[test]
fn strings_keep_their_quotes_and_escapes() {
    let dialogue = parse(
        "namespace = \"ZDoom\";\nconversation { actor = \"X\"; \
                          page { dialog = \"He said \\\"hi\\\" and left\\n\"; } }\n",
    );
    assert_eq!(
        dialogue.conversations[0].pages[0].dialog,
        "He said \"hi\" and left\n"
    );
    let written = write_usdf(&dialogue);
    assert!(
        written.contains(r#"dialog = "He said \"hi\" and left\n""#),
        "the writer re-escapes: {written}"
    );
    assert_eq!(parse(&written), dialogue, "write then parse is identity");
}

#[test]
fn a_late_argument_pads_the_earlier_slots() {
    let dialogue = parse(
        "namespace = \"ZDoom\";\nconversation { page { choice { \
                          text = \"t\"; arg2 = 5; } } }",
    );
    assert_eq!(
        dialogue.conversations[0].pages[0].choices[0].args,
        [0, 0, 5]
    );
}

#[test]
fn a_clean_dialogue_carries_no_warnings() {
    assert!(check(&parse(FULL)).is_empty(), "the full example is clean");
}

#[test]
fn an_out_of_range_nextpage_warns() {
    let far = Choice {
        nextpage: Some(5),
        ..Choice::default()
    };
    let close = Choice {
        nextpage: Some(2),
        ..Choice::default()
    };
    let back = Choice {
        nextpage: Some(-3),
        ..Choice::default()
    };
    let dialogue = Dialogue {
        conversations: vec![conversation_with(
            "X",
            vec![
                page_with("a", vec![far, close, back]),
                page_with("b", vec![]),
            ],
        )],
        ..Dialogue::default()
    };
    let warnings = check(&dialogue);
    assert_eq!(warnings.len(), 2, "only the two out-of-range answers warn");
    assert_eq!(
        warnings[0],
        "conversations[0].pages[0].choices[0]: nextpage 5 is outside the \
         conversation's 2 pages"
    );
    assert_eq!(
        warnings[1],
        "conversations[0].pages[0].choices[2]: nextpage -3 is outside the \
         conversation's 2 pages"
    );
}

#[test]
fn an_out_of_range_link_warns() {
    let linked = Page {
        link: Some(9),
        ..page_with("a", vec![])
    };
    let dialogue = Dialogue {
        conversations: vec![conversation_with("X", vec![linked])],
        ..Dialogue::default()
    };
    let warnings = check(&dialogue);
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0],
        "conversations[0].pages[0]: link 9 is outside the conversation's 1 pages"
    );
}

#[test]
fn a_conversation_without_pages_warns() {
    let dialogue = Dialogue {
        conversations: vec![conversation_with("X", vec![])],
        ..Dialogue::default()
    };
    let warnings = check(&dialogue);
    assert_eq!(
        warnings,
        ["conversations[0]: the conversation has no pages"]
    );
}

#[test]
fn a_page_without_dialog_or_choices_warns() {
    let dialogue = Dialogue {
        conversations: vec![conversation_with("X", vec![Page::default()])],
        ..Dialogue::default()
    };
    let warnings = check(&dialogue);
    assert_eq!(
        warnings,
        ["conversations[0].pages[0]: the page has no dialog and no choices"]
    );
}

#[test]
fn an_empty_actor_warns() {
    let dialogue = Dialogue {
        conversations: vec![conversation_with("", vec![page_with("x", vec![])])],
        ..Dialogue::default()
    };
    let warnings = check(&dialogue);
    assert_eq!(
        warnings,
        ["conversations[0]: the conversation has no actor"]
    );
}

#[test]
fn two_conversations_with_one_actor_and_no_ids_warn() {
    let shared = conversation_with("X", vec![page_with("x", vec![])]);
    let dialogue = Dialogue {
        conversations: vec![shared.clone(), shared],
        ..Dialogue::default()
    };
    let warnings = check(&dialogue);
    assert_eq!(warnings.len(), 2, "each conversation of the pair warns");
    assert_eq!(
        warnings[0],
        "conversations[0]: actor 'X' is spoken by 2 conversations and none \
         carries an id"
    );
    assert_eq!(
        warnings[1],
        "conversations[1]: actor 'X' is spoken by 2 conversations and none \
         carries an id"
    );
}

#[test]
fn an_id_on_one_of_two_conversations_silences_the_shared_actor() {
    let mut named = conversation_with("X", vec![page_with("x", vec![])]);
    named.id = Some(1);
    let dialogue = Dialogue {
        conversations: vec![conversation_with("X", vec![page_with("x", vec![])]), named],
        ..Dialogue::default()
    };
    assert!(check(&dialogue).is_empty(), "the id disambiguates the pair");
}

#[test]
fn a_missing_semicolon_is_reported_with_its_position() {
    let message = error_of("namespace = \"ZDoom\"\nconversation {\n}\n");
    assert_eq!(
        message,
        "DIALOGUE 2:1: expected ';' after the value of 'namespace', found 'c'"
    );
}

#[test]
fn an_unclosed_block_is_reported_with_its_position() {
    let message = error_of("namespace = \"ZDoom\";\nconversation {\nactor = \"X\";\n");
    assert_eq!(message, "DIALOGUE 4:1: unterminated block: expected '}'");
}

#[test]
fn a_value_where_a_block_belongs_is_reported_with_its_position() {
    let message = error_of("namespace = \"ZDoom\";\nconversation = 5;\n");
    assert_eq!(
        message,
        "DIALOGUE 2:14: expected '{' to open the 'conversation' block, found '='"
    );
}

#[test]
fn a_sixth_choice_argument_is_reported_with_its_position() {
    let message = error_of(
        "namespace = \"ZDoom\";\nconversation {\npage {\nchoice {\n\
                           text = \"x\";\narg5 = 1;\n",
    );
    assert_eq!(
        message,
        "DIALOGUE 6:1: a choice carries at most five arguments \
         (arg0 to arg4), found 'arg5'"
    );
}

#[test]
fn a_non_integer_in_an_integer_field_is_reported_with_its_position() {
    let message = error_of(
        "namespace = \"ZDoom\";\nconversation {\nactor = \"X\";\n\
                           id = abc;\n}\n",
    );
    assert_eq!(
        message,
        "DIALOGUE 4:6: the value of 'id' must be an integer, found 'abc'"
    );
}

#[test]
fn a_non_boolean_in_a_flag_field_is_reported_with_its_position() {
    let message = error_of(
        "namespace = \"ZDoom\";\nconversation {\npage {\nchoice {\n\
                           closedialog = 1;\n}\n}\n}\n",
    );
    assert_eq!(
        message,
        "DIALOGUE 5:15: the value of 'closedialog' must be true or false, found '1'"
    );
}

#[test]
fn an_unterminated_string_names_the_dialogue_lump() {
    let message = error_of("namespace = \"ZDoom;\n");
    assert_eq!(
        message,
        "DIALOGUE 1:13: unterminated string: a raw newline ends it"
    );
}

#[test]
fn json_denies_unknown_fields() {
    let error = serde_json::from_str::<Dialogue>(r#"{"namespace": "ZDoom", "bogus": 1}"#)
        .expect_err("unknown fields are denied");
    assert!(
        error.to_string().contains("bogus"),
        "the refusal names it: {error}"
    );
}

#[test]
fn json_fills_missing_fields_with_defaults() {
    let dialogue: Dialogue =
        serde_json::from_str(r#"{"namespace": "ZDoom"}"#).expect("every field defaults");
    assert_eq!(dialogue.namespace, "ZDoom");
    assert!(dialogue.includes.is_empty(), "no includes");
    assert!(dialogue.conversations.is_empty(), "no conversations");
    assert!(dialogue.extra.is_empty(), "no unknown fields");
}

#[test]
fn json_round_trips_the_full_example() {
    let dialogue = parse(FULL);
    let json = serde_json::to_string(&dialogue).expect("the model serializes");
    let back: Dialogue = serde_json::from_str(&json).expect("and deserializes");
    assert_eq!(back, dialogue);
}

#[test]
fn empty_optional_fields_are_skipped_in_json() {
    assert_eq!(
        serde_json::to_string(&Dialogue::default()).expect("serializes"),
        "{}"
    );
    assert_eq!(
        serde_json::to_string(&Conversation::default()).expect("serializes"),
        "{}"
    );
}
