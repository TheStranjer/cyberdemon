//! The `floors3d` tool group: `add_3d_floor` (see the `floors3d` router
//! on [`crate::server::Cyberdemon`]).
//!
//! `UZDoom` puts floors above floors - bridges, platforms, water - with
//! the `Sector_Set3DFloor` special on a line of a control sector drawn
//! outside the map. This group hides that bookkeeping: the client says
//! "a solid slab from 64 to 80 in these sectors" and the tool settles
//! the one shared tag (reusing it when every target already carries the
//! same one no other sector holds, minting a fresh one otherwise - into
//! `tag` when free, into the `moreids` text when not), draws the
//! control square into the first free cell of the column right of the
//! map and dresses its first line with the special, all inside one
//! [`crate::session::Session::edit_map`] step over the pure
//! [`crate::wad::map::features::floor3d`] core. The room's own lines
//! and things are never touched.
//!
//! The call is engine-gated: it resolves through
//! [`require_capability`](crate::tools::engines::require_capability)
//! with the `three_d_floors` capability and
//! [`require_udmf`](crate::tools::engines::require_udmf), so only a
//! `UDMF` `Hexen`-family map of a `UZDoom`-targeting session carries
//! one. The group's unit tests live in `floors3d/tests.rs`.

#[cfg(test)]
mod tests;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData, tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map as JsonMap, Value};

use crate::engine::Capability;
use crate::engine::Engine;
use crate::error::CyberError;
use crate::named::{Named as _, parse_named};
use crate::server::Cyberdemon;
use crate::session::Session;
use crate::themes::Role;
use crate::tools::engines::{require_capability, require_udmf};
use crate::tools::maps::common;
use crate::tools::maps::params::{
    ElementKind, IndexSelector, check_indices, edit_result_fragment, join, validate_texture_name,
};
use crate::tools::reply;
use crate::tools::themes::theme_texture;
use crate::wad::classify::MapFormat;
use crate::wad::map::Map;
use crate::wad::map::features::floor3d::{Floor3DSpec, FloorKind, build_floor3d, flag_word};

/// The steps every `add_3d_floor` result hands the caller.
const NEXT_STEPS: [&str; 2] = [
    "build_all_nodes to rebuild the nodes the geometry edit emptied",
    "render_view from inside a target sector to see the slab",
];

/// Arguments for [`Cyberdemon::add_3d_floor`].
#[derive(Debug, Deserialize, JsonSchema)]
struct Add3DFloorParams {
    /// The engine the call targets: `"uzdoom"` or the session's engine
    /// when absent. The call is refused unless the engine carries the
    /// 3D-floor capability.
    #[serde(default)]
    engine: Option<String>,
    /// The map to edit. Defaults to the session's active map; with none
    /// active, the merged view's only map when it holds exactly one.
    #[serde(default)]
    map: Option<String>,
    /// The target sectors the slab lands in: one index or a list of
    /// them. Every sector must hold a room the slab touches.
    sectors: IndexSelector,
    /// The slab's bottom height in whole map units.
    bottom: i32,
    /// The slab's top height in whole map units; it must be above
    /// `bottom` unless the `thin` flag is passed.
    top: i32,
    /// How the slab behaves: `"solid"` (the default) blocks like a
    /// floor, `"water"` is swimmable, `"nonsolid"` blocks nothing.
    #[serde(default)]
    kind: Option<String>,
    /// The slab's top face flat; defaults to the theme's floor flat.
    #[serde(default)]
    top_flat: Option<String>,
    /// The slab's bottom face flat; defaults to `top_flat`.
    #[serde(default)]
    bottom_flat: Option<String>,
    /// The slab's side texture; defaults to the theme's wall texture.
    #[serde(default)]
    side_texture: Option<String>,
    /// The slab's alpha, 0..=255: 255 opaque, 0 draws nothing.
    /// Defaults to 255, or 128 for water.
    #[serde(default)]
    alpha: Option<i32>,
    /// The control sector's light level, 0..=255; defaults to the
    /// first target sector's light.
    #[serde(default)]
    light: Option<i32>,
    /// Rendering flags, each named: `"no_shadow"` (1), `"fog"` (4),
    /// `"thin"` (8, zero thickness), `"additive"` (64), `"fade_walls"`
    /// (512) and `"no_damage"` (2048).
    #[serde(default)]
    flags: Option<Vec<String>>,
    /// Whether the slab's inside is drawn; defaults to true for water
    /// and false for every other kind.
    #[serde(default)]
    draw_inside: Option<bool>,
}

/// Structured result of [`Cyberdemon::add_3d_floor`].
#[derive(Serialize)]
struct Floor3DReport {
    /// The engine the call ran against.
    engine: Engine,
    /// Index of the drawn control sector.
    control_sector: usize,
    /// Index of the special-160 control line.
    control_line: usize,
    /// The one tag the target sectors share.
    tag: i32,
    /// The target sectors, ascending.
    sectors: Vec<usize>,
    /// The canonical kind name the slab got.
    kind: &'static str,
    /// The slab's top height.
    top: i32,
    /// The slab's bottom height.
    bottom: i32,
    /// Per target sector, the open vertical gaps its slabs leave,
    /// bottom to top, as `[low, high]` pairs.
    openings: BTreeMap<usize, Vec<(i32, i32)>>,
    /// The warnings the call gathered: tight headroom, an overlap with
    /// an existing solid slab, a sloped target.
    warnings: Vec<String>,
    /// The steps the result hands the caller.
    next_steps: &'static [&'static str],
    /// The standard `map`/`nodes_invalidated`/`copied_to_working` fragment.
    #[serde(flatten)]
    edit: JsonMap<String, Value>,
}

/// The `kind` parameter as a [`FloorKind`]: `"solid"` when absent.
///
/// # Errors
///
/// [`parse_named`]'s refusal for an unknown name.
fn parse_kind(given: Option<&str>) -> Result<FloorKind, CyberError> {
    given.map_or_else(
        || Ok(FloorKind::default()),
        |text| parse_named("kind", text),
    )
}

/// The `flags` list as the `args[2]` word: every name through
/// [`parse_named`] on its own `flags[i]` path, the bits summed.
///
/// # Errors
///
/// [`parse_named`]'s refusal for an unknown name.
fn parse_flags(given: Option<&[String]>) -> Result<i32, CyberError> {
    let Some(texts) = given else {
        return Ok(0_i32);
    };
    let mut chosen = Vec::with_capacity(texts.len());
    for (position, text) in texts.iter().enumerate() {
        let field = format!("flags[{position}]");
        chosen.push(parse_named(&field, text)?);
    }
    Ok(flag_word(&chosen))
}

/// Refuses a value outside `0..=255`: alpha and light are byte values.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] naming the value and the range.
fn check_byte(name: &str, value: i32) -> Result<(), CyberError> {
    if (0_i32..=255_i32).contains(&value) {
        return Ok(());
    }
    Err(CyberError::InvalidArgument(format!(
        "{name} {value} is outside 0..=255: alpha and light levels are byte values"
    )))
}

/// The `alpha` parameter: the given value checked into `0..=255`, or
/// the kind's default (128 for water, 255 for every other kind).
///
/// # Errors
///
/// [`check_byte`]'s refusal.
fn resolve_alpha(kind: FloorKind, given: Option<i32>) -> Result<i32, CyberError> {
    let alpha = given.unwrap_or_else(|| kind.default_alpha());
    check_byte("alpha", alpha)?;
    Ok(alpha)
}

/// The `light` parameter: the given value checked into `0..=255`, or
/// the first target sector's light level.
///
/// # Errors
///
/// [`check_byte`]'s refusal.
fn resolve_light(map: &Map, sectors: &[usize], given: Option<i32>) -> Result<i32, CyberError> {
    let light = match given {
        Some(light) => light,
        None => sectors
            .first()
            .and_then(|&index| map.sectors.get(index))
            .map_or(0_i32, |sector| sector.light),
    };
    check_byte("light", light)?;
    Ok(light)
}

/// The three dressings the slab wears: the explicit names validated for
/// the map's format, each defaulting to the theme (`bottom_flat` to
/// `top_flat`, `side_texture` to the theme's wall).
///
/// # Errors
///
/// [`theme_texture`]'s errors and [`validate_texture_name`]'s refusals.
fn resolve_skins(
    session: &Session,
    format: MapFormat,
    args: &Add3DFloorParams,
) -> Result<(String, String, String), CyberError> {
    let themed_top = theme_texture(session, Role::Floor)?;
    let top_flat = validate_texture_name(
        args.top_flat.as_deref().unwrap_or(themed_top.as_str()),
        format,
    )?;
    let bottom_flat = validate_texture_name(
        args.bottom_flat.as_deref().unwrap_or(top_flat.as_str()),
        format,
    )?;
    let themed_side = theme_texture(session, Role::Wall)?;
    let side = validate_texture_name(
        args.side_texture.as_deref().unwrap_or(themed_side.as_str()),
        format,
    )?;
    Ok((top_flat, bottom_flat, side))
}

/// `add_3d_floor`'s work: resolve the parameters, then run the whole
/// build as one [`Session::edit_map`] step.
///
/// # Errors
///
/// [`require_capability`]'s and [`require_udmf`]'s refusals for a
/// vanilla session or a non-`UDMF` map, [`common::resolve_map_name`]'s
/// and [`common::current_map`]'s map refusals, the index and argument
/// refusals of [`check_indices`], [`parse_kind`], [`parse_flags`],
/// [`resolve_alpha`], [`resolve_light`] and [`resolve_skins`], and
/// whatever [`build_floor3d`] reports (its refusals leave the working
/// archive untouched: the edit step rolls back).
fn add_3d_floor_run(
    session: &mut Session,
    args: &Add3DFloorParams,
) -> Result<Floor3DReport, CyberError> {
    let engine = require_capability(session, args.engine.as_deref(), Capability::ThreeDFloors)?;
    let name = common::resolve_map_name(session, args.map.as_deref())?;
    let current = common::current_map(session, name)?;
    require_udmf(&current, engine)?;
    let sectors = args.sectors.indices()?;
    check_indices(ElementKind::Sectors, sectors.iter(), &current)?;
    let kind = parse_kind(args.kind.as_deref())?;
    let flags = parse_flags(args.flags.as_deref())?;
    let alpha = resolve_alpha(kind, args.alpha)?;
    let light = resolve_light(&current, &sectors, args.light)?;
    let draw_inside = args
        .draw_inside
        .unwrap_or_else(|| kind.default_draw_inside());
    let (top_flat, bottom_flat, side) = resolve_skins(session, current.format, args)?;
    let spec = Floor3DSpec {
        sectors: &sectors,
        bottom: args.bottom,
        top: args.top,
        kind,
        top_flat: &top_flat,
        bottom_flat: &bottom_flat,
        side: &side,
        alpha,
        light,
        flags,
        draw_inside,
    };
    let label = format!("add 3d {} floor to sectors {}", kind.name(), join(&sectors));
    let (built, report) = session.edit_map(name, &label, |map| build_floor3d(map, &spec))?;
    Ok(Floor3DReport {
        engine,
        control_sector: built.control_sector,
        control_line: built.control_line,
        tag: built.tag,
        sectors: built.sectors,
        kind: kind.name(),
        top: args.top,
        bottom: args.bottom,
        openings: built.openings,
        warnings: built.warnings,
        next_steps: NEXT_STEPS,
        edit: edit_result_fragment(&report),
    })
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "rmcp's documented multi-group layout needs one #[tool_router] impl block per group"
)]
#[tool_router(router = floors3d_router, vis = "pub(crate)")]
impl Cyberdemon {
    /// Drops a 3D-floor slab into sectors in one undoable edit.
    #[tool(
        description = "[UZDoom] Drops a 3D-floor slab (a bridge, a platform, water) into sectors in one undoable edit: bottom and top are whole-unit heights, kind is solid, water or nonsolid, and the control sector that shapes the slab is drawn outside the map, so the room's own lines and things stay untouched. Flats and the side texture default to the theme; alpha, light, flags (no_shadow, fog, thin, additive, fade_walls, no_damage) and draw_inside tune the slab. Returns the control sector and line, the shared tag and each sector's openings."
    )]
    fn add_3d_floor(
        &self,
        Parameters(args): Parameters<Add3DFloorParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(
            self.state()
                .with_session(|session| add_3d_floor_run(session, &args)),
        )
    }
}
