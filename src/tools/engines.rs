//! Engine routing tools: `list_engines` and `set_engine` (see the `engines`
//! router on [`crate::server::Cyberdemon`]), plus the shared engine guard
//! every port-only tool routes through.
//!
//! The client states once, with `set_engine`, which source port it builds
//! for — or per call, through the `engine` parameter the port-only tools
//! carry — and every port-only tool asks [`require_capability`] (or
//! [`require_udmf`] for the `UDMF`-shaped features) instead of naming a
//! port. The registry itself is [`crate::engine`]: [`resolve_engine`]
//! folds a call's value over the session's choice, and the guards answer
//! with the uniform [`CyberError::Conflict`] refusal naming the
//! capability, the targeted engine and the engines that do carry it.
//!
//! The helpers are `pub` for the same reason
//! [`crate::session::textures::TextureSet`] is: the engine-only tool
//! slices that build on them land in later tickets, and an unused
//! crate-private item would not survive the `dead_code` check until they
//! do. The group's unit tests live in `engines/tests.rs`.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData, tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{Capability, Engine, engines_with};
use crate::error::CyberError;
use crate::named::{Named as _, parse_named};
use crate::server::Cyberdemon;
use crate::session::Session;
use crate::tools::reply;
use crate::wad::classify::MapFormat;
use crate::wad::map::{FlagFamily, Map};

/// The hint every [`require_udmf`] refusal carries.
const UDMF_HINT: &str = "run convert_map_format with to: \"udmf\", namespace: \"zdoom\"";

/// The `UDMF` namespace a map with no declared one writes as, which this
/// guard reads its namespace off too (a `UDMF` map always decodes with one
/// declared; the default covers a hand-built [`Map`]).
const DEFAULT_NAMESPACE: &str = "zdoom";

/// Arguments for [`Cyberdemon::set_engine`].
#[derive(Debug, Deserialize, JsonSchema)]
struct SetEngineParams {
    /// The engine to build for: `"vanilla"` or `"uzdoom"`, matched
    /// case-insensitively. An unknown name is refused listing every
    /// registered engine.
    engine: String,
}

/// One row of the [`Cyberdemon::list_engines`] report.
#[derive(Serialize)]
struct EngineRow {
    /// The engine's wire name.
    engine: Engine,
    /// The engine's human-readable label.
    label: &'static str,
    /// One line on what the engine is.
    summary: &'static str,
    /// The engine this one inherits from, `null` at the root.
    parent: Option<Engine>,
    /// The lump namespaces the engine reads, its ancestors' included.
    namespaces: Vec<&'static str>,
    /// The capabilities the engine carries, its ancestors' included.
    capabilities: Vec<Capability>,
}

/// Structured result of [`Cyberdemon::list_engines`].
#[derive(Serialize)]
struct ListReport {
    /// The engine the session builds for.
    current: Engine,
    /// Every registered engine, in registry order.
    engines: Vec<EngineRow>,
}

/// Structured result of [`Cyberdemon::set_engine`].
#[derive(Debug, Serialize)]
struct SetReport {
    /// The engine the session now builds for.
    engine: Engine,
    /// Its human-readable label.
    label: &'static str,
    /// The engine the session built for before.
    previous: Engine,
    /// The capabilities the new engine carries, its ancestors' included.
    capabilities: Vec<Capability>,
}

/// The namespaces an engine reads, its ancestors' included, nearest
/// ancestor first (the registry's rows never repeat one within a lineage).
fn inherited_namespaces(engine: Engine) -> Vec<&'static str> {
    engine
        .lineage()
        .into_iter()
        .flat_map(|ancestor| ancestor.profile().namespaces.iter().copied())
        .collect()
}

/// One engine's registry row: its profile with the inherited namespaces
/// and capabilities folded in.
fn engine_row(engine: Engine) -> EngineRow {
    EngineRow {
        engine,
        label: engine.label(),
        summary: engine.profile().summary,
        parent: engine.profile().parent,
        namespaces: inherited_namespaces(engine),
        capabilities: engine.capabilities(),
    }
}

/// The session's registry view: the engine it builds for and every
/// registered engine's row.
fn list_report(session: &Session) -> ListReport {
    ListReport {
        current: session.engine(),
        engines: Engine::ALL.iter().copied().map(engine_row).collect(),
    }
}

/// Validate the request, then adopt it into the session's engine.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] for an unknown engine name: the uniform
/// [`parse_named`] refusal listing every registered engine.
fn set_run(session: &mut Session, args: &SetEngineParams) -> Result<SetReport, CyberError> {
    let target = resolve_engine(session, Some(&args.engine))?;
    let previous = session.engine();
    session.set_engine(target);
    Ok(SetReport {
        engine: target,
        label: target.label(),
        previous,
        capabilities: target.capabilities(),
    })
}

/// The engine a call targets: its `engine` value when given, else the
/// session's choice. This is the fold every port-only tool's `engine`
/// parameter routes through.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] for an unknown engine name: the uniform
/// [`parse_named`] refusal naming the `engine` field and listing every
/// registered engine.
#[inline]
pub fn resolve_engine(session: &Session, engine: Option<&str>) -> Result<Engine, CyberError> {
    engine.map_or_else(|| Ok(session.engine()), |text| parse_named("engine", text))
}

/// The engine a call targets, checked against `capability`: resolves
/// through [`resolve_engine`] and then requires the engine to carry the
/// capability, its ancestors' included.
///
/// # Errors
///
/// [`resolve_engine`]'s refusal, and [`CyberError::Conflict`] naming the
/// capability and the targeted engine when it lacks the capability, with a
/// hint naming the first engine that does carry it.
#[inline]
pub fn require_capability(
    session: &Session,
    engine: Option<&str>,
    capability: Capability,
) -> Result<Engine, CyberError> {
    let resolved = resolve_engine(session, engine)?;
    if resolved.supports(capability) {
        return Ok(resolved);
    }
    let supporters = engines_with(capability);
    Err(CyberError::Conflict(format!(
        "{} need an engine that supports them; this call targets {}",
        capability.name(),
        resolved.label()
    ))
    .with_hint(supporter_hint(&supporters, capability)))
}

/// The hint naming the engines that carry `capability`: the first carrier,
/// or the fact that none does when the registry holds none.
fn supporter_hint(supporters: &[Engine], capability: Capability) -> String {
    supporters.first().map_or_else(
        || format!("no registered engine supports {}", capability.name()),
        |engine| {
            format!(
                "pass engine: \"{}\", or call set_engine once if the project targets {}",
                engine.name(),
                engine.label()
            )
        },
    )
}

/// Requires `map` to be a `UDMF` block the engine's extended fields can live on.
///
/// The block must be `UDMF` format, declare a namespace the engine reads,
/// and sit in the `Hexen` flag family — so a `zdoom` map, never a
/// `doom`-namespace one whose fields come from the `Doom` tables.
///
/// # Errors
///
/// [`CyberError::Conflict`] for each unmet condition, naming the map and
/// what it holds instead, each carrying the shared `convert_map_format`
/// hint.
#[inline]
pub fn require_udmf(map: &Map, engine: Engine) -> Result<(), CyberError> {
    if map.format != MapFormat::Udmf {
        return Err(CyberError::Conflict(format!(
            "{} is a binary {} map; {} reads its extended fields from UDMF maps only",
            map.name,
            map.format.as_str(),
            engine.label()
        ))
        .with_hint(UDMF_HINT));
    }
    let namespace = map.udmf_namespace.as_deref().unwrap_or(DEFAULT_NAMESPACE);
    if !engine.reads_namespace(namespace) {
        return Err(CyberError::Conflict(format!(
            "{} declares the {namespace:?} namespace, which {} does not read",
            map.name,
            engine.label()
        ))
        .with_hint(UDMF_HINT));
    }
    if map.flag_family() != FlagFamily::Hexen {
        return Err(CyberError::Conflict(format!(
            "{} uses the Doom flag tables (namespace {namespace:?}); {} needs a \
             Hexen-family namespace such as \"zdoom\"",
            map.name,
            engine.label()
        ))
        .with_hint(UDMF_HINT));
    }
    Ok(())
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "rmcp's documented multi-group layout needs one #[tool_router] impl block per group"
)]
#[tool_router(router = engines_router, vis = "pub(crate)")]
impl Cyberdemon {
    /// Lists the engine registry and the session's target port.
    #[tool(
        description = "Reports the engine registry: the source port this session builds for and every registered engine with its label, summary, parent, lump namespaces and capabilities, inherited ones included. Use it before set_engine to see what a port carries; a tool whose description starts with an engine label in brackets needs that engine."
    )]
    fn list_engines(&self) -> Result<CallToolResult, ErrorData> {
        reply(
            self.state()
                .with_session(|session| Ok(list_report(session))),
        )
    }

    /// Sets the engine the session builds for.
    #[tool(
        description = "Sets the source port this session builds for. Names are \"vanilla\" or \"uzdoom\", matched case-insensitively; an unknown name is refused listing every registered engine. The engine is session state outside the undo history - opening a WAD does not reset it. Call it with \"uzdoom\" when the project targets UZDoom; tools marked [UZDoom] need it."
    )]
    fn set_engine(
        &self,
        Parameters(args): Parameters<SetEngineParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(self.state().with_session(|session| set_run(session, &args)))
    }
}

#[cfg(test)]
mod tests;
