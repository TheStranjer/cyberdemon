//! Unit tests of the engine check group: the output parser on every
//! documented form, the shared file staging, the report fold over
//! hand-built outcomes, and — on unix, where CI has no `UZDoom` — the
//! run function driven by `/bin/sh` scripts that print canned output and
//! exit 57, 255, or sleep.

use std::path::PathBuf;

#[cfg(unix)]
use std::path::Path;

use core::fmt::Write as _;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::parse::{Message, SEVERITY_ERROR, SEVERITY_WARNING, parse_messages};
use super::{Snapshot, cap_messages, log_tail, next_steps, parse_timeout, report, run_check};
use crate::engine::Engine;
use crate::launcher::run::RunOutcome;
use crate::launcher::stage::stage_files;
use crate::wad::archive::Wad;

#[test]
fn the_inline_form_parses_lump_line_and_text() {
    let line = "badmap.wad:ZSCRIPT, line 2: '@property@Nosuch' is an unknown actor property";
    let messages = parse_messages(line);
    assert_eq!(messages.len(), 1, "one message");
    let message = messages.first().expect("the message");
    assert_eq!(
        message.severity, SEVERITY_ERROR,
        "the inline form is an error"
    );
    assert_eq!(
        message.lump.as_deref(),
        Some("ZSCRIPT"),
        "the file prefix is stripped"
    );
    assert_eq!(message.line, Some(2), "the line number");
    assert_eq!(
        message.message, "'@property@Nosuch' is an unknown actor property",
        "the text stands whole"
    );
}

#[test]
fn the_script_form_takes_its_message_from_the_next_lines() {
    let output = concat!(
        "Script error, \"bad.wad:ZSCRIPT\" line 5:\n",
        "Unknown class 'Foo'\n",
        "and a second line\n",
    );
    let messages = parse_messages(output);
    assert_eq!(messages.len(), 1, "one message");
    let message = messages.first().expect("the message");
    assert_eq!(message.severity, SEVERITY_ERROR, "the error form");
    assert_eq!(message.lump.as_deref(), Some("ZSCRIPT"), "the prefix strip");
    assert_eq!(message.line, Some(5), "the line number");
    assert_eq!(
        message.message, "Unknown class 'Foo'\nand a second line",
        "the continuation lines join with newlines"
    );
}

#[test]
fn a_script_warning_is_a_warning() {
    let output = "Script warning, \"bad.wad:ZSCRIPT\" line 3:\nUnused variable\n";
    let messages = parse_messages(output);
    assert_eq!(messages.len(), 1, "one message");
    assert_eq!(
        messages.first().expect("the message").severity,
        SEVERITY_WARNING,
        "the warning form"
    );
}

#[test]
fn the_summary_lines_are_dropped() {
    let output = concat!(
        "1 errors, 0 warnings while compiling bad.wad:ZSCRIPT\n",
        "0 errors, 1 warning while compiling other.wad:DECORATE\n",
    );
    assert!(
        parse_messages(output).is_empty(),
        "summaries carry no message"
    );
}

#[test]
fn a_pk3_source_keeps_its_inner_path() {
    let line = "mymod.pk3:scripts/main.zs, line 3: bad thing";
    let messages = parse_messages(line);
    assert_eq!(
        messages.first().expect("the message").lump.as_deref(),
        Some("scripts/main.zs"),
        "the inner path stands"
    );
}

#[test]
fn a_prefix_without_a_colon_names_no_lump() {
    let output = "Script error, \"bad.wad\" line 1:\nboom\n";
    let messages = parse_messages(output);
    assert_eq!(
        messages.first().expect("the message").lump,
        None,
        "no lump named"
    );
}

#[test]
fn duplicate_messages_are_merged() {
    let line = "bad.wad:ZSCRIPT, line 2: same text";
    let output = format!("{line}\n{line}\n");
    assert_eq!(parse_messages(&output).len(), 1, "the duplicate merges");
}

#[test]
fn unrelated_lines_are_skipped_and_blank_lines_end_a_message() {
    let output = concat!(
        "banner noise\n",
        "\n",
        "Script error, \"bad.wad:ZSCRIPT\" line 1:\n",
        "first\n",
        "\n",
        "2 errors, 0 warnings while compiling bad.wad:ZSCRIPT\n",
    );
    let messages = parse_messages(output);
    assert_eq!(messages.len(), 1, "only the script error stands");
    assert_eq!(
        messages.first().expect("the message").message,
        "first",
        "the blank line ended it"
    );
}

/// The bytes of a minimal `PWAD` holding no lumps.
fn empty_wad_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"PWAD");
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&12_u32.to_le_bytes());
    bytes
}

/// A parsed empty archive.
fn empty_wad() -> Wad {
    Wad::parse(&empty_wad_bytes()).expect("the empty archive parses")
}

/// The bytes of a minimal `PWAD` holding one lump named `TEST` with the
/// payload `XYZ`: header, payload, then the directory entry.
fn one_lump_wad_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"PWAD");
    bytes.extend_from_slice(&1_u32.to_le_bytes());
    bytes.extend_from_slice(&15_u32.to_le_bytes());
    bytes.extend_from_slice(b"XYZ");
    bytes.extend_from_slice(&12_u32.to_le_bytes());
    bytes.extend_from_slice(&3_u32.to_le_bytes());
    bytes.extend_from_slice(b"TEST\0\0\0\0");
    bytes
}

#[test]
fn staging_writes_the_archive_and_lists_it_after_the_resources() {
    let dir = tempfile::tempdir().expect("temp dir");
    let resources = vec![dir.path().join("base.pk3"), dir.path().join("extra.pk3")];
    let working = Wad::parse(&one_lump_wad_bytes()).expect("the fixture parses");
    let files = stage_files(dir.path(), &resources, &working).expect("staging succeeds");
    assert_eq!(files.len(), 3, "the two resources then the staged archive");
    assert_eq!(files[0], resources[0], "the first resource leads");
    assert_eq!(files[1], resources[1], "the resources keep their order");
    let staged = dir.path().join("project.wad");
    assert_eq!(files[2], staged, "the staged archive comes last");
    let read_back = Wad::parse(&std::fs::read(&staged).expect("the staged file reads"))
        .expect("the staged archive parses");
    assert_eq!(
        read_back.len(),
        working.len(),
        "the copy holds the same lumps"
    );
}

#[test]
fn an_empty_working_archive_is_staged_but_not_listed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let files = stage_files(dir.path(), &[], &empty_wad()).expect("staging succeeds");
    assert!(files.is_empty(), "an empty project adds no -file entry");
    assert!(
        dir.path().join("project.wad").exists(),
        "the empty archive is still staged"
    );
}

/// A run outcome with the given exit, timeout flag and output.
fn outcome(exit: Option<i32>, timed_out: bool, output: &str) -> RunOutcome {
    RunOutcome {
        exit,
        timed_out,
        stopped: false,
        output: output.to_owned(),
        elapsed_ms: 42,
    }
}

#[test]
fn a_clean_exit_reports_ok_without_steps() {
    let folded = report(Engine::Uzdoom, &outcome(Some(57_i32), false, "all good\n"));
    assert!(folded.ok, "exit 57 with no errors is ok");
    assert_eq!(folded.exit_code, Some(57_i32), "the exit code");
    assert!(!folded.timed_out, "the timeout did not fire");
    assert_eq!(folded.elapsed_ms, 42, "the elapsed time rides through");
    assert!(folded.errors.is_empty(), "no errors");
    assert!(folded.warnings.is_empty(), "no warnings");
    assert!(
        folded.next_steps.is_empty(),
        "a passing check needs no step"
    );
    assert_eq!(folded.engine, Engine::Uzdoom, "the engine rides through");
}

#[test]
fn a_script_error_exit_reports_the_parsed_messages_and_steps() {
    let output = concat!(
        "Script error, \"bad.wad:ZSCRIPT\" line 2:\n",
        "Unknown class\n",
        "Script warning, \"bad.wad:ZSCRIPT\" line 9:\n",
        "Old style\n",
        "1 errors, 1 warnings while compiling bad.wad:ZSCRIPT\n",
    );
    let folded = report(Engine::Uzdoom, &outcome(Some(255_i32), false, output));
    assert!(!folded.ok, "a script error is not ok");
    assert_eq!(folded.exit_code, Some(255_i32), "the exit code");
    assert_eq!(folded.errors.len(), 1, "the error stands");
    assert_eq!(folded.warnings.len(), 1, "the warning stands");
    assert_eq!(folded.errors_omitted, 0, "nothing omitted");
    assert_eq!(folded.warnings_omitted, 0, "nothing omitted");
    assert_eq!(folded.next_steps.len(), 3, "the fix-and-recheck steps");
    assert!(
        folded.log_tail.contains("Unknown class"),
        "the tail shows it"
    );
}

#[test]
fn a_timeout_reports_timed_out_without_an_exit_code() {
    let folded = report(Engine::Uzdoom, &outcome(None, true, "partial\n"));
    assert!(!folded.ok, "a killed run is not ok");
    assert!(folded.timed_out, "the timeout flag");
    assert_eq!(folded.exit_code, None, "a killed child has no exit code");
    assert!(
        !folded.next_steps.is_empty(),
        "a failing check points at the fix"
    );
}

#[test]
fn an_abort_exit_is_not_ok_either() {
    let folded = report(Engine::Uzdoom, &outcome(Some(134_i32), false, "abort\n"));
    assert!(!folded.ok, "an abort is not the clean exit");
    assert!(folded.errors.is_empty(), "no message parses from the abort");
    assert!(
        !folded.next_steps.is_empty(),
        "the steps still point at the fix"
    );
}

#[test]
fn the_lists_are_capped_and_the_omissions_counted() {
    let mut output = String::new();
    for index in 0..150_u32 {
        writeln!(output, "bad.wad:ZSCRIPT, line {index}: error {index}")
            .expect("writing to a String cannot fail");
    }
    let folded = report(Engine::Uzdoom, &outcome(Some(255_i32), false, &output));
    assert_eq!(folded.errors.len(), 100, "the cap holds");
    assert_eq!(folded.errors_omitted, 50, "the rest is counted");
}

#[test]
fn the_log_tail_holds_the_last_forty_lines() {
    let mut output = String::new();
    for index in 0..100_u32 {
        writeln!(output, "line {index}").expect("writing to a String cannot fail");
    }
    let folded = report(Engine::Uzdoom, &outcome(Some(0_i32), false, &output));
    let lines: Vec<&str> = folded.log_tail.lines().collect();
    assert_eq!(lines.len(), 40, "the last forty lines");
    assert_eq!(lines.first(), Some(&"line 60"), "the window starts at 60");
    assert_eq!(lines.last(), Some(&"line 99"), "and ends at 99");
}

#[test]
fn the_timeout_fold_defaults_bounds_and_refuses_with_the_range() {
    assert_eq!(parse_timeout(None).expect("absent"), 60, "the default");
    assert_eq!(parse_timeout(Some(5)).expect("the floor"), 5, "five passes");
    assert_eq!(
        parse_timeout(Some(300)).expect("the ceiling"),
        300,
        "300 passes"
    );
    for bad in [4_u32, 301] {
        let error = parse_timeout(Some(bad)).expect_err("out of range");
        assert_eq!(error.code(), "invalid_argument", "the refusal code");
        assert_eq!(
            error.message(),
            format!("timeout_seconds {bad} is out of range: pass a value between 5 and 300"),
            "the message names the parameter and the range"
        );
    }
}

#[test]
fn cap_messages_keeps_the_first_hundred_and_counts_the_rest() {
    let messages: Vec<Message> = (0..120_u32)
        .map(|index| Message {
            severity: SEVERITY_ERROR,
            lump: None,
            line: Some(index),
            message: format!("message {index}"),
        })
        .collect();
    let (kept, omitted) = cap_messages(messages);
    assert_eq!(kept.len(), 100, "the cap holds");
    assert_eq!(omitted, 20, "the rest is counted");
}

#[test]
fn the_log_tail_and_steps_helpers_answer_their_edges() {
    assert_eq!(log_tail(""), "", "empty output has no tail");
    assert_eq!(log_tail("one\n"), "one", "one line stands whole");
    assert!(next_steps(true).is_empty(), "a passing check has no steps");
    assert_eq!(next_steps(false).len(), 3, "a failing check has the three");
}

/// Writes `body` as an executable `/bin/sh` script under `dir` and
/// returns its path.
#[cfg(unix)]
fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    let text = format!("#!/bin/sh\n{body}");
    std::fs::write(&path, text).expect("write the script");
    make_executable(&path);
    path
}

/// Gives `path` the executable bit, so the runner can exec it directly.
#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let mut permissions = std::fs::metadata(path)
        .expect("stat the script")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod the script");
}

/// A snapshot pointing at paths the canned scripts ignore: the scripts
/// never read them, so any path works.
fn snapshot() -> Snapshot {
    Snapshot {
        iwad: PathBuf::from("/nonexistent/game.wad"),
        resources: Vec::new(),
        working: empty_wad(),
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_canned_clean_engine_exits_57_and_reports_ok() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(dir.path(), "clean.sh", "echo done\nexit 57\n");
    let folded = run_check(Engine::Uzdoom, script, 10, &snapshot())
        .await
        .expect("the canned run happens");
    assert!(folded.ok, "exit 57 with no errors is ok");
    assert_eq!(folded.exit_code, Some(57_i32), "the script's exit code");
    assert!(!folded.timed_out, "the timeout did not fire");
    assert!(folded.errors.is_empty(), "no errors");
    assert!(folded.next_steps.is_empty(), "no steps");
}

#[cfg(unix)]
#[tokio::test]
async fn a_canned_failing_engine_reports_its_errors() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(
        dir.path(),
        "broken.sh",
        concat!(
            "echo 'badmap.wad:ZSCRIPT, line 2: bad property' >&2\n",
            "echo '1 errors, 0 warnings while compiling badmap.wad:ZSCRIPT' >&2\n",
            "exit 255\n",
        ),
    );
    let folded = run_check(Engine::Uzdoom, script, 10, &snapshot())
        .await
        .expect("the canned run happens");
    assert!(!folded.ok, "a script error is not ok");
    assert_eq!(folded.exit_code, Some(255_i32), "the script's exit code");
    assert_eq!(folded.errors.len(), 1, "the error parses");
    assert_eq!(
        folded.errors[0].lump.as_deref(),
        Some("ZSCRIPT"),
        "the file prefix is stripped"
    );
    assert_eq!(folded.errors_omitted, 0, "nothing omitted");
    assert_eq!(folded.next_steps.len(), 3, "the fix-and-recheck steps");
    assert!(
        folded.log_tail.contains("bad property"),
        "the tail shows it"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_hanging_engine_is_killed_at_the_timeout() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(dir.path(), "hang.sh", "exec sleep 300\n");
    let folded = run_check(Engine::Uzdoom, script, 1, &snapshot())
        .await
        .expect("the canned run happens");
    assert!(folded.timed_out, "the timeout fires");
    assert!(!folded.ok, "a killed run is not ok");
    assert_eq!(folded.exit_code, None, "a killed child has no exit code");
}
