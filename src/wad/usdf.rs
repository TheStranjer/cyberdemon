//! `USDF` dialogues: the typed conversation model behind the `DIALOGUE`
//! lump, with its parser, writer and checks.
//!
//! `UZDoom` shows Strife-style conversations in any game. They live in a
//! map's `DIALOGUE` lump as `USDF`, a `UDMF`-like text with nested blocks.
//! [`parse_usdf`] reads that text into a [`Dialogue`]: the `namespace`
//! declaration, the `include` lines and the `conversation` blocks, each
//! with its `page`s and `choice`s. [`write_usdf`] renders a dialogue back
//! to source: tab-indented by depth, fields in model order, empty ones
//! omitted, the `namespace` first. Re-parsing written output yields an
//! equal dialogue.
//!
//! In the `ZDoom` namespace every actor or item is a class name string; in
//! the `Strife` namespace they are integers. The model holds the digits as
//! text either way ([`Conversation::actor`], [`ItemAmount::item`],
//! [`Page::drop`] and [`Choice::giveitem`] are strings), and the writer
//! emits them as bare integers again when the namespace is `Strife`. Fields
//! the model does not name survive a round trip in each level's `extra` map
//! as their `UDMF` source text; blocks the model does not name are skipped.
//!
//! [`check`] answers the warnings a dialogue may carry: `nextpage` and
//! `link` values outside the conversation's pages, conversations without
//! pages, pages without dialog and choices, empty actors and conversations
//! that share one actor without ids.
//!
//! The model shapes, the [`parse_usdf`], [`write_usdf`] and [`check`] entry
//! points and the failure builder stay here; reading the characters is the
//! private `parse` module over the shared `wad::udmf` cursor, rendering the
//! text the private `write` one and the unit tests the private `tests` one.
//! Nothing in this module knows about MCP or sessions; it is pure data.

mod parse;
mod write;

#[cfg(test)]
mod tests;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::error::CyberError;
use crate::wad::udmf::Pos;

/// Reads a `USDF` dialogue document from source text.
///
/// # Errors
///
/// [`CyberError::Format`] naming the `DIALOGUE line:column` of the first
/// token that breaks the grammar: a missing `'='`, `';'` or `'}'`, an
/// unterminated string, comment or block, a value where a block belongs, a
/// non-integer or non-string in a typed field, or a sixth choice argument.
/// The shared `UDMF` cursor reports its lexical failures at the same lines
/// and columns; its `TEXTMAP` label is rewritten to `DIALOGUE`, so every
/// failure names the lump it came from.
#[inline]
pub fn parse_usdf(text: &str) -> Result<Dialogue, CyberError> {
    match parse::Parser::new(text).parse() {
        Ok(dialogue) => Ok(dialogue),
        Err(CyberError::Format(message)) => Err(CyberError::Format(message.replacen(
            "TEXTMAP ",
            "DIALOGUE ",
            1,
        ))),
        Err(other) => Err(other),
    }
}

/// Renders a dialogue as `USDF` source text.
///
/// The `namespace` global goes first, then the `include` lines, the unknown
/// top-level fields and the `conversation` blocks in their order; inside
/// every block the fields follow the model's order and the empty ones are
/// omitted, the nested `ifitem`, `cost`, `require` and `exclude` blocks
/// written as blocks of their own and the `extra` fields last in key order.
/// Actor and item references are quoted strings, except in the `Strife`
/// namespace, where their digit text goes back out as bare integers.
/// Re-parsing the result gives back an equal dialogue.
#[must_use]
#[inline]
pub fn write_usdf(dialogue: &Dialogue) -> String {
    write::render(dialogue)
}

/// The warnings `dialogue` carries, each one a path-prefixed problem.
///
/// A path such as `conversations[0].pages[1].choices[2]` names the row: a
/// `nextpage` (its absolute value; a negative one means "go there and
/// close") or a `link` naming a page the conversation does not have, a
/// conversation without pages, a page without `dialog` and without choices,
/// an empty `actor`, and conversations that share one actor while none of
/// them carries an `id`. The answers are warnings only; they never refuse.
#[must_use]
#[inline]
pub fn check(dialogue: &Dialogue) -> Vec<String> {
    let mut warnings: Vec<String> = Vec::new();
    for (index, conversation) in dialogue.conversations.iter().enumerate() {
        check_conversation(index, conversation, &mut warnings);
    }
    check_shared_actors(dialogue, &mut warnings);
    warnings
}

/// The per-conversation warnings at `conversations[index]`: the empty actor,
/// the missing pages and the per-page and per-choice range checks.
fn check_conversation(index: usize, conversation: &Conversation, warnings: &mut Vec<String>) {
    let path = format!("conversations[{index}]");
    if conversation.actor.is_empty() {
        warnings.push(format!("{path}: the conversation has no actor"));
    }
    if conversation.pages.is_empty() {
        warnings.push(format!("{path}: the conversation has no pages"));
    }
    let page_count = conversation.pages.len();
    for (page_index, page) in conversation.pages.iter().enumerate() {
        let page_path = format!("{path}.pages[{page_index}]");
        check_page(&page_path, page, page_count, warnings);
    }
}

/// The warnings one page carries: the out-of-range `link` and the page with
/// neither dialog nor choices, then its choices.
fn check_page(path: &str, page: &Page, page_count: usize, warnings: &mut Vec<String>) {
    if let Some(link) = page.link {
        if !in_page_range(link.unsigned_abs(), page_count) {
            warnings.push(format!(
                "{path}: link {link} is outside the conversation's {page_count} pages"
            ));
        }
    }
    if page.dialog.is_empty() && page.choices.is_empty() {
        warnings.push(format!("{path}: the page has no dialog and no choices"));
    }
    for (choice_index, choice) in page.choices.iter().enumerate() {
        let choice_path = format!("{path}.choices[{choice_index}]");
        check_choice(&choice_path, choice, page_count, warnings);
    }
}

/// The warnings one choice carries: its `nextpage` outside the page range.
fn check_choice(path: &str, choice: &Choice, page_count: usize, warnings: &mut Vec<String>) {
    if let Some(nextpage) = choice.nextpage {
        if !in_page_range(nextpage.unsigned_abs(), page_count) {
            warnings.push(format!(
                "{path}: nextpage {nextpage} is outside the conversation's {page_count} pages"
            ));
        }
    }
}

/// Whether a page number names one of a conversation's `page_count` pages.
fn in_page_range(target: u64, page_count: usize) -> bool {
    let count = u64::try_from(page_count).unwrap_or(0_u64);
    target != 0_u64 && target <= count
}

/// The warning each conversation of a shared actor carries when that actor
/// speaks two or more conversations and none of them carries an `id`.
fn check_shared_actors(dialogue: &Dialogue, warnings: &mut Vec<String>) {
    let mut by_actor: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, conversation) in dialogue.conversations.iter().enumerate() {
        if conversation.actor.is_empty() {
            continue;
        }
        by_actor
            .entry(conversation.actor.as_str())
            .or_default()
            .push(index);
    }
    for (actor, indices) in by_actor {
        if indices.len() < 2 {
            continue;
        }
        let all_unnamed = indices.iter().all(|index| {
            dialogue
                .conversations
                .get(*index)
                .is_some_and(|conversation| conversation.id.is_none())
        });
        if !all_unnamed {
            continue;
        }
        let count = indices.len();
        for index in indices {
            warnings.push(format!(
                "conversations[{index}]: actor '{actor}' is spoken by {count} \
                 conversations and none carries an id"
            ));
        }
    }
}

/// A `USDF` parse failure at `pos`, as a client sees it.
fn err_at(pos: Pos, message: &str) -> CyberError {
    CyberError::Format(format!("DIALOGUE {}:{}: {message}", pos.line, pos.col))
}

/// A whole `DIALOGUE` lump: the namespace declaration, the included script
/// lumps and the conversations.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dialogue {
    /// The declared namespace (`ZDoom`, `Strife`, ...); empty when the
    /// document declares none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub namespace: String,
    /// The lumps the document includes, in written order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<String>,
    /// The conversations, in written order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conversations: Vec<Conversation>,
    /// Fields this model does not name, as their `UDMF` source text, keyed
    /// by lowercased field name; empty when the document names none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

/// One conversation: the actor that speaks it, its optional id and menu
/// class, and its pages, numbered from 1 in written order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conversation {
    /// The speaking actor: a class name in the `ZDoom` namespace, the digits
    /// of a conversation id as text in the `Strife` one; empty when the
    /// document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub actor: String,
    /// The conversation id, when the document assigns one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    /// The conversation menu class override, when the document names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// The pages, numbered from 1 in written order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<Page>,
    /// Fields this model does not name (see [`Dialogue::extra`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

/// One page of a conversation: what the actor says, how the page looks and
/// what the player may answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// The name shown in the page's upper-left corner; empty when the
    /// document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The lump rendered as the page's background; empty when the document
    /// names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub panel: String,
    /// The narration sound lump; empty when the document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub voice: String,
    /// The page's dialog text; empty when the page only offers choices.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dialog: String,
    /// The custom goodbye message; empty leaves the generic goodbyes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goodbye: String,
    /// The item the actor drops when killed: a class name in the `ZDoom`
    /// namespace, the digits of a conversation id as text in `Strife`;
    /// empty when the document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub drop: String,
    /// Data passed to a custom conversation menu class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub userstring: Option<String>,
    /// The page to jump to when every `ifitem` condition is satisfied;
    /// pages are numbered from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<i64>,
    /// The item amounts the player must carry for the `link` jump; all of
    /// them must be satisfied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ifitem: Vec<ItemAmount>,
    /// The choices the player may pick, in written order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    /// Fields this model does not name (see [`Dialogue::extra`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

/// One answer the player can pick on a page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// The text of the choice; empty when the document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The items the choice costs; all of them must be satisfied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cost: Vec<ItemAmount>,
    /// Whether the cost shows with the choice.
    #[serde(default)]
    pub displaycost: bool,
    /// The console text added when the choice is accepted; empty when the
    /// document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub yesmessage: String,
    /// The console text added when the choice is denied; empty when the
    /// document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nomessage: String,
    /// The `LOG` entry used on success; empty when the document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub log: String,
    /// The item the choice gives on success: a class name in the `ZDoom`
    /// namespace, the digits of a conversation id as text in `Strife`;
    /// empty when the document names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub giveitem: String,
    /// The special to call by name, in place of its number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specialname: Option<String>,
    /// The special the choice executes on success.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special: Option<i64>,
    /// The special's arguments, `arg0` through `arg4`; empty when the
    /// document names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<i64>,
    /// The page the choice jumps to; pages are numbered from 1 and a
    /// negative value means "go there and close".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nextpage: Option<i64>,
    /// Whether the dialog closes upon selecting the choice.
    #[serde(default)]
    pub closedialog: bool,
    /// The item amounts the player must carry for the choice to show; all
    /// of them must be satisfied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub require: Vec<ItemAmount>,
    /// The item amounts the player must stay below for the choice to show;
    /// all of them must be satisfied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<ItemAmount>,
    /// Fields this model does not name (see [`Dialogue::extra`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

/// One item amount: an inventory reference and its count.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemAmount {
    /// The item: a class name in the `ZDoom` namespace, the digits of a
    /// conversation id as text in `Strife`; empty when the document names
    /// none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub item: String,
    /// How many of the item.
    #[serde(default)]
    pub amount: i64,
}
