//! The `cameras` group's unit tests: the wire time conversions (the
//! digit-only eighths rounding and its range refusals), the total's JSON
//! number, the parameter-to-spec fold with its defaults and carrier
//! parsing, and the `next_steps` wording.

use super::{
    AddCameraPathParams, CameraPointParam, camera_spec, next_steps, seconds_number,
    seconds_to_eighths, time_eighths,
};
use crate::error::CyberError;
use crate::wad::map::features::CameraCarrier;

/// One wire point with every optional field left out.
fn bare_point() -> CameraPointParam {
    CameraPointParam {
        x: 64_i32,
        y: 128_i32,
        z: None,
        angle: None,
        pitch: None,
        travel_seconds: None,
        hold_seconds: None,
    }
}

/// The arguments of a call carrying `points` and nothing else.
fn args_with(points: Vec<CameraPointParam>) -> AddCameraPathParams {
    AddCameraPathParams {
        map: None,
        points,
        carrier: None,
        move_tid: None,
        look_at_tid: None,
        smooth: None,
        r#loop: None,
        start_line: None,
        view_line: None,
        engine: None,
    }
}

/// The message of an `InvalidArgument` refusal.
fn refusal(error: &CyberError) -> String {
    assert_eq!(error.code(), "invalid_argument", "refusal code");
    error.to_string()
}

#[test]
fn the_time_text_rounds_to_the_nearest_eighth() {
    let cases: [(&str, u8); 7] = [
        ("0", 0_u8),
        ("2", 16_u8),
        ("2.5", 20_u8),
        ("0.125", 1_u8),
        ("0.0625", 1_u8),
        ("31.875", 255_u8),
        ("31", 248_u8),
    ];
    for (text, want) in cases {
        assert_eq!(
            seconds_to_eighths(text, "travel_seconds").expect(text),
            want,
            "{text} seconds"
        );
    }
    // The halfway case rounds away from zero: 1.9375 * 8 = 15.5 -> 16.
    assert_eq!(
        seconds_to_eighths("1.9375", "travel_seconds").expect("1.9375"),
        16_u8,
        "halves round away from zero"
    );
}

#[test]
fn the_time_text_refuses_everything_outside_zero_to_31_875() {
    for text in ["31.9", "32", "-1", "NaN", "inf", "twelve", "1e3"] {
        let error = seconds_to_eighths(text, "hold_seconds").expect_err(text);
        let message = refusal(&error);
        assert!(
            message.contains("hold_seconds") && message.contains("31.875"),
            "the refusal names the field and the range: {message}"
        );
    }
}

#[test]
fn the_optional_time_falls_back_to_its_default_and_converts_when_given() {
    assert_eq!(
        time_eighths(None, 16_u8, "travel_seconds").expect("the default"),
        16_u8,
        "unset carries the default"
    );
    assert_eq!(
        time_eighths(Some(2.5_f64), 16_u8, "travel_seconds").expect("2.5"),
        20_u8,
        "2.5 seconds is 20 eighths"
    );
    let error = time_eighths(Some(40.0_f64), 16_u8, "hold_seconds")
        .expect_err("40 seconds is over the range");
    assert_eq!(error.code(), "invalid_argument", "the over-range code");
}

#[test]
fn the_total_seconds_is_an_exact_eighth_step_number() {
    assert_eq!(seconds_number(0_u64).to_string(), "0", "nothing");
    assert_eq!(seconds_number(16_u64).to_string(), "2", "two whole seconds");
    assert_eq!(seconds_number(44_u64).to_string(), "5.5", "five and a half");
    assert_eq!(
        seconds_number(165_u64).to_string(),
        "20.625",
        "twenty and five eighths"
    );
    assert_eq!(seconds_number(1_u64).to_string(), "0.125", "one eighth");
}

#[test]
fn the_spec_fills_every_default_and_keeps_the_given_fields() {
    let mut given = bare_point();
    given.z = Some(24_i32);
    given.angle = Some(90_i32);
    given.pitch = Some(-30_i32);
    given.travel_seconds = Some(1.0_f64);
    given.hold_seconds = Some(0.5_f64);
    let args = args_with(vec![given, bare_point()]);
    let spec = camera_spec(&args).expect("the fold succeeds");
    assert_eq!(spec.points.len(), 2_usize, "both points carry through");
    let first = spec.points.first().expect("the first point");
    assert_eq!(
        (first.x, first.y, first.z, first.angle, first.pitch),
        (64_i32, 128_i32, 24_i32, Some(90_i32), -30_i32),
        "the given fields stay"
    );
    assert_eq!((first.travel, first.hold), (8_u8, 4_u8), "the times round");
    let second = spec.points.get(1).expect("the second point");
    assert_eq!(
        (
            second.z,
            second.angle,
            second.pitch,
            second.travel,
            second.hold
        ),
        (56_i32, None, 0_i32, 16_u8, 0_u8),
        "the defaults fill the bare point"
    );
    assert_eq!(spec.carrier, CameraCarrier::Camera, "the camera default");
    assert!(spec.smooth && !spec.loop_path, "smooth and unlooped");
    assert_eq!(
        (
            spec.move_tid,
            spec.look_at_tid,
            spec.start_line,
            spec.view_line
        ),
        (None, None, None, None),
        "the optional parameters stay unset"
    );
}

#[test]
fn the_spec_reads_the_carrier_and_refuses_an_unknown_one() {
    let mut mover_args = args_with(vec![bare_point()]);
    mover_args.carrier = Some("mover".to_owned());
    mover_args.move_tid = Some(3_i32);
    let spec = camera_spec(&mover_args).expect("mover parses");
    assert_eq!(spec.carrier, CameraCarrier::Mover, "the named carrier");
    assert_eq!(spec.move_tid, Some(3_i32), "its tid rides along");

    let mut bad = args_with(vec![bare_point()]);
    bad.carrier = Some("drone".to_owned());
    let error = camera_spec(&bad).expect_err("drone is no carrier");
    let message = refusal(&error);
    assert!(
        message.contains("carrier") && message.contains("camera") && message.contains("mover"),
        "the refusal names the field and both choices: {message}"
    );
}

#[test]
fn the_spec_refuses_a_time_over_the_range_with_its_field_named() {
    let mut slow = bare_point();
    slow.travel_seconds = Some(32.0_f64);
    let error = camera_spec(&args_with(vec![slow])).expect_err("32 seconds is over");
    assert!(
        refusal(&error).contains("travel_seconds"),
        "the refusal names the parameter"
    );
}

#[test]
fn the_next_steps_carry_the_exact_line_edits_while_undressed() {
    let bare = args_with(vec![bare_point()]);
    let steps = next_steps(&bare, 6_i32);
    assert_eq!(steps.len(), 2_usize, "one step per missing line");
    assert!(
        steps[0].contains("special 130") && steps[0].contains("[6, 0, 0, 0, 0]"),
        "the start step names the special and args: {}",
        steps[0]
    );
    assert!(
        steps[1].contains("special 237") && steps[1].contains("[6, 1, 1, 0, 0]"),
        "the view step names the special and args: {}",
        steps[1]
    );

    let mut wired = args_with(vec![bare_point()]);
    wired.start_line = Some(0_usize);
    wired.view_line = Some(2_usize);
    let wired_steps = next_steps(&wired, 6_i32);
    assert_eq!(wired_steps.len(), 1_usize, "both lines dressed");
    assert!(
        wired_steps[0].contains("wired"),
        "the wired note says so: {}",
        wired_steps[0]
    );
}
