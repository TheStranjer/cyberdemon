//! The plane core's unit tests: the flat plane, the verified `UZDoom`
//! example read back at the engine's heights, the `from_points` →
//! `write_plane` → `read_plane` round trip over a 4096-unit square, the
//! ceiling's down-pointing normal, the three-keys `None`, the
//! unnormalised equation's engine behaviour, the collinear refusal, the
//! bad number and the negative coordinates - plus the decimal text in
//! and out, the two square roots the length measurement rides on, and
//! `resolve`, which walks the two measured `UZDoom` cases and the align
//! and copy edge cases through `resolve_planes`, and `things`, which
//! walks the five measured slope-thing cases and the thing edge cases.

mod resolve;
mod things;

use alloc::collections::BTreeMap;
use alloc::string::String;

use super::equation;
use super::{
    CEILING_A, CEILING_C, FLOOR_A, FLOOR_B, FLOOR_C, FLOOR_D, Plane, Surface, clear_plane,
    normal_length, read_plane, sector_plane, wide_sqrt, write_plane,
};
use crate::error::CyberError;
use crate::fixed::isqrt;
use crate::wad::map::model::Sector;

/// One whole unit in 16.16, as `i64`.
const FRAC: i64 = 0x0001_0000_i64;
/// The 1/100-unit tolerance in 16.16, rounded up.
const TOL: u64 = 656;

/// The verified example: a floor rising along +y, `z = (y - 256) / 2`,
/// written the way `UZDoom` reads it - unit normal, `d` belonging to it.
fn verified_example() -> BTreeMap<String, String> {
    BTreeMap::from([
        (FLOOR_A.to_owned(), "0.0".to_owned()),
        (FLOOR_B.to_owned(), "-0.447214".to_owned()),
        (FLOOR_C.to_owned(), "0.894427".to_owned()),
        (FLOOR_D.to_owned(), "114.486680".to_owned()),
    ])
}

/// The sloped plane used by the round trips: through `(0, 0, 0)`,
/// `(4096, 0, 128)` and `(0, 4096, 256)`, its height `x/32 + y/16`.
fn sloped_plane() -> Plane {
    Plane::from_points(&[(0, 0, 0), (4_096, 0, 128), (0, 4_096, 256)])
        .expect("the three points span a plane")
}

/// The absolute difference of two heights, panicking only on overflow
/// of values this test never approaches.
fn height_gap(got: i64, want: i64) -> u64 {
    got.checked_sub(want)
        .expect("the heights are near each other")
        .unsigned_abs()
}

#[test]
fn a_flat_plane_answers_its_height_everywhere() {
    let flat = Plane::flat(64);
    assert!(flat.is_flat(), "a flat plane is flat");
    assert_eq!(flat.z_at(-512, 1_024), 64_i32, "whole units everywhere");
    assert_eq!(
        flat.z16_at(0, 0),
        64_i64.checked_mul(FRAC).expect("small"),
        "and in 16.16"
    );
    let mut extra = BTreeMap::new();
    write_plane(&mut extra, Surface::Floor, &flat);
    let read = read_plane(&extra, Surface::Floor)
        .expect("the written text parses")
        .expect("all four keys were written");
    assert!(read.is_flat(), "the written equation stays flat");
    assert_eq!(read.z_at(128, -256), 64_i32, "at the round-tripped height");
}

#[test]
fn the_verified_example_reads_back_at_the_engine_heights() {
    let plane = read_plane(&verified_example(), Surface::Floor)
        .expect("the example parses")
        .expect("all four keys are present");
    assert!(!plane.is_flat(), "a rising floor is no flat plane");
    for (y, expected) in [(256_i64, 0_i64), (384, 64), (512, 128)] {
        let want = expected.checked_mul(FRAC).expect("small");
        let got = plane.z16_at(0, y);
        assert!(
            height_gap(got, want) <= TOL,
            "y {y}: got {got}, want {want} within 1/100 unit"
        );
    }
}

#[test]
fn a_written_plane_reads_back_over_a_4096_square() {
    let plane = sloped_plane();
    let mut extra = BTreeMap::new();
    write_plane(&mut extra, Surface::Floor, &plane);
    let read = read_plane(&extra, Surface::Floor)
        .expect("the written text parses")
        .expect("all four keys are present");
    for x in (0_i64..=4_096).step_by(256) {
        for y in (0_i64..=4_096).step_by(256) {
            // The plane's height is x/32 + y/16, exact in 16.16.
            let want = x
                .checked_mul(2_048)
                .expect("small")
                .checked_add(y.checked_mul(4_096).expect("small"))
                .expect("small");
            let got = read.z16_at(x, y);
            assert!(
                height_gap(got, want) <= TOL,
                "({x}, {y}): got {got}, want {want} within 1/100 unit"
            );
        }
    }
}

#[test]
fn the_ceiling_normal_points_down_and_reads_back() {
    let plane = sloped_plane();
    let mut extra = BTreeMap::new();
    write_plane(&mut extra, Surface::Floor, &plane);
    let floor_c = extra.get(FLOOR_C).expect("the floor c text");
    assert!(
        !floor_c.starts_with('-'),
        "the floor normal points up: {floor_c}"
    );
    write_plane(&mut extra, Surface::Ceiling, &plane);
    let ceiling_c = extra.get(CEILING_C).expect("the ceiling c text");
    assert!(
        ceiling_c.starts_with('-'),
        "the ceiling normal points down: {ceiling_c}"
    );
    let read = read_plane(&extra, Surface::Ceiling)
        .expect("the written text parses")
        .expect("all four keys are present");
    for (x, y) in [(0_i64, 0_i64), (1_024, 0), (0, 2_048), (4_096, 4_096)] {
        let got = read.z16_at(x, y);
        let want = plane.z16_at(x, y);
        assert!(
            height_gap(got, want) <= TOL,
            "({x}, {y}): the ceiling reads {got}, the plane is {want}"
        );
    }
}

#[test]
fn a_plane_counts_only_when_all_four_keys_are_present() {
    let mut extra = BTreeMap::new();
    write_plane(&mut extra, Surface::Floor, &Plane::flat(0));
    assert!(extra.remove(FLOOR_D).is_some(), "drop the d key");
    assert_eq!(
        read_plane(&extra, Surface::Floor).expect("three keys parse"),
        None,
        "three keys are no plane"
    );
    extra.clear();
    assert_eq!(
        read_plane(&extra, Surface::Ceiling).expect("no keys"),
        None,
        "no keys are no plane"
    );
    let mut partial = BTreeMap::new();
    write_plane(&mut partial, Surface::Ceiling, &Plane::flat(128));
    assert!(
        partial.remove(CEILING_A).is_some(),
        "drop the ceiling a key"
    );
    assert_eq!(
        read_plane(&partial, Surface::Ceiling).expect("parses"),
        None,
        "a partial ceiling is no plane"
    );
}

#[test]
fn unnormalised_coefficients_reproduce_the_engine_behaviour() {
    // The engine normalises (a, b, c) to unit length but uses d as
    // written, so this equation - true height z = (y - 256)/2 - reads
    // back at the engine's wrong height: z(0, 0) = -256 * sqrt(5)/2.
    let extra = BTreeMap::from([
        (FLOOR_A.to_owned(), "0.0".to_owned()),
        (FLOOR_B.to_owned(), "-1.0".to_owned()),
        (FLOOR_C.to_owned(), "2.0".to_owned()),
        (FLOOR_D.to_owned(), "256.0".to_owned()),
    ]);
    let plane = read_plane(&extra, Surface::Floor)
        .expect("it parses")
        .expect("all four keys are present");
    let engine = plane.z16_at(0, 0);
    // -256 * sqrt(5)/2 * 65536, rounded: the engine's own height.
    assert!(
        height_gap(engine, -18_757_498) <= TOL,
        "the engine's wrong height: {engine}"
    );
    // Reading the coefficients as written instead would give -128.
    let naive = -128_i64.checked_mul(FRAC).expect("small");
    assert!(
        height_gap(engine, naive) > 1_000_000,
        "not the naive reading: {engine}"
    );
    // And (a, b, c) really is the unit direction: b/c = -1/2 within the
    // floor length's rounding.
    let ratio = plane
        .b
        .checked_mul(2)
        .expect("small")
        .checked_add(plane.c)
        .expect("small");
    assert!(
        ratio.unsigned_abs() <= 2,
        "the unit ratio 1:-2 within rounding: b = {}, c = {}",
        plane.b,
        plane.c
    );
}

#[test]
fn collinear_points_are_refused() {
    let collinear = [
        [(0_i64, 0, 0), (64, 0, 0), (128, 0, 64)],
        [(8, 8, 8), (8, 8, 8), (16, 16, 16)],
        [(0, 0, 0), (0, 64, 32), (0, 128, 96)],
    ];
    for points in collinear {
        let error = Plane::from_points(&points).expect_err("collinear refuses");
        let CyberError::InvalidArgument(message) = error else {
            panic!("expected InvalidArgument for {points:?}");
        };
        assert!(
            message.contains("collinear"),
            "the reason is named: {message}"
        );
    }
}

#[test]
fn a_point_spread_past_the_ranges_is_refused() {
    // The y and z spreads of 2^64-1 make the a cross product leave
    // i128, and a cross product inside i128 but past i64 leaves i64.
    let past_i128 = [
        (1_i64, i64::MIN, i64::MIN),
        (2, i64::MAX, 0),
        (3, 0, i64::MAX),
    ];
    let past_i64 = [(1_i64, i64::MIN, 0), (2, i64::MAX, 0), (3, 0, 8)];
    for points in [past_i128, past_i64] {
        let error = Plane::from_points(&points).expect_err("the spread refuses");
        let CyberError::LimitExceeded(message) = error else {
            panic!("expected LimitExceeded for {points:?}");
        };
        assert!(
            message.contains("coordinate spread"),
            "the reason is named: {message}"
        );
    }
}

#[test]
fn a_bad_number_names_its_key() {
    let cases = [
        (FLOOR_A, "abc"),
        (FLOOR_B, "1.2.3"),
        (FLOOR_C, "1e"),
        (FLOOR_D, ""),
        (FLOOR_A, "99999999999999999999999999999999999999"),
    ];
    for (key, text) in cases {
        let mut extra = verified_example();
        extra.insert((*key).to_owned(), (*text).to_owned());
        let error = read_plane(&extra, Surface::Floor).expect_err("it refuses");
        let CyberError::Format(message) = error else {
            panic!("expected Format for {key} = '{text}'");
        };
        assert!(message.contains(key), "the key is named: {message}");
    }
    // A zero c is the other refusal.
    let mut zero_c = verified_example();
    zero_c.insert(FLOOR_C.to_owned(), "0.0".to_owned());
    let error = read_plane(&zero_c, Surface::Floor).expect_err("c = 0 refuses");
    let CyberError::Format(message) = error else {
        panic!("expected Format for a zero c");
    };
    assert!(message.contains(FLOOR_C), "the c key is named: {message}");
}

#[test]
fn a_wide_equation_still_reads_through_the_wide_root() {
    // (0, 3, 4) at the 10^9 scale has a squared length past u64, so the
    // length measurement rides the wide Newton root; 3/5 and 4/5 are the
    // unit direction and the height over y = 4 is -3.
    let extra = BTreeMap::from([
        (FLOOR_A.to_owned(), "0.0".to_owned()),
        (FLOOR_B.to_owned(), "3.0".to_owned()),
        (FLOOR_C.to_owned(), "4.0".to_owned()),
        (FLOOR_D.to_owned(), "0.0".to_owned()),
    ]);
    let plane = read_plane(&extra, Surface::Floor)
        .expect("it parses")
        .expect("all four keys are present");
    assert_eq!(plane.z_at(0, 4), -3_i32, "the height over y = 4");
    assert_eq!(plane.z_at(8, 0), 0_i32, "flat along x");
}

#[test]
fn negative_coordinates_keep_their_signs() {
    // The plane through these three points is z = x / 16.
    let plane = Plane::from_points(&[(0, 0, 0), (-1_024, 0, -64), (0, -1_024, 0)])
        .expect("the three points span a plane");
    assert_eq!(plane.z_at(-512, 0), -32_i32, "negative x, negative height");
    assert_eq!(plane.z_at(-1_024, -1_024), -64_i32, "along the whole span");
    assert_eq!(
        plane.z16_at(-256, 768),
        -16_i64.checked_mul(FRAC).expect("small"),
        "in 16.16"
    );
    let mut extra = BTreeMap::new();
    write_plane(&mut extra, Surface::Floor, &plane);
    let read = read_plane(&extra, Surface::Floor)
        .expect("it parses")
        .expect("all four keys are present");
    let got = read.z16_at(-512, 768);
    let want = plane.z16_at(-512, 768);
    assert!(
        height_gap(got, want) <= TOL,
        "the round trip keeps the negative side: {got} vs {want}"
    );
}

#[test]
fn sector_plane_falls_back_to_the_flat_height() {
    let sector = Sector {
        floor_height: 32,
        ceiling_height: 128,
        ..Sector::default()
    };
    assert_eq!(
        sector_plane(&sector, Surface::Floor),
        Plane::flat(32),
        "no keys: the flat floor"
    );
    assert_eq!(
        sector_plane(&sector, Surface::Ceiling),
        Plane::flat(128),
        "no keys: the flat ceiling"
    );
    // A valid equation wins over the flat height...
    let mut sloped = Sector {
        floor_height: 32,
        ..Sector::default()
    };
    sloped.extra = verified_example();
    let plane = sector_plane(&sloped, Surface::Floor);
    assert!(!plane.is_flat(), "the stored equation wins");
    assert_eq!(plane.z_at(0, 512), 128_i32, "at the example's height");
    // ...and an unreadable one falls back like a missing one.
    let mut broken = Sector {
        floor_height: 32,
        ..Sector::default()
    };
    broken.extra = verified_example();
    broken.extra.insert(FLOOR_B.to_owned(), "nope".to_owned());
    assert_eq!(
        sector_plane(&broken, Surface::Floor),
        Plane::flat(32),
        "a bad equation is no plane"
    );
}

#[test]
fn clear_plane_removes_exactly_its_surface() {
    let mut extra = BTreeMap::new();
    write_plane(&mut extra, Surface::Floor, &Plane::flat(16));
    write_plane(&mut extra, Surface::Ceiling, &Plane::flat(128));
    assert!(
        clear_plane(&mut extra, Surface::Floor),
        "the floor keys were there"
    );
    assert!(
        !extra.contains_key(FLOOR_A) && !extra.contains_key(FLOOR_D),
        "all four floor keys are gone"
    );
    assert!(extra.contains_key(CEILING_A), "the ceiling keys stay");
    assert!(
        !clear_plane(&mut extra, Surface::Floor),
        "nothing left to clear"
    );
    assert_eq!(
        read_plane(&extra, Surface::Floor).expect("parses"),
        None,
        "the cleared floor reads as no plane"
    );
    assert!(
        clear_plane(&mut extra, Surface::Ceiling),
        "and the ceiling clears"
    );
    assert!(extra.is_empty(), "nothing is left");
}

#[test]
fn the_decimal_parser_reads_the_grammar() {
    let cases = [
        ("0.447214", 447_214_000_i128),
        ("-1", -1_000_000_000),
        ("+2.5", 2_500_000_000),
        ("1e3", 1_000_000_000_000),
        ("2E-3", 2_000_000),
        ("1.", 1_000_000_000),
        ("0", 0),
        ("0.0000000005", 1),
        ("-0.0000000005", -1),
        ("007", 7_000_000_000),
    ];
    for (text, expected) in cases {
        let got = equation::parse_scaled(text, "floorplane_b").expect(text);
        assert_eq!(got, expected, "'{text}' at the 10^9 scale");
    }
}

#[test]
fn the_decimal_parser_refuses_bad_text() {
    let bad = [
        "",
        "abc",
        ".5",
        "1.2.3",
        "1e",
        "e3",
        "--1",
        "1,5",
        " 1",
        "1 ",
        "99999999999999999999999999999999999999",
    ];
    for text in bad {
        let error = equation::parse_scaled(text, "floorplane_c").expect_err("it refuses");
        let CyberError::Format(message) = error else {
            panic!("expected Format for '{text}'");
        };
        assert!(
            message.contains("floorplane_c"),
            "the key is named: {message}"
        );
    }
}

#[test]
fn the_decimal_formatter_writes_nine_places() {
    let cases = [
        (447_214_000_i128, "0.447214000"),
        (0, "0.000000000"),
        (-1, "-0.000000001"),
        (114_486_680_000, "114.486680000"),
        // The flat plane at height 64 writes its `d` term as -64.0.
        (-64_000_000_000, "-64.000000000"),
    ];
    for (value, expected) in cases {
        assert_eq!(
            equation::format_scaled(value),
            expected,
            "{value} at nine places"
        );
    }
}

#[test]
fn scaled_values_round_trip_through_the_text() {
    // `i128::MIN` is the one value the text cannot carry: its magnitude
    // `2^127` overflows the positive `i128` the parser folds digits into.
    let values = [
        0_i128,
        1,
        -1,
        447_214_000,
        894_427_191,
        114_486_680_000,
        -64_000_000_000,
        1_000_000_000_000,
        i128::MAX,
        i128::MIN.checked_add(1).expect("inside the range"),
    ];
    for value in values {
        let text = equation::format_scaled(value);
        let got = equation::parse_scaled(&text, "floorplane_d").expect(&text);
        assert_eq!(got, value, "{value} via '{text}'");
    }
}

#[test]
fn the_wide_root_matches_isqrt_and_stays_exact() {
    for n in 0_i128..1_000 {
        let narrow = isqrt(u64::try_from(n).expect("small"));
        assert_eq!(wide_sqrt(n), narrow, "wide agrees with isqrt at {n}");
    }
    let two_to_63 = i128::from(2_i64).checked_pow(63).expect("fits");
    let exact = [
        (0_i128, 0_u64),
        (10_i128.checked_pow(20).expect("fits"), 10_000_000_000_u64),
        (
            10_i128
                .checked_pow(20)
                .expect("fits")
                .checked_sub(1)
                .expect("positive"),
            9_999_999_999_u64,
        ),
        (
            two_to_63.checked_pow(2).expect("fits"),
            0x8000_0000_0000_0000_u64,
        ),
        (i128::MAX, 13_043_817_825_332_782_212_u64),
    ];
    for (n, expected) in exact {
        assert_eq!(wide_sqrt(n), expected, "the root of {n}");
    }
}

#[test]
fn the_normal_length_covers_both_square_roots() {
    assert_eq!(normal_length(3, 4, 0), 5, "the isqrt path");
    assert_eq!(
        normal_length(0, 3_000_000_000, 4_000_000_000),
        5_000_000_000,
        "the wide path past u64"
    );
    assert_eq!(normal_length(-1_024, 0, -1_024), 1_448, "a negative triple");
}
