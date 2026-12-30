//! Camera tools: [`Cyberdemon::add_camera_path`] (see the `cameras`
//! router on [`crate::server::Cyberdemon`]).
//!
//! `UZDoom` moves a camera, or any thing, along a chain of points linked
//! by thing ids: `InterpolationPoint` (9070) nodes carry their pitch,
//! their travel and hold times in eighths of a second and the two bytes
//! of the next node's tid, and a `MovingCamera` (9072) or `ActorMover`
//! (9074) carrier rides the chain from its first node. This tool takes
//! the points the client wants visited and does the encoding through the
//! pure [`crate::wad::map::features::camera`] core, as one undoable
//! [`crate::session::Session::edit_map`] step: fresh tids from the
//! lowest free run, the two curve-only points a smooth unlooped path
//! needs mirrored through the path's ends, and, when the client names
//! them, two plain lines dressed with `Thing_Activate` (130) and
//! `ChangeCamera` (237) as player-walk, once-only triggers.
//!
//! The tool is `[UZDoom]`: it routes through
//! [`require_capability`](crate::tools::engines::require_capability)
//! with the `udmf_fields` capability and
//! [`require_udmf`](crate::tools::engines::require_udmf), so it writes
//! `zdoom`-family `UDMF` blocks only.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData, tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map as JsonMap, Number, Value};

use crate::engine::{Capability, Engine};
use crate::error::CyberError;
use crate::named::parse_named;
use crate::server::Cyberdemon;
use crate::session::Session;
use crate::tools::engines::{require_capability, require_udmf};
use crate::tools::maps::{common, params::edit_result_fragment};
use crate::tools::reply;
use crate::wad::map::features::{
    CameraCarrier, CameraPoint, CameraSpec, PlacedPoint, build_camera_path,
};

#[cfg(test)]
mod tests;

/// The default height above the floor a path point stands at, in map
/// units.
const DEFAULT_POINT_HEIGHT: i32 = 56;
/// The default travel time of a path point, in eighths of a second
/// (2 seconds).
const DEFAULT_TRAVEL_EIGHTHS: u8 = 16;
/// The default hold time of a path point, in eighths of a second.
const DEFAULT_HOLD_EIGHTHS: u8 = 0;
/// The most whole seconds a time may carry before the `0..=31.875`
/// range refuses it (31.875 is the largest the byte encoding holds).
const MAX_WHOLE_SECONDS: u64 = 31;
/// The most fraction digits one time reads; more cannot move the
/// nearest-eighth rounding of the digit-scaled value.
const FRAC_DIGIT_CAP: usize = 15;
/// The decimal fractions of one eighth of a second, indexed by the
/// remainder past the whole seconds.
const EIGHTH_FRACTIONS: [&str; 8] = ["", ".125", ".25", ".375", ".5", ".625", ".75", ".875"];

/// Arguments for [`Cyberdemon::add_camera_path`].
#[derive(Debug, Deserialize, JsonSchema)]
struct AddCameraPathParams {
    /// The map to edit, e.g. `"MAP01"`. Defaults to the session's active
    /// map; with none active, the merged view's only map when it holds
    /// exactly one.
    #[serde(default)]
    map: Option<String>,
    /// The points the camera visits, 2 to 64 of them, in path order.
    points: Vec<CameraPointParam>,
    /// What rides the path: `"camera"` (the default) puts the viewer on
    /// a `MovingCamera`, `"mover"` moves an existing thing along the path.
    #[serde(default)]
    carrier: Option<String>,
    /// The tid of the thing a `"mover"` carrier moves; required for it,
    /// and a thing with that tid must already stand on the map.
    #[serde(default)]
    move_tid: Option<i32>,
    /// The tid of the thing a `"camera"` carrier looks at while it
    /// moves; a camera-only parameter.
    #[serde(default)]
    look_at_tid: Option<i32>,
    /// Whether the path curves smoothly through the points (the default)
    /// or walks straight lines between them.
    #[serde(default)]
    smooth: Option<bool>,
    /// Whether the last point links back to the first, looping the path.
    #[serde(default)]
    r#loop: Option<bool>,
    /// A plain linedef dressed to start the path (special 130,
    /// `Thing_Activate`, answering with the carrier's tid).
    #[serde(default)]
    start_line: Option<usize>,
    /// A plain linedef dressed to show the path (special 237,
    /// `ChangeCamera`, everybody watching and the view going back when
    /// the player moves).
    #[serde(default)]
    view_line: Option<usize>,
    /// The engine the call targets: `"uzdoom"` or the session's engine.
    /// An engine without the `udmf_fields` capability refuses with
    /// `conflict`.
    #[serde(default)]
    engine: Option<String>,
}

/// One point of [`AddCameraPathParams::points`].
#[derive(Clone, Debug, Deserialize, JsonSchema)]
struct CameraPointParam {
    /// `X` coordinate in map units.
    x: i32,
    /// `Y` coordinate in map units.
    y: i32,
    /// Height above the floor of the sector under the point, in map
    /// units (default 56); absolute when the point lies outside every
    /// sector, which the result warns about.
    #[serde(default)]
    z: Option<i32>,
    /// Facing in degrees; defaults to towards the next point (and, for
    /// the last point, along the last leg).
    #[serde(default)]
    angle: Option<i32>,
    /// Pitch in degrees, -89 to 89, positive looking down (default 0).
    #[serde(default)]
    pitch: Option<i32>,
    /// Time to get here from the previous point, in seconds (default 2,
    /// ignored on the first point); rounded to eighths of a second.
    #[serde(default)]
    travel_seconds: Option<f64>,
    /// Time to stay here, in seconds (default 0); rounded to eighths of
    /// a second.
    #[serde(default)]
    hold_seconds: Option<f64>,
}

/// Structured result of [`Cyberdemon::add_camera_path`], with the
/// standard edit fragment (`map`, `nodes_invalidated`, `copied_to_working`)
/// flattened in.
#[derive(Serialize)]
struct CameraReport {
    /// The engine the call ran against.
    engine: Engine,
    /// Every chain point placed, in chain order: for a smooth unlooped
    /// path the two added curve-only points come first and last.
    points: Vec<PlacedPoint>,
    /// Index in the map's things of the carrier.
    carrier_thing: usize,
    /// The carrier's tid, the tid the trigger lines answer with.
    carrier_tid: i32,
    /// The path's total time - every point's travel and hold - in
    /// seconds.
    total_seconds: Number,
    /// The build's warnings: points outside every sector, whose `z` is
    /// absolute rather than a height above the floor.
    warnings: Vec<String>,
    /// The next calls the map still needs, carrying the exact
    /// `edit_linedef` special and args while the trigger lines are
    /// undressed.
    next_steps: Vec<String>,
    /// The standard map-edit fragment.
    #[serde(flatten)]
    edit: JsonMap<String, Value>,
}

/// `add_camera_path`'s work: resolve the engine, the map and the `UDMF`
/// shape, fold the wire points into the pure spec, then run the whole
/// path as one undoable edit.
///
/// # Errors
///
/// [`require_capability`]'s refusal for an engine without the `udmf_fields`
/// capability, [`common::resolve_map_name`]'s and [`common::current_map`]'s
/// for an unknown map, [`require_udmf`]'s for a map that is not a
/// `Hexen`-family `UDMF` block, [`camera_spec`]'s for a malformed time or
/// carrier, and [`build_camera_path`]'s for the spec's refusals.
fn add_camera_path_run(
    session: &mut Session,
    args: &AddCameraPathParams,
) -> Result<CameraReport, CyberError> {
    let engine = require_capability(session, args.engine.as_deref(), Capability::UdmfFields)?;
    let name = common::resolve_map_name(session, args.map.as_deref())?;
    let map = common::current_map(session, name)?;
    require_udmf(&map, engine)?;
    let spec = camera_spec(args)?;
    let label = format!("add camera path {name}");
    let (build, report) =
        session.edit_map(name, &label, move |block| build_camera_path(block, &spec))?;
    Ok(CameraReport {
        engine,
        points: build.points,
        carrier_thing: build.carrier_thing,
        carrier_tid: build.carrier_tid,
        total_seconds: seconds_number(build.total_eighths),
        warnings: build.warnings,
        next_steps: next_steps(args, build.carrier_tid),
        edit: edit_result_fragment(&report),
    })
}

/// The wire parameters as the pure [`CameraSpec`]: every point with its
/// defaults filled and its times rounded to eighths, the carrier parsed
/// through the shared named-option parser.
///
/// # Errors
///
/// [`parse_named`]'s refusal for an unknown carrier, and the time
/// conversions' refusals for a time outside `0..=31.875` seconds.
fn camera_spec(args: &AddCameraPathParams) -> Result<CameraSpec, CyberError> {
    let points = args
        .points
        .iter()
        .map(point_spec)
        .collect::<Result<Vec<CameraPoint>, CyberError>>()?;
    let carrier = match args.carrier.as_deref() {
        Some(text) => parse_named("carrier", text)?,
        None => CameraCarrier::Camera,
    };
    Ok(CameraSpec {
        points,
        carrier,
        move_tid: args.move_tid,
        look_at_tid: args.look_at_tid,
        smooth: args.smooth.unwrap_or(true),
        loop_path: args.r#loop.unwrap_or(false),
        start_line: args.start_line,
        view_line: args.view_line,
    })
}

/// One wire point as the pure [`CameraPoint`]: its defaults filled in
/// and its two times converted.
///
/// # Errors
///
/// As [`time_eighths`].
fn point_spec(point: &CameraPointParam) -> Result<CameraPoint, CyberError> {
    Ok(CameraPoint {
        x: point.x,
        y: point.y,
        z: point.z.unwrap_or(DEFAULT_POINT_HEIGHT),
        angle: point.angle,
        pitch: point.pitch.unwrap_or(0_i32),
        travel: time_eighths(
            point.travel_seconds,
            DEFAULT_TRAVEL_EIGHTHS,
            "travel_seconds",
        )?,
        hold: time_eighths(point.hold_seconds, DEFAULT_HOLD_EIGHTHS, "hold_seconds")?,
    })
}

/// An optional wire time as eighths of a second: `default` when unset,
/// else the value's digits rounded to the nearest eighth.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] when the value is not a number of
/// seconds between 0 and 31.875.
fn time_eighths(given: Option<f64>, default: u8, field: &str) -> Result<u8, CyberError> {
    given.map_or(Ok(default), |seconds| {
        seconds_to_eighths(&seconds.to_string(), field)
    })
}

/// The eighths of a second a wire time's text names, rounded to nearest.
///
/// Digit-only arithmetic: the text splits into whole and fraction digits
/// (the fraction capped at [`FRAC_DIGIT_CAP`], more cannot move the
/// nearest-eighth rounding), the value must sit in `0..=31.875` seconds —
/// 255 eighths, the byte the encoding stores — and the eighths come out
/// as `whole * 8` plus the fraction's rounded contribution.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] when the text is not a decimal number
/// of seconds in that range.
fn seconds_to_eighths(text: &str, field: &str) -> Result<u8, CyberError> {
    let (whole_text, frac_text) = text.split_once('.').unwrap_or((text, ""));
    let Some(whole) = whole_seconds(whole_text) else {
        return Err(time_refusal(field, text));
    };
    let (frac_value, frac_scale) = fraction_seconds(frac_text);
    if whole > MAX_WHOLE_SECONDS || (whole == MAX_WHOLE_SECONDS && over_875(frac_value, frac_scale))
    {
        return Err(time_refusal(field, text));
    }
    let total = whole
        .saturating_mul(8_u64)
        .saturating_add(rounded_eighths(frac_value, frac_scale));
    u8::try_from(total).map_err(|_error| time_refusal(field, text))
}

/// The whole seconds a digit text names, `None` for any non-digit or a
/// value past `u64`. An empty text is zero.
fn whole_seconds(text: &str) -> Option<u64> {
    let mut value = 0_u64;
    for ch in text.chars() {
        if !ch.is_ascii_digit() {
            return None;
        }
        let digit = u64::from(ch.to_digit(10)?);
        value = value.checked_mul(10_u64)?.checked_add(digit)?;
    }
    Some(value)
}

/// The fraction digits as a value over `10^scale`, capped at
/// [`FRAC_DIGIT_CAP`] digits; an empty text is `(0, 0)`.
fn fraction_seconds(text: &str) -> (u64, usize) {
    let mut value = 0_u64;
    let mut scale = 0_usize;
    for ch in text.chars().take(FRAC_DIGIT_CAP) {
        let Some(digit) = ch.to_digit(10) else {
            break;
        };
        let scaled = u64::from(digit);
        value = value.saturating_mul(10_u64).saturating_add(scaled);
        scale = scale.saturating_add(1);
    }
    (value, scale)
}

/// Whether the fraction text sits over `0.875`, the `31.875` range's
/// ceiling on its last whole second: `8 * frac > 7 * 10^scale`.
fn over_875(frac_value: u64, scale: usize) -> bool {
    let Some(pow10) = pow10_of(scale) else {
        return false;
    };
    let Some(scaled) = frac_value.checked_mul(8_u64) else {
        return true;
    };
    let Some(limit) = pow10.checked_mul(7_u64) else {
        return false;
    };
    scaled > limit
}

/// `10^scale` as a `u64`, `None` past the range.
fn pow10_of(scale: usize) -> Option<u64> {
    let exponent = u32::try_from(scale).ok()?;
    10_u64.checked_pow(exponent)
}

/// The fraction's contribution to the eighths, rounded to nearest (halves
/// away from zero): `floor((16 * frac + 10^scale) / (2 * 10^scale))`.
fn rounded_eighths(frac_value: u64, scale: usize) -> u64 {
    let Some(pow10) = pow10_of(scale) else {
        return 0_u64;
    };
    let Some(numerator) = frac_value
        .checked_mul(16_u64)
        .and_then(|scaled| scaled.checked_add(pow10))
    else {
        return 0_u64;
    };
    let Some(denominator) = pow10.checked_mul(2_u64) else {
        return 0_u64;
    };
    numerator.checked_div(denominator).unwrap_or(0_u64)
}

/// The refusal for a time outside the range, naming the field and the
/// text.
fn time_refusal(field: &str, text: &str) -> CyberError {
    CyberError::invalid(&format!(
        "{field} {text:?} is out of range: pass a number of seconds between 0 and 31.875; \
         times round to eighths of a second"
    ))
}

/// The total time as a JSON number: whole seconds plus the exact eighth
/// fraction (`44` eighths answer `5.5`), built from digits alone.
fn seconds_number(eighths: u64) -> Number {
    let whole = eighths.checked_div(8_u64).unwrap_or(0_u64);
    let rest = usize::try_from(eighths.checked_rem(8_u64).unwrap_or(0_u64)).unwrap_or(0_usize);
    let fraction = EIGHTH_FRACTIONS.get(rest).copied().unwrap_or("");
    let text = format!("{whole}{fraction}");
    serde_json::from_str(&text).unwrap_or_else(|_| Number::from(0_i64))
}

/// The result's `next_steps`: the exact `edit_linedef` special and args
/// that start and show the path while a trigger line is undressed, or
/// the playtest note once both are dressed.
fn next_steps(args: &AddCameraPathParams, carrier_tid: i32) -> Vec<String> {
    let mut steps = Vec::new();
    if args.start_line.is_none() {
        steps.push(format!(
            "start it from a player-walk line: edit_linedef on that line with special 130 \
             (Thing_Activate) and args [{carrier_tid}, 0, 0, 0, 0]"
        ));
    }
    if args.view_line.is_none() {
        steps.push(format!(
            "show it from a second player-walk line: edit_linedef with special 237 \
             (ChangeCamera) and args [{carrier_tid}, 1, 1, 0, 0] - everybody watches and \
             the view goes back when the player moves"
        ));
    }
    if steps.is_empty() {
        steps.push(
            "the cutscene is wired: walk its two trigger lines in a playtest, or render_view \
             from a player start to look"
                .to_owned(),
        );
    }
    steps
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "rmcp's documented multi-group layout needs one #[tool_router] impl block per group"
)]
#[tool_router(router = cameras_router, vis = "pub(crate)")]
impl Cyberdemon {
    /// Builds a cutscene camera path in one undoable edit.
    #[tool(
        description = "[UZDoom] Builds a cutscene camera path in one undoable edit - 2 to 64 points (height above the floor, optional facing, pitch, times in seconds rounded to eighths) linked by fresh tids into the engine's interpolation-point chain. carrier camera rides as a MovingCamera; carrier mover moves an existing thing (move_tid). smooth true (default) curves through the points, false walks straight lines; loop true links the last point back to the first. start_line and view_line dress two plain lines to start and show it; without them next_steps carries the exact edit_linedef call."
    )]
    fn add_camera_path(
        &self,
        Parameters(args): Parameters<AddCameraPathParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(
            self.state()
                .with_session(|session| add_camera_path_run(session, &args)),
        )
    }
}
