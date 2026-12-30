//! Dialogue tools: [`Cyberdemon::get_dialogue`] and
//! [`Cyberdemon::set_dialogue`] (see the `dialogue` router on
//! [`crate::server::Cyberdemon`]).
//!
//! `UZDoom` shows Strife-style NPC conversations in any game. They live
//! in a map block's `DIALOGUE` lump as `USDF`, the nested-block `UDMF`
//! dialect [`crate::wad::usdf`] reads and writes; the client states
//! conversations as JSON and these tools fold them into that lump. The
//! pure decisions — the merge policy, the request checks, the lump read
//! and write and the known-class warnings — live in the private `plan`
//! module; this file resolves the engine and the map, runs the checks
//! and assembles the reports.
//!
//! Both tools carry the `[UZDoom] ` label and the optional `engine`
//! argument every port-only tool routes through
//! [`require_capability`](crate::tools::engines::require_capability);
//! `set_dialogue` additionally requires the map to be a `Hexen`-family
//! `UDMF` block ([`require_udmf`](crate::tools::engines::require_udmf))
//! and is one [`crate::session::Session::edit_map`] step, a property
//! edit that never invalidates nodes.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData, tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map as JsonMap, Value};

use crate::engine::{Capability, Engine};
use crate::error::CyberError;
use crate::server::Cyberdemon;
use crate::session::Session;
use crate::tools::engines::{require_capability, require_udmf};
use crate::tools::maps::{common, params::edit_result_fragment};
use crate::tools::reply;
use crate::wad::map::Map;
use crate::wad::name::LumpName;
use crate::wad::usdf::{Conversation, Dialogue};

mod plan;

#[cfg(test)]
mod tests;

/// Arguments for [`Cyberdemon::get_dialogue`].
#[derive(Debug, Deserialize, JsonSchema)]
struct GetDialogueParams {
    /// The map to read, e.g. `"MAP01"`. Defaults to the session's active
    /// map; with none active, the merged view's only map when it holds
    /// exactly one. Without either the call fails with `invalid_argument`.
    #[serde(default)]
    map: Option<String>,
    /// The engine the call targets: `"uzdoom"` or the session's engine.
    /// An engine without the `dialogue` capability refuses with
    /// `conflict`.
    #[serde(default)]
    engine: Option<String>,
}

/// Arguments for [`Cyberdemon::set_dialogue`].
#[derive(Debug, Deserialize, JsonSchema)]
struct SetDialogueParams {
    /// The map to write, e.g. `"MAP01"`. Defaults to the session's active
    /// map; with none active, the merged view's only map when it holds
    /// exactly one. Without either the call fails with `invalid_argument`.
    #[serde(default)]
    map: Option<String>,
    /// The conversations to store, in the order they should appear. Each
    /// carries its `actor` (a `ZScript`/`DECORATE` class name such as
    /// `"Merchant"`), an optional `id`, and its `pages` with their
    /// `choices`; actors and items are class names like `"Clip"`,
    /// `"RedCard"` or `"Medikit"`.
    conversations: Vec<Conversation>,
    /// How the stored conversations are treated: `"merge"` (the default:
    /// a conversation replaces the stored one with the same `actor` and
    /// `id`, the others stay) or `"replace_all"` (the list becomes the
    /// whole dialogue; an empty list removes the lump).
    #[serde(default)]
    mode: Option<String>,
    /// The engine the call targets: `"uzdoom"` or the session's engine.
    /// An engine without the `dialogue` capability refuses with
    /// `conflict`.
    #[serde(default)]
    engine: Option<String>,
}

/// Structured result of [`Cyberdemon::get_dialogue`].
#[derive(Serialize)]
struct GetReport {
    /// The engine the call ran against.
    engine: Engine,
    /// The map that was read.
    map: LumpName,
    /// Whether the map's block carries a `DIALOGUE` lump.
    present: bool,
    /// The parsed document: empty when `present` is `false`.
    dialogue: Dialogue,
    /// The checks' warnings over the document, plus the actors none of
    /// the session's custom classes names.
    warnings: Vec<String>,
}

/// Structured result of [`Cyberdemon::set_dialogue`], with the standard
/// edit fragment (`map`, `nodes_invalidated`, `copied_to_working`)
/// flattened in.
#[derive(Serialize)]
struct SetReport {
    /// The engine the call ran against.
    engine: Engine,
    /// The conversations the map holds after the step.
    conversations: usize,
    /// Conversations appended to the stored ones.
    added: usize,
    /// Stored conversations replaced by an incoming one with the same
    /// `actor` and `id`.
    replaced: usize,
    /// Stored conversations the step dropped (`replace_all` only).
    removed: usize,
    /// The checks' warnings over the stored document, plus the actors
    /// none of the session's custom classes names.
    warnings: Vec<String>,
    /// The standard map-edit fragment.
    #[serde(flatten)]
    edit: JsonMap<String, Value>,
}

/// `get_dialogue`'s work: resolve the engine and the map, read the
/// block's `DIALOGUE` lump and report the parsed document with its
/// warnings. A block without the lump answers `present: false` and the
/// empty dialogue; a binary block can never carry one.
///
/// # Errors
///
/// [`require_capability`]'s refusal for an engine without the dialogue
/// capability, [`common::resolve_map_name`]'s and
/// [`common::current_map`]'s for an unknown map, and
/// [`plan::stored_dialogue`]'s for a lump that is no `UTF-8` or no
/// readable `USDF`.
fn get_run(session: &Session, args: &GetDialogueParams) -> Result<GetReport, CyberError> {
    let engine = require_capability(session, args.engine.as_deref(), Capability::Dialogue)?;
    let name = common::resolve_map_name(session, args.map.as_deref())?;
    let map = common::current_map(session, name)?;
    let dialogue = plan::stored_dialogue(&map)?;
    let warnings = dialogue
        .as_ref()
        .map_or_else(Vec::new, |stored| stored_warnings(session, stored));
    Ok(GetReport {
        engine,
        map: name,
        present: dialogue.is_some(),
        dialogue: dialogue.unwrap_or_default(),
        warnings,
    })
}

/// The warnings one document carries against the session's custom
/// classes: the merged view's definition texts, which a read that fails
/// answers with none — the actor check is skipped rather than guessed
/// in that case, the same way an empty custom set skips it.
fn stored_warnings(session: &Session, dialogue: &Dialogue) -> Vec<String> {
    let (sources, _notes) = session.custom_sources().unwrap_or_default();
    plan::warnings_for(dialogue, &plan::known_classes(&sources))
}

/// `set_dialogue`'s work: resolve the engine, the mode and the map,
/// require the map to be a `Hexen`-family `UDMF` block, refuse the
/// conversations that can never be stored, then run the one undoable
/// edit that folds them into the block's `DIALOGUE` lump.
///
/// # Errors
///
/// [`require_capability`]'s refusal for an engine without the dialogue
/// capability, [`plan::parse_mode`]'s for an unknown mode,
/// [`common::resolve_map_name`]'s and [`common::current_map`]'s for an
/// unknown map, [`require_udmf`]'s for a map that is not a `Hexen`-family
/// `UDMF` block and [`plan::validate`]'s for a conversation that can
/// never be stored.
fn set_run(session: &mut Session, args: SetDialogueParams) -> Result<SetReport, CyberError> {
    let engine = require_capability(session, args.engine.as_deref(), Capability::Dialogue)?;
    let mode = plan::parse_mode(args.mode.as_deref())?;
    let name = common::resolve_map_name(session, args.map.as_deref())?;
    let map = common::current_map(session, name)?;
    require_udmf(&map, engine)?;
    plan::validate(&args.conversations)?;
    let conversations = args.conversations;
    let label = format!("set dialogue {name}");
    let (outcome, report) = session.edit_map(name, &label, move |block| {
        apply_dialogue(block, conversations, mode)
    })?;
    let warnings = stored_warnings(session, &outcome.dialogue);
    Ok(SetReport {
        engine,
        conversations: outcome.dialogue.conversations.len(),
        added: outcome.counts.added,
        replaced: outcome.counts.replaced,
        removed: outcome.counts.removed,
        warnings,
        edit: edit_result_fragment(&report),
    })
}

/// The edit closure: read the block's stored document, fold the
/// incoming conversations into it under `mode`, and store the result —
/// or drop the lump when no conversation is left.
///
/// # Errors
///
/// [`plan::stored_dialogue`]'s refusals for a stored lump that is no
/// readable `USDF`.
fn apply_dialogue(
    map: &mut Map,
    conversations: Vec<Conversation>,
    mode: plan::Mode,
) -> Result<plan::Outcome, CyberError> {
    let stored = plan::stored_dialogue(map)?;
    let outcome = plan::merge_conversations(stored, conversations, mode);
    if outcome.dialogue.conversations.is_empty() {
        plan::drop_dialogue(map);
    } else {
        plan::store_dialogue(map, &outcome.dialogue);
    }
    Ok(outcome)
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "rmcp's documented multi-group layout needs one #[tool_router] impl block per group"
)]
#[tool_router(router = dialogue_router, vis = "pub(crate)")]
impl Cyberdemon {
    /// Reads a map's `UZDoom` conversation document.
    #[tool(
        description = "[UZDoom] Reads one map's DIALOGUE lump - the UZDoom conversation document between TEXTMAP and ENDMAP - and returns it parsed as the typed dialogue model with the lump's presence flag; without the lump, present is false and the dialogue is empty. A player starts a conversation by using a thing whose class matches a conversation actor (provided the actor is not hostile), or through line special 18 StartConversation; a thing's own conversation can also be named through its UDMF conversation field. Warnings name out-of-range page jumps and actors no known class carries."
    )]
    fn get_dialogue(
        &self,
        Parameters(args): Parameters<GetDialogueParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(self.state().with_session(|session| get_run(session, &args)))
    }

    /// Writes a map's `UZDoom` conversation document.
    #[tool(
        description = "[UZDoom] Writes one map's DIALOGUE lump - the UZDoom conversation document - as one undoable edit declaring namespace ZDoom: mode merge (default) replaces the stored conversation with the same actor and id, the others stay; mode replace_all makes the list the whole dialogue, and an empty list removes the lump. Actors and items are class names like Clip or Zombieman. An empty actor, a choice without text, over five arguments or an out-of-range nextpage/link refuses with invalid_argument naming its path; everything else the checks find is a warning. Property-only: nodes are never invalidated."
    )]
    fn set_dialogue(
        &self,
        Parameters(args): Parameters<SetDialogueParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(self.state().with_session(|session| set_run(session, args)))
    }
}
