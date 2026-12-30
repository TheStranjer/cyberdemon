//! Pure camera-path core: the interpolation-point chain, the carrier and
//! the trigger lines of a `UZDoom` cutscene camera.
//!
//! [`build_camera_path`] takes a [`CameraSpec`] — the points the client
//! asks to visit, the carrier that rides them, and the two linedefs that
//! may be dressed to start and show the cutscene — and places the whole
//! path as one set of [`Thing`] rows and line edits, in the encoding
//! `UZDoom`'s `movingcamera.zs` reads:
//!
//! - every chain point becomes thing [`INTERPOLATION_POINT`] (9070), its
//!   `args` carrying the point's pitch byte, its travel and hold times in
//!   eighths of a second and the low and high bytes of the next point's
//!   tid;
//! - the carrier becomes thing [`MOVING_CAMERA`] (9072) or
//!   [`ACTOR_MOVER`] (9074), its `args` pointing at the chain's first
//!   point and, for the mover, at the thing to move;
//! - a smooth path without a loop gains one curve-only point before the
//!   start and one after the end, mirrored through the client's first and
//!   last point;
//! - [`CameraSpec::start_line`] and [`CameraSpec::view_line`], when named,
//!   are dressed with [`THING_ACTIVATE`] (130) and [`CHANGE_CAMERA`] (237)
//!   as player-walk, once-only triggers answering with the carrier's tid.
//!
//! Like the rest of [`crate::wad`] this is pure model arithmetic and
//! table lookup: no sessions, no archives, no `MCP`.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use serde::Serialize;

use crate::error::CyberError;
use crate::fixed::atan2;
use crate::named::Named;
use crate::wad::map::flags::{ACTIVATION_MASK, REPEAT_SPECIAL, THING_SKILL_BITS};
use crate::wad::map::geometry::SectorIndex;
use crate::wad::map::model::{Map, Thing};
use crate::wad::map::query::{ElementKind, check_index};

/// The thing number of an `InterpolationPoint`: one node of a camera
/// path (`UZDoom`'s `movingcamera.zs`).
pub const INTERPOLATION_POINT: i32 = 9070;
/// The thing number of a `MovingCamera`: a carrier that puts the viewer
/// on the path.
pub const MOVING_CAMERA: i32 = 9072;
/// The thing number of an `ActorMover`: a carrier that moves a named
/// thing along the path.
pub const ACTOR_MOVER: i32 = 9074;
/// The line special `Thing_Activate`: activates the thing with the tid
/// in `args[0]`.
pub const THING_ACTIVATE: i32 = 130;
/// The line special `ChangeCamera`: puts the viewer behind the camera
/// with the tid in `args[0]`.
pub const CHANGE_CAMERA: i32 = 237;
/// The fewest points a path may carry.
pub const MIN_POINTS: usize = 2;
/// The most points a path may carry.
pub const MAX_POINTS: usize = 64;
/// The steepest pitch a point may carry, in degrees.
pub const MAX_PITCH: i32 = 89;
/// The shallowest pitch a point may carry, in degrees (negative looking
/// up; the encoding stores it as `256 + pitch`).
const MIN_PITCH: i32 = -89_i32;
/// The largest tid the engine's two-byte tid encoding can name.
pub const MAX_TID: i32 = 0xFFFF;
/// Degrees in a full turn; facings normalise into `0..=359`.
const DEGREES: i32 = 360;
/// The `args[2]` bit walking the path as straight lines.
const STRAIGHT_BIT: u32 = 1;
/// The `args[2]` bit turning the carrier to the points' angles.
const ANGLE_BIT: u32 = 2;
/// The `args[2]` bit using the points' pitches.
const PITCH_BIT: u32 = 4;
/// The `args[2]` bit making a moved thing non-solid while it moves.
const NONSOLID_BIT: u32 = 128;
/// The `ChangeCamera` `args[1]` value: everybody watches.
const VIEW_EVERYBODY: i32 = 1;
/// The `ChangeCamera` `args[2]` value: the view goes back when the
/// player moves.
const VIEW_REVERT_ON_MOVE: i32 = 1;

/// One point of the path as the tool layer resolved it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameraPoint {
    /// `X` coordinate in map units.
    pub x: i32,
    /// `Y` coordinate in map units.
    pub y: i32,
    /// Height above the floor of the sector under the point, in map
    /// units; absolute when the point lies outside every sector.
    pub z: i32,
    /// The facing the point asks for, `None` facing the next point.
    pub angle: Option<i32>,
    /// The pitch the point asks for, `-89..=89`, positive looking down.
    pub pitch: i32,
    /// Time to get here from the previous point, in eighths of a second.
    pub travel: u8,
    /// Time to stay here, in eighths of a second.
    pub hold: u8,
}

/// What rides the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraCarrier {
    /// A `MovingCamera`: the viewer rides the path.
    Camera,
    /// An `ActorMover`: an existing thing rides the path.
    Mover,
}

impl Named for CameraCarrier {
    /// Both carriers, camera first.
    const ALL: &'static [Self] = &[Self::Camera, Self::Mover];

    /// The wire name.
    #[inline]
    fn name(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Mover => "mover",
        }
    }
}

/// Everything one camera path needs, as the tool layer resolved it.
#[derive(Clone, Debug)]
pub struct CameraSpec {
    /// The points the client asks to visit, `MIN_POINTS..=MAX_POINTS`.
    pub points: Vec<CameraPoint>,
    /// What rides the path.
    pub carrier: CameraCarrier,
    /// The tid of the thing a [`CameraCarrier::Mover`] moves; required
    /// for it and forbidden for the camera.
    pub move_tid: Option<i32>,
    /// The tid of the thing a [`CameraCarrier::Camera`] looks at while
    /// it moves; forbidden for the mover.
    pub look_at_tid: Option<i32>,
    /// Whether the path curves smoothly through the points (a spline
    /// needing the two extra end points) or walks straight lines.
    pub smooth: bool,
    /// Whether the last point links back to the first, looping the path.
    pub loop_path: bool,
    /// The plain linedef dressed to start the path, `None` to leave it
    /// to the caller.
    pub start_line: Option<usize>,
    /// The plain linedef dressed to show the path, `None` to leave it
    /// to the caller.
    pub view_line: Option<usize>,
}

/// One placed chain point as the report carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PlacedPoint {
    /// Index in [`Map::things`] of the point's thing.
    pub thing: usize,
    /// The point's fresh tid.
    pub tid: i32,
}

/// What one [`build_camera_path`] call did.
#[derive(Clone, Debug)]
pub struct CameraBuild {
    /// Every chain point placed, in chain order: for a smooth unlooped
    /// path the two added curve points come first and last.
    pub points: Vec<PlacedPoint>,
    /// Index in [`Map::things`] of the carrier thing.
    pub carrier_thing: usize,
    /// The carrier's fresh tid.
    pub carrier_tid: i32,
    /// The path's total time — every chain point's travel and hold — in
    /// eighths of a second.
    pub total_eighths: u64,
    /// The warnings the build gathered.
    pub warnings: Vec<String>,
}

/// One point of the built chain: a client point or an added curve point,
/// with its facing resolved once the chain stands.
#[derive(Clone, Copy, Debug, Default)]
struct ChainPoint {
    /// `X` coordinate in map units.
    x: i32,
    /// `Y` coordinate in map units.
    y: i32,
    /// Height above the floor (absolute outside every sector).
    z: i32,
    /// The requested facing, `None` towards the next point.
    angle: Option<i32>,
    /// Pitch in degrees, positive looking down.
    pitch: i32,
    /// Travel time in eighths of a second.
    travel: u8,
    /// Hold time in eighths of a second.
    hold: u8,
}

/// The fully planned path: the chain with resolved facings, its tids and
/// the carrier's.
struct PathPlan {
    /// The chain points, in chain order.
    chain: Vec<ChainPoint>,
    /// One fresh tid per chain point, in chain order.
    tids: Vec<i32>,
    /// The carrier's fresh tid, the run's last.
    carrier_tid: i32,
    /// The index of the client's first point within the chain.
    start: usize,
    /// Whether the last point links back to the first.
    loop_path: bool,
}

/// Build a working camera path as one map edit.
///
/// Places every chain point as an [`INTERPOLATION_POINT`] thing, the
/// carrier as a [`MOVING_CAMERA`] or [`ACTOR_MOVER`] thing answering with
/// the chain's first tid, and dresses [`CameraSpec::start_line`] and
/// [`CameraSpec::view_line`] with [`THING_ACTIVATE`] and
/// [`CHANGE_CAMERA`] as player-walk, once-only triggers. A smooth
/// unlooped path gains its two curve-only points mirrored through the
/// client's first and last point; every point the map holds no sector
/// under warns that its `z` is absolute.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] for a point count outside
/// [`MIN_POINTS`]..=[`MAX_POINTS`], a pitch outside `-89..=89`, a carrier
/// whose parameters do not match it, a trigger line index past the block,
/// or a mirrored curve point leaving the coordinate range;
/// [`CyberError::NotFound`] for a `move_tid` no thing carries;
/// [`CyberError::Conflict`] for a trigger line that already carries a
/// special or where both parameters name the same line. Every check runs
/// before the first thing is placed, so a refusal writes nothing.
#[inline]
pub fn build_camera_path(map: &mut Map, spec: &CameraSpec) -> Result<CameraBuild, CyberError> {
    check_spec(spec)?;
    check_lines(map, spec)?;
    check_move_tid(map, spec)?;
    let plan = plan_path(map, spec)?;
    let geometry = SectorIndex::new(map);
    let mut warnings = Vec::new();
    let points = place_points(map, &plan, &geometry, &mut warnings);
    let carrier_thing = place_carrier(map, &plan, spec);
    dress_lines(map, spec, plan.carrier_tid);
    Ok(CameraBuild {
        points,
        carrier_thing,
        carrier_tid: plan.carrier_tid,
        total_eighths: total_eighths(&plan.chain),
        warnings,
    })
}

/// The spec's shape checks: the point count, every pitch and the
/// carrier's parameter pairing.
fn check_spec(spec: &CameraSpec) -> Result<(), CyberError> {
    check_point_count(spec)?;
    check_pitches(spec)?;
    check_carrier_params(spec)
}

/// Refuses a point count outside [`MIN_POINTS`]..=[`MAX_POINTS`].
fn check_point_count(spec: &CameraSpec) -> Result<(), CyberError> {
    let count = spec.points.len();
    if (MIN_POINTS..=MAX_POINTS).contains(&count) {
        return Ok(());
    }
    Err(CyberError::invalid(&format!(
        "points holds {count}: pass between {MIN_POINTS} and {MAX_POINTS} points"
    )))
}

/// Refuses a pitch outside `-89..=89`, naming its point.
fn check_pitches(spec: &CameraSpec) -> Result<(), CyberError> {
    for (index, point) in spec.points.iter().enumerate() {
        if !(MIN_PITCH..=MAX_PITCH).contains(&point.pitch) {
            return Err(CyberError::invalid(&format!(
                "points[{index}].pitch {} is out of range: pass -89..=89 degrees",
                point.pitch
            )));
        }
    }
    Ok(())
}

/// The carrier's parameters: the mover needs its `move_tid` and carries
/// no `look_at_tid`; the camera carries no `move_tid`.
fn check_carrier_params(spec: &CameraSpec) -> Result<(), CyberError> {
    if spec.carrier == CameraCarrier::Mover {
        return check_mover_params(spec);
    }
    if spec.move_tid.is_some() {
        return Err(CyberError::invalid(
            "move_tid belongs to the mover carrier: the camera carrier has none",
        ));
    }
    Ok(())
}

/// The mover carrier's own checks: `move_tid` present, positive and
/// paired with no `look_at_tid`.
fn check_mover_params(spec: &CameraSpec) -> Result<(), CyberError> {
    let Some(tid) = spec.move_tid else {
        return Err(CyberError::invalid(
            "the mover carrier needs move_tid: the tid of the thing to move",
        ));
    };
    if tid <= 0_i32 {
        return Err(CyberError::invalid(&format!(
            "move_tid {tid} is no tid: tids count from 1"
        )));
    }
    if spec.look_at_tid.is_some() {
        return Err(CyberError::invalid(
            "look_at_tid belongs to the camera carrier: the mover carrier has none",
        ));
    }
    Ok(())
}

/// The two trigger lines: distinct, in range, and plain — a line already
/// carrying a special keeps it and the call refuses.
fn check_lines(map: &Map, spec: &CameraSpec) -> Result<(), CyberError> {
    if spec.start_line == spec.view_line && spec.start_line.is_some() {
        return Err(CyberError::Conflict(
            "start_line and view_line name the same linedef: a line carries one special, so \
             starting and showing the cutscene need two plain lines"
                .to_owned(),
        ));
    }
    for (field, index) in [
        ("start_line", spec.start_line),
        ("view_line", spec.view_line),
    ] {
        if let Some(line) = index {
            check_index(ElementKind::Linedefs, line, map.linedefs.len())?;
            check_plain_line(map, line, field)?;
        }
    }
    Ok(())
}

/// Refuses a trigger line that already carries a special.
fn check_plain_line(map: &Map, line: usize, field: &str) -> Result<(), CyberError> {
    let Some(def) = map.linedefs.get(line) else {
        return Ok(());
    };
    if def.special == 0_i32 {
        return Ok(());
    }
    Err(CyberError::Conflict(format!(
        "{field} names linedef {line}, which already carries special {}; a line has one \
         special: pick a plain line or clear it first with edit_linedef",
        def.special
    )))
}

/// The mover's thing must exist: a thing with `move_tid` stands on the
/// map before the path is built.
fn check_move_tid(map: &Map, spec: &CameraSpec) -> Result<(), CyberError> {
    let Some(tid) = spec.move_tid else {
        return Ok(());
    };
    if map.things.iter().any(|spawn| spawn.tid == tid) {
        return Ok(());
    }
    Err(CyberError::NotFound(format!(
        "no thing with tid {tid} stands on the map: the mover carrier moves a thing that \
         must exist"
    ))
    .with_hint(
        "add_thing (which takes a tid) places one, or pass the tid of a thing that \
                already exists",
    ))
}

/// Plan the whole path: the chain with its curve points and resolved
/// facings, the fresh tid run and the carrier's tid.
fn plan_path(map: &Map, spec: &CameraSpec) -> Result<PathPlan, CyberError> {
    let seeds = plan_chain(spec)?;
    let facings = resolve_facing(&seeds);
    let chain = zip_facings(seeds, facings);
    let base = lowest_free_tid(map, chain.len().saturating_add(1))?;
    let tids = tid_run(base, chain.len());
    let carrier_tid = base.saturating_add(i32::try_from(chain.len()).unwrap_or(0_i32));
    let start = usize::from(spec.smooth && !spec.loop_path);
    Ok(PathPlan {
        chain,
        tids,
        carrier_tid,
        start,
        loop_path: spec.loop_path,
    })
}

/// The client's points as chain seeds, grown with the two curve-only
/// points a smooth unlooped path mirrors through its first and last
/// point.
fn plan_chain(spec: &CameraSpec) -> Result<Vec<ChainPoint>, CyberError> {
    let mut chain: Vec<ChainPoint> = spec.points.iter().map(chain_seed_of).collect();
    if spec.smooth && !spec.loop_path {
        add_curve_points(&mut chain)?;
    }
    Ok(chain)
}

/// One client point as a chain seed: its own fields, verbatim.
const fn chain_seed_of(point: &CameraPoint) -> ChainPoint {
    ChainPoint {
        x: point.x,
        y: point.y,
        z: point.z,
        angle: point.angle,
        pitch: point.pitch,
        travel: point.travel,
        hold: point.hold,
    }
}

/// Grow a smooth unlooped chain with its two curve-only points: one
/// mirrored through the client's first point before the start, one
/// mirrored through its last point after the end. The engine reads the
/// point before the start as the first segment's tangent anchor and the
/// point after the end as the last segment's; the camera visits neither.
fn add_curve_points(chain: &mut Vec<ChainPoint>) -> Result<(), CyberError> {
    let mirrored_before = chain
        .first()
        .and_then(|first| chain.get(1).map(|second| mirror_point(first, second)))
        .transpose()?;
    let Some(before) = mirrored_before else {
        return Ok(());
    };
    chain.insert(0, before);
    let tail_index = chain.len().saturating_sub(2);
    let mirrored_after = chain
        .last()
        .and_then(|last| {
            chain
                .get(tail_index)
                .map(|previous| mirror_point(last, previous))
        })
        .transpose()?;
    let Some(after) = mirrored_after else {
        return Ok(());
    };
    chain.push(after);
    Ok(())
}

/// Mirror `moved` through `anchor`: the point on the far side of the
/// anchor at the same distance, the curve engine's tangent builder. The
/// mirror point asks for no facing, pitch or time of its own — it exists
/// for the curve alone.
fn mirror_point(anchor: &ChainPoint, moved: &ChainPoint) -> Result<ChainPoint, CyberError> {
    let mirrored_x = mirror_axis(i64::from(anchor.x), i64::from(moved.x))?;
    let mirrored_y = mirror_axis(i64::from(anchor.y), i64::from(moved.y))?;
    let mirrored_z = mirror_axis(i64::from(anchor.z), i64::from(moved.z))?;
    Ok(ChainPoint {
        x: mirrored_x,
        y: mirrored_y,
        z: mirrored_z,
        angle: None,
        pitch: 0_i32,
        travel: 0_u8,
        hold: 0_u8,
    })
}

/// `2 * anchor - moved` on one axis, refused when it leaves the `i32`
/// coordinate range.
fn mirror_axis(anchor: i64, moved: i64) -> Result<i32, CyberError> {
    let Some(doubled) = anchor.checked_mul(2_i64) else {
        return Err(coordinate_overflow());
    };
    let Some(mirrored) = doubled.checked_sub(moved) else {
        return Err(coordinate_overflow());
    };
    i32::try_from(mirrored).map_err(|_error| coordinate_overflow())
}

/// The refusal for a curve point whose mirror leaves the coordinates.
fn coordinate_overflow() -> CyberError {
    CyberError::invalid(
        "a curve point mirrored through a path end leaves the coordinate range: keep the \
         path's coordinates within the i32 map-unit range",
    )
}

/// The facing every chain point carries: the requested one normalised
/// into `0..=359`, or the direction towards the next point — or, for the
/// chain's last point, along the last leg.
fn resolve_facing(chain: &[ChainPoint]) -> Vec<i32> {
    chain
        .iter()
        .enumerate()
        .map(|(index, point)| facing_of(chain, index, point))
        .collect()
}

/// One chain point's resolved facing.
fn facing_of(chain: &[ChainPoint], index: usize, point: &ChainPoint) -> i32 {
    if let Some(given) = point.angle {
        return given.rem_euclid(DEGREES);
    }
    let next = index.checked_add(1).and_then(|after| chain.get(after));
    next.map_or_else(
        || {
            chain
                .get(index.saturating_sub(1))
                .map_or(0_i32, |before| direction(before, point))
        },
        |after| direction(point, after),
    )
}

/// The direction from `from` to `to` in whole degrees, `0..=359`.
fn direction(from: &ChainPoint, to: &ChainPoint) -> i32 {
    let dx = i64::from(to.x).saturating_sub(i64::from(from.x));
    let dy = i64::from(to.y).saturating_sub(i64::from(from.y));
    i32::try_from(atan2(dy, dx).to_degrees()).unwrap_or_default()
}

/// Fold the resolved facings into the chain's points.
fn zip_facings(seeds: Vec<ChainPoint>, facings: Vec<i32>) -> Vec<ChainPoint> {
    seeds
        .into_iter()
        .zip(facings)
        .map(|(mut seed, angle)| {
            seed.angle = Some(angle);
            seed
        })
        .collect()
}

/// The lowest tid a run of `count` consecutive fresh tids can start at:
/// the first value from 1 up whose whole run every map thing leaves
/// free. The engine reads tids as two bytes, so the run must sit below
/// [`MAX_TID`].
fn lowest_free_tid(map: &Map, count: usize) -> Result<i32, CyberError> {
    let used: BTreeSet<i32> = map
        .things
        .iter()
        .filter_map(|spawn| (spawn.tid != 0_i32).then_some(spawn.tid))
        .collect();
    let mut candidate = 1_i32;
    while candidate <= MAX_TID {
        if run_is_free(&used, candidate, count) {
            return Ok(candidate);
        }
        let Some(next) = candidate.checked_add(1) else {
            break;
        };
        candidate = next;
    }
    Err(CyberError::invalid(&format!(
        "the map's tids leave no free run of {count} below tid {MAX_TID}: remove or renumber \
         the tid'd things before adding a path"
    )))
}

/// Whether `start..start+count` holds no tid the map uses.
fn run_is_free(used: &BTreeSet<i32>, start: i32, count: usize) -> bool {
    let mut probe = start;
    for _ in 0..count {
        if used.contains(&probe) {
            return false;
        }
        let Some(next) = probe.checked_add(1) else {
            return false;
        };
        probe = next;
    }
    true
}

/// The consecutive run `base..base+count` of tids.
fn tid_run(base: i32, count: usize) -> Vec<i32> {
    let step = i32::try_from(count).unwrap_or(0_i32);
    (0..step)
        .map(|offset| base.saturating_add(offset))
        .collect()
}

/// Place every chain point as an interpolation-point thing, gathering
/// the absolute-height warnings of the points outside every sector.
fn place_points(
    map: &mut Map,
    plan: &PathPlan,
    geometry: &SectorIndex,
    warnings: &mut Vec<String>,
) -> Vec<PlacedPoint> {
    let mut placed = Vec::with_capacity(plan.chain.len());
    for (index, (point, &tid)) in plan.chain.iter().zip(&plan.tids).enumerate() {
        warn_absolute_height(geometry, point, index, warnings);
        let next = next_tid(plan, index);
        let thing_index = push_point(map, point, tid, next);
        placed.push(PlacedPoint {
            thing: thing_index,
            tid,
        });
    }
    placed
}

/// The tid the chain point `index` links to: the next point's, the
/// first's for a looping path's last point, or `0` on a plain path's end.
fn next_tid(plan: &PathPlan, index: usize) -> i32 {
    let last = plan.tids.len().saturating_sub(1);
    if index < last {
        return plan
            .tids
            .get(index.saturating_add(1))
            .copied()
            .unwrap_or(0_i32);
    }
    if plan.loop_path {
        return plan.tids.first().copied().unwrap_or(0_i32);
    }
    0_i32
}

/// Append one interpolation-point thing and answer its index.
fn push_point(map: &mut Map, point: &ChainPoint, tid: i32, next: i32) -> usize {
    let (next_lo, next_hi) = tid_bytes(next);
    map.things.push(Thing {
        tid,
        x: point.x,
        y: point.y,
        z: point.z,
        angle: point.angle.unwrap_or_default(),
        kind: INTERPOLATION_POINT,
        flags: THING_SKILL_BITS,
        special: 0,
        args: [
            i32::from(pitch_byte(point.pitch)),
            i32::from(point.travel),
            i32::from(point.hold),
            i32::from(next_lo),
            i32::from(next_hi),
        ],
        ..Default::default()
    });
    map.things.len().saturating_sub(1)
}

/// Place the carrier thing at the client's first point and answer its
/// index.
fn place_carrier(map: &mut Map, plan: &PathPlan, spec: &CameraSpec) -> usize {
    let start = plan.chain.get(plan.start).copied().unwrap_or_default();
    let (first_lo, first_hi) = plan
        .tids
        .first()
        .map_or((0_u8, 0_u8), |&tid| tid_bytes(tid));
    let (kind, fourth) = match spec.carrier {
        CameraCarrier::Camera => (MOVING_CAMERA, spec.look_at_tid.unwrap_or(0_i32)),
        CameraCarrier::Mover => (ACTOR_MOVER, spec.move_tid.unwrap_or(0_i32)),
    };
    map.things.push(Thing {
        tid: plan.carrier_tid,
        x: start.x,
        y: start.y,
        z: start.z,
        angle: start.angle.unwrap_or_default(),
        kind,
        flags: THING_SKILL_BITS,
        special: 0,
        args: [
            i32::from(first_lo),
            i32::from(first_hi),
            carrier_flags(spec),
            fourth,
            0_i32,
        ],
        ..Default::default()
    });
    map.things.len().saturating_sub(1)
}

/// The carrier's `args[2]` bits: the points' angles and pitches drive the
/// carrier, a straight path walks the linear bit, and a mover's thing goes
/// non-solid while it moves.
fn carrier_flags(spec: &CameraSpec) -> i32 {
    let mut bits = ANGLE_BIT | PITCH_BIT;
    if !spec.smooth {
        bits |= STRAIGHT_BIT;
    }
    if spec.carrier == CameraCarrier::Mover {
        bits |= NONSOLID_BIT;
    }
    i32::try_from(bits).unwrap_or(0_i32)
}

/// Dress the start and view lines with the carrier's activate and camera
/// specials, both player-walk and once only.
fn dress_lines(map: &mut Map, spec: &CameraSpec, carrier_tid: i32) {
    if let Some(line) = spec.start_line {
        dress_line(
            map,
            line,
            THING_ACTIVATE,
            [carrier_tid, 0_i32, 0_i32, 0_i32, 0_i32],
        );
    }
    if let Some(line) = spec.view_line {
        dress_line(
            map,
            line,
            CHANGE_CAMERA,
            [
                carrier_tid,
                VIEW_EVERYBODY,
                VIEW_REVERT_ON_MOVE,
                0_i32,
                0_i32,
            ],
        );
    }
}

/// Write one trigger line's special, args and once-only player-walk
/// activation, leaving every other flag alone.
fn dress_line(map: &mut Map, line: usize, special: i32, args: [i32; 5]) {
    if let Some(def) = map.linedefs.get_mut(line) {
        def.special = special;
        def.args = args;
        def.flags = (def.flags & !ACTIVATION_MASK) & !REPEAT_SPECIAL;
    }
}

/// The pitch byte the encoding stores: a negative pitch as `256 + pitch`
/// (the engine sign-extends the byte back), a positive one — looking
/// down — as itself.
#[must_use]
fn pitch_byte(pitch: i32) -> u8 {
    let stored = if pitch < 0_i32 {
        pitch.checked_add(256_i32).unwrap_or(0_i32)
    } else {
        pitch
    };
    u8::try_from(stored).unwrap_or(0_u8)
}

/// The low and high bytes of `tid` as the encoding stores them.
#[must_use]
fn tid_bytes(tid: i32) -> (u8, u8) {
    let value = u16::try_from(tid).unwrap_or(0_u16);
    let low = u8::try_from(value & 0x00FF_u16).unwrap_or(0_u8);
    let high = u8::try_from(value.wrapping_shr(8_u32)).unwrap_or(0_u8);
    (low, high)
}

/// Warn when a chain point lies outside every sector, where the engine
/// reads its `z` as an absolute height instead of a height above the
/// floor.
fn warn_absolute_height(
    geometry: &SectorIndex,
    point: &ChainPoint,
    index: usize,
    warnings: &mut Vec<String>,
) {
    let inside = geometry
        .point_in_sector(i64::from(point.x), i64::from(point.y))
        .is_some();
    if inside {
        return;
    }
    warnings.push(format!(
        "point {index} at ({}, {}) lies outside every sector, so its z {} is absolute \
         rather than a height above the floor",
        point.x, point.y, point.z
    ));
}

/// The path's total time: every chain point's travel and hold.
fn total_eighths(chain: &[ChainPoint]) -> u64 {
    chain.iter().fold(0_u64, |total, point| {
        total
            .saturating_add(u64::from(point.travel))
            .saturating_add(u64::from(point.hold))
    })
}

#[cfg(test)]
mod tests;
