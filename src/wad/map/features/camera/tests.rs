//! The camera-path core's unit tests: the byte encodings, the curve
//! points a smooth path grows, the loop links, the tid run and the whole
//! build over the shared two-room map, plus every refusal.

use super::{
    ACTOR_MOVER, CHANGE_CAMERA, CameraBuild, CameraCarrier, CameraPoint, CameraSpec,
    INTERPOLATION_POINT, MOVING_CAMERA, PlacedPoint, THING_ACTIVATE, build_camera_path, pitch_byte,
    tid_bytes,
};
use crate::error::CyberError;
use crate::wad::map::common::fixtures::two_room_map;
use crate::wad::map::flags::{REPEAT_SPECIAL, THING_SKILL_BITS};
use crate::wad::map::model::{Map, Thing};

/// A path point at `x`/`y`: height 56, facing the next point, level,
/// travelling in 2 seconds (16 eighths) with no hold.
fn point(x: i32, y: i32) -> CameraPoint {
    CameraPoint {
        x,
        y,
        z: 56_i32,
        angle: None,
        pitch: 0_i32,
        travel: 16_u8,
        hold: 0_u8,
    }
}

/// A camera spec over the given points: the camera carrier, a smooth
/// unlooped path, no trigger lines.
fn spec(points: Vec<CameraPoint>) -> CameraSpec {
    CameraSpec {
        points,
        carrier: CameraCarrier::Camera,
        move_tid: None,
        look_at_tid: None,
        smooth: true,
        loop_path: false,
        start_line: None,
        view_line: None,
    }
}

/// The three-point path the whole-build tests run: a bend across the
/// hall, every point strictly inside sector 0 and its mirrors inside
/// the map too.
fn three_points() -> Vec<CameraPoint> {
    vec![
        point(96_i32, 128_i32),
        point(160_i32, 64_i32),
        point(224_i32, 128_i32),
    ]
}

/// The thing a placed point reports.
fn placed_thing(map: &Map, placed: PlacedPoint) -> &Thing {
    map.things
        .get(placed.thing)
        .expect("a placed point names its thing")
}

/// The error code of a refusal.
fn code(error: &CyberError) -> &str {
    error.code()
}

/// Builds `spec` over `map`, requiring success, and returns the build.
fn built(map: &mut Map, spec: &CameraSpec) -> CameraBuild {
    build_camera_path(map, spec).expect("the build succeeds")
}

#[test]
fn the_pitch_byte_encodes_negative_and_positive_pitches() {
    assert_eq!(pitch_byte(-30_i32), 226_u8, "negative: 256 + pitch");
    assert_eq!(
        pitch_byte(30_i32),
        30_u8,
        "positive looks down and stores itself"
    );
    assert_eq!(pitch_byte(0_i32), 0_u8, "level stores zero");
    assert_eq!(pitch_byte(-89_i32), 167_u8, "the steepest up");
    assert_eq!(pitch_byte(89_i32), 89_u8, "the steepest down");
}

#[test]
fn the_tid_bytes_split_a_tid_over_255_into_two() {
    assert_eq!(tid_bytes(0_i32), (0_u8, 0_u8), "no tid");
    assert_eq!(tid_bytes(5_i32), (5_u8, 0_u8), "the low byte alone");
    assert_eq!(
        tid_bytes(255_i32),
        (255_u8, 0_u8),
        "the low byte at its top"
    );
    assert_eq!(tid_bytes(256_i32), (0_u8, 1_u8), "the high byte takes over");
    assert_eq!(tid_bytes(300_i32), (44_u8, 1_u8), "300 = 1 * 256 + 44");
    assert_eq!(tid_bytes(0xFFFF_i32), (255_u8, 255_u8), "the two-byte top");
}

#[test]
fn a_smooth_unlooped_path_gains_two_curve_points_mirrored_through_its_ends() {
    let mut map = two_room_map();
    let wanted = vec![
        CameraPoint {
            z: 56_i32,
            ..point(96_i32, 128_i32)
        },
        CameraPoint {
            z: 24_i32,
            ..point(160_i32, 64_i32)
        },
        CameraPoint {
            z: 88_i32,
            ..point(224_i32, 128_i32)
        },
    ];
    let build = built(&mut map, &spec(wanted));
    assert_eq!(
        build.points.len(),
        5_usize,
        "three client points plus two curve points"
    );
    let before = placed_thing(&map, build.points.first().copied().expect("the first row"));
    assert_eq!(
        (before.x, before.y, before.z),
        (32_i32, 192_i32, 88_i32),
        "the point before the start mirrors the second through the first"
    );
    let after = placed_thing(&map, build.points.last().copied().expect("the last row"));
    assert_eq!(
        (after.x, after.y, after.z),
        (288_i32, 192_i32, 152_i32),
        "the point after the end mirrors the second-to-last through the last"
    );
    assert_eq!(
        after.angle, 45_i32,
        "the curve points face along the last leg"
    );
}

#[test]
fn a_straight_path_keeps_exactly_its_points_and_links_nothing() {
    let mut map = two_room_map();
    let mut straight = spec(three_points());
    straight.smooth = false;
    let build = built(&mut map, &straight);
    assert_eq!(
        build.points.len(),
        3_usize,
        "a straight path needs no curve points"
    );
    let last = placed_thing(&map, build.points.last().copied().expect("the last row"));
    assert_eq!(
        last.args[3..],
        [0_i32, 0_i32],
        "the last point links to nothing"
    );
}

#[test]
fn a_loop_links_the_last_point_back_to_the_first() {
    let mut map = two_room_map();
    let mut looping = spec(three_points());
    looping.loop_path = true;
    let build = built(&mut map, &looping);
    assert_eq!(build.points.len(), 3_usize, "a loop needs no curve points");
    let first_tid = build.points.first().expect("the first row").tid;
    let last = placed_thing(&map, build.points.last().copied().expect("the last row"));
    let (want_lo, want_hi) = tid_bytes(first_tid);
    assert_eq!(
        [last.args[3], last.args[4]],
        [i32::from(want_lo), i32::from(want_hi)],
        "the last point's next bytes name the first point's tid"
    );
    let first = placed_thing(&map, build.points.first().copied().expect("the first row"));
    let second_tid = build.points.get(1).expect("the second row").tid;
    let (next_lo, next_hi) = tid_bytes(second_tid);
    assert_eq!(
        [first.args[3], first.args[4]],
        [i32::from(next_lo), i32::from(next_hi)],
        "the points in between link to their successors"
    );
    let carrier = map
        .things
        .get(build.carrier_thing)
        .expect("the carrier thing");
    assert_eq!(
        [carrier.args[0], carrier.args[1]],
        [i32::from(want_lo), i32::from(want_hi)],
        "and the carrier starts the loop at the first point"
    );
}

/// The fully dressed three-point spec the whole-build tests share: a
/// pitched, timed middle point, a facing given on the last, and both
/// trigger lines named.
fn wanted_spec() -> CameraSpec {
    let mut wanted = spec(three_points());
    wanted.points[1].pitch = -30_i32;
    wanted.points[1].travel = 8_u8;
    wanted.points[1].hold = 4_u8;
    wanted.points[2].angle = Some(90_i32);
    wanted.start_line = Some(0_usize);
    wanted.view_line = Some(2_usize);
    wanted
}

#[test]
fn a_three_point_camera_places_its_chain_points() {
    let mut map = two_room_map();
    let build = built(&mut map, &wanted_spec());
    assert_eq!(
        build.points.len(),
        5_usize,
        "two curve points join the three"
    );
    let tids: Vec<i32> = build.points.iter().map(|placed| placed.tid).collect();
    assert_eq!(
        tids,
        vec![1_i32, 2_i32, 3_i32, 4_i32, 5_i32],
        "the lowest free run, in order"
    );
    let (before, first, second, third, after) = (
        placed_thing(&map, build.points.first().copied().expect("row 0")),
        placed_thing(&map, build.points.get(1).copied().expect("row 1")),
        placed_thing(&map, build.points.get(2).copied().expect("row 2")),
        placed_thing(&map, build.points.get(3).copied().expect("row 3")),
        placed_thing(&map, build.points.last().copied().expect("row 4")),
    );
    for row in [before, first, second, third, after] {
        assert_eq!(row.kind, INTERPOLATION_POINT, "every row is a point");
        assert_eq!(row.flags, THING_SKILL_BITS, "at every skill");
    }
    assert_eq!(
        first.x, 96_i32,
        "the client's first point stands where asked"
    );
    assert_eq!(first.y, 128_i32, "on its y");
    assert_eq!(first.z, 56_i32, "at its height");
    assert_eq!(first.angle, 315_i32, "facing the next point: east-down");
    assert_eq!(second.angle, 45_i32, "then east-up");
    assert_eq!(second.args[0], 226_i32, "the -30 pitch stores as 256 - 30");
    assert_eq!(second.args[1], 8_i32, "its travel time rides along");
    assert_eq!(second.args[2], 4_i32, "and its hold time");
    assert_eq!(third.args[0], 0_i32, "the given pitch stays level");
    assert_eq!(third.angle, 90_i32, "the given angle wins");
    assert_eq!(
        third.args[3..],
        [5_i32, 0_i32],
        "its next is tid 5, the curve point"
    );
    assert_eq!(
        before.args[3..],
        [2_i32, 0_i32],
        "the first curve point links to tid 2"
    );
    assert_eq!(after.args[3..], [0_i32, 0_i32], "the last links to nothing");
}

#[test]
fn a_three_point_camera_places_its_carrier_and_totals() {
    let mut map = two_room_map();
    let build = built(&mut map, &wanted_spec());
    let carrier = map
        .things
        .get(build.carrier_thing)
        .expect("the carrier thing");
    assert_eq!(carrier.kind, MOVING_CAMERA, "the camera carrier");
    assert_eq!(carrier.tid, 6_i32, "the run's last tid");
    assert_eq!(carrier.x, 96_i32, "it stands at the client's first point");
    assert_eq!(carrier.y, 128_i32, "on its y");
    assert_eq!(carrier.z, 56_i32, "at the point's height");
    assert_eq!(carrier.args[0], 1_i32, "it follows the chain's first point");
    assert_eq!(carrier.args[1], 0_i32, "the curve point tid 1");
    assert_eq!(
        carrier.args[2], 6_i32,
        "angles and pitches drive it, no straight bit"
    );
    assert_eq!(carrier.args[3], 0_i32, "nothing to look at");
    assert_eq!(build.total_eighths, 44_u64, "the travel eighths sum");
    assert!(build.warnings.is_empty(), "every point stands in a sector");
}

#[test]
fn a_three_point_camera_dresses_its_trigger_lines() {
    let mut map = two_room_map();
    built(&mut map, &wanted_spec());
    let start = map.linedefs.first().expect("linedef 0");
    assert_eq!(start.special, THING_ACTIVATE, "Thing_Activate starts it");
    assert_eq!(
        start.args,
        [6_i32, 0_i32, 0_i32, 0_i32, 0_i32],
        "the carrier's tid in args[0]"
    );
    let view = map.linedefs.get(2).expect("linedef 2");
    assert_eq!(view.special, CHANGE_CAMERA, "ChangeCamera shows it");
    assert_eq!(
        view.args,
        [6_i32, 1_i32, 1_i32, 0_i32, 0_i32],
        "everybody, back on move"
    );
}

#[test]
fn a_dressed_trigger_line_keeps_no_activation_and_no_repeat() {
    let mut map = two_room_map();
    map.linedefs[0].flags |= REPEAT_SPECIAL | 0x1C00_u32;
    let mut wanted = spec(three_points());
    wanted.start_line = Some(0_usize);
    built(&mut map, &wanted);
    let start = map.linedefs.first().expect("linedef 0");
    assert_eq!(
        start.flags & 0x1C00_u32,
        0_u32,
        "the activation field reads playercross"
    );
    assert_eq!(start.flags & REPEAT_SPECIAL, 0_u32, "and fires once only");
    assert_eq!(start.flags & 1_u32, 1_u32, "every other flag stays");
}

#[test]
fn a_point_outside_every_sector_warns_that_its_z_is_absolute() {
    let mut map = two_room_map();
    let mut outside = spec(three_points());
    outside.smooth = false;
    outside.points[1].x = 1000_i32;
    outside.points[1].y = 1000_i32;
    let build = built(&mut map, &outside);
    assert_eq!(
        build.warnings.len(),
        1_usize,
        "one point floats in the void"
    );
    let warning = build.warnings.first().expect("the warning");
    assert!(
        warning.contains("outside every sector") && warning.contains("absolute"),
        "the warning says what z means there: {warning}"
    );
}

#[test]
fn the_camera_carrier_looks_at_its_tid() {
    let mut map = two_room_map();
    map.things[0].tid = 7_i32;
    let mut looking = spec(three_points());
    looking.look_at_tid = Some(7_i32);
    let build = built(&mut map, &looking);
    let camera = map
        .things
        .get(build.carrier_thing)
        .expect("the carrier thing");
    assert_eq!(camera.kind, MOVING_CAMERA, "the camera carrier");
    assert_eq!(camera.args[3], 7_i32, "args[3] names the thing to look at");
}

#[test]
fn the_mover_carrier_moves_an_existing_thing_non_solid() {
    let mut map = two_room_map();
    map.things[0].tid = 7_i32;
    let mut moving = spec(three_points());
    moving.carrier = CameraCarrier::Mover;
    moving.move_tid = Some(7_i32);
    let build = built(&mut map, &moving);
    let mover = map
        .things
        .get(build.carrier_thing)
        .expect("the carrier thing");
    assert_eq!(mover.kind, ACTOR_MOVER, "the ActorMover carrier");
    assert_eq!(mover.args[3], 7_i32, "args[3] names the thing to move");
    assert_eq!(
        mover.args[2] & 128_i32,
        128_i32,
        "bit 128 makes the moved thing non-solid while it moves"
    );
    assert_eq!(
        build.carrier_tid, 6_i32,
        "the run still carries the carrier"
    );
}

#[test]
fn the_tids_start_at_the_lowest_free_run() {
    let mut map = two_room_map();
    map.things[0].tid = 2_i32;
    map.things[1].tid = 5_i32;
    let build = built(&mut map, &spec(three_points()));
    let tids: Vec<i32> = build.points.iter().map(|placed| placed.tid).collect();
    assert_eq!(
        tids,
        vec![6_i32, 7_i32, 8_i32, 9_i32, 10_i32],
        "1 and 2 clash, 3 to 5 hold, the run of five starts at 6"
    );
    assert_eq!(
        build.carrier_tid, 11_i32,
        "the carrier takes the run's last slot"
    );
}

/// The point-count and pitch refusals of the shared refusal table.
fn count_and_pitch_refusals() -> Vec<(CameraSpec, &'static str, &'static str)> {
    vec![
        (
            spec(vec![point(64_i32, 128_i32)]),
            "invalid_argument",
            "points holds 1",
        ),
        (
            spec(
                (0..65_u32)
                    .map(|index| point(i32::try_from(index).expect("test indices fit"), 0_i32))
                    .collect(),
            ),
            "invalid_argument",
            "points holds 65",
        ),
        (
            {
                let mut steep = spec(three_points());
                steep.points[0].pitch = 90_i32;
                steep
            },
            "invalid_argument",
            "pitch 90",
        ),
        (
            {
                let mut steep = spec(three_points());
                steep.points[0].pitch = -90_i32;
                steep
            },
            "invalid_argument",
            "pitch -90",
        ),
    ]
}

/// The carrier-pairing and move-tid refusals of the shared table.
fn carrier_refusals() -> Vec<(CameraSpec, &'static str, &'static str)> {
    vec![
        (
            {
                let mut orphan = spec(three_points());
                orphan.carrier = CameraCarrier::Mover;
                orphan
            },
            "invalid_argument",
            "needs move_tid",
        ),
        (
            {
                let mut stray = spec(three_points());
                stray.carrier = CameraCarrier::Mover;
                stray.move_tid = Some(0_i32);
                stray
            },
            "invalid_argument",
            "is no tid",
        ),
        (
            {
                let mut crossed = spec(three_points());
                crossed.move_tid = Some(3_i32);
                crossed
            },
            "invalid_argument",
            "move_tid belongs to the mover carrier",
        ),
        (
            {
                let mut crossed = spec(three_points());
                crossed.carrier = CameraCarrier::Mover;
                crossed.move_tid = Some(1_i32);
                crossed.look_at_tid = Some(2_i32);
                crossed
            },
            "invalid_argument",
            "look_at_tid belongs to the camera carrier",
        ),
        (
            {
                let mut dangling = spec(three_points());
                dangling.carrier = CameraCarrier::Mover;
                dangling.move_tid = Some(99_i32);
                dangling
            },
            "not_found",
            "no thing with tid 99",
        ),
    ]
}

/// The trigger-line and curve-point refusals of the shared table.
fn line_and_curve_refusals() -> Vec<(CameraSpec, &'static str, &'static str)> {
    vec![
        (
            {
                let mut same = spec(three_points());
                same.start_line = Some(1_usize);
                same.view_line = Some(1_usize);
                same
            },
            "conflict",
            "the same linedef",
        ),
        (
            {
                let mut far = spec(three_points());
                far.start_line = Some(7_usize);
                far
            },
            "not_found",
            "linedef 7 does not exist",
        ),
        (
            spec(vec![point(i32::MAX, 0_i32), point(0_i32, 0_i32)]),
            "invalid_argument",
            "coordinate range",
        ),
    ]
}

#[test]
fn every_refusal_names_its_field_and_writes_nothing() {
    let mut cases = count_and_pitch_refusals();
    cases.extend(carrier_refusals());
    cases.extend(line_and_curve_refusals());
    for (broken, want_code, needle) in cases {
        let mut map = two_room_map();
        let before = map.clone();
        let error = build_camera_path(&mut map, &broken).expect_err("the call refuses");
        assert_eq!(code(&error), want_code, "the refusal code for {needle}");
        assert!(
            error.to_string().contains(needle),
            "the refusal for {needle:?} must say {needle:?}: {error}"
        );
        assert_eq!(map, before, "the refusal wrote nothing");
    }
}

#[test]
fn a_trigger_line_that_already_carries_a_special_is_a_conflict() {
    let mut map = two_room_map();
    map.linedefs[1].special = 124_i32;
    let mut wanted = spec(three_points());
    wanted.view_line = Some(1_usize);
    let before = map.clone();
    let error = build_camera_path(&mut map, &wanted).expect_err("the busy line refuses");
    assert_eq!(code(&error), "conflict", "the conflict code");
    assert!(
        error.to_string().contains("already carries special 124"),
        "the message names the special: {error}"
    );
    assert_eq!(map, before, "the conflict wrote nothing");
}
