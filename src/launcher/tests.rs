//! The launcher's unit tests: the pure halves — the override variable
//! name, the program-name table, `find_program`'s configured-path
//! rules, the `PATH` search, `uzdoom_base`, `WorkDir`, the capped
//! output and the ANSI stripper — plus, on unix, the process runner
//! driven by small executable `/bin/sh` scripts written into a temp
//! directory: normal exit codes, stderr capture, timeout and `stop_when`
//! kills (`SIGKILL`, so a `TERM` trap does not save the child), the
//! output cap and the work directory's removal. No `UZDoom` exists in the
//! test environment, so every process test runs a script instead.

use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::time::Instant;

#[cfg(unix)]
use core::time::Duration;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::run::{Cap, TRUNCATION_MARKER, strip_ansi};
#[cfg(unix)]
use super::run::{RunOutcome, RunRequest, StopWhen, run};
use super::{
    WorkDir, configured_env_name, find_program, not_found, program_names, search_path, uzdoom_base,
};
use crate::engine::Engine;

#[test]
fn the_configured_env_variable_is_named_after_the_engine() {
    assert_eq!(
        configured_env_name(Engine::Uzdoom),
        "CYBERDEMON_ENGINE_UZDOOM",
        "uzdoom's override variable"
    );
    assert_eq!(
        configured_env_name(Engine::Vanilla),
        "CYBERDEMON_ENGINE_VANILLA",
        "vanilla's override variable"
    );
}

#[test]
fn the_program_name_table_keys_each_engine_to_its_programs() {
    assert_eq!(
        program_names(Engine::Uzdoom),
        ["uzdoom"],
        "uzdoom's program name"
    );
    assert!(
        program_names(Engine::Vanilla).is_empty(),
        "vanilla has no external program"
    );
}

#[test]
fn find_program_takes_a_configured_absolute_path_to_an_existing_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let program = dir.path().join("myuzdoom");
    std::fs::write(&program, b"#!/bin/sh\n").expect("write the program");
    let text = program.to_string_lossy().into_owned();
    let found = find_program(Engine::Uzdoom, Some(&text)).expect("the configured path");
    assert_eq!(found, program, "the configured file is returned");
}

#[test]
fn find_program_refuses_a_configured_path_that_is_not_an_existing_file() {
    let relative =
        find_program(Engine::Uzdoom, Some("uzdoom")).expect_err("a relative path is refused");
    assert!(
        relative.is_invalid_argument(),
        "a relative path is refused: {relative:?}"
    );
    let missing = find_program(Engine::Uzdoom, Some("/definitely/not/a/program/uzdoom"))
        .expect_err("a missing absolute path is refused");
    assert!(
        missing.is_invalid_argument(),
        "a missing absolute path is refused: {missing:?}"
    );
    let dir = tempfile::tempdir().expect("temp dir");
    let directory_text = dir.path().to_string_lossy().into_owned();
    let as_directory =
        find_program(Engine::Uzdoom, Some(&directory_text)).expect_err("a directory is not a file");
    assert!(
        as_directory.is_invalid_argument(),
        "a directory is not a file: {as_directory:?}"
    );
}

#[test]
fn find_program_refuses_vanilla_which_has_no_external_program() {
    let error = find_program(Engine::Vanilla, None).expect_err("vanilla has no program");
    assert_eq!(error.code(), "unsupported", "the refusal code");
}

#[test]
fn the_not_found_refusal_names_the_install_and_the_override_variable() {
    let error = not_found(Engine::Uzdoom);
    assert_eq!(error.code(), "not_found", "the refusal code");
    let hint = error.hint();
    assert!(
        hint.contains("install UZDoom"),
        "the hint says how to install: {hint}"
    );
    assert!(
        hint.contains("CYBERDEMON_ENGINE_UZDOOM"),
        "the hint names the override variable: {hint}"
    );
}

#[test]
fn search_path_finds_the_first_program_on_the_path() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fake = dir.path().join("uzdoom");
    std::fs::write(&fake, b"").expect("write the fake program");
    let found = search_path(&["uzdoom"], Some(dir.path().as_os_str()));
    assert_eq!(
        found.as_deref(),
        Some(fake.as_path()),
        "the first match wins"
    );
    let missing = search_path(&["no-such-program-xyz"], Some(dir.path().as_os_str()));
    assert_eq!(missing, None, "an absent name is not found");
    let no_path = search_path(&["uzdoom"], None);
    assert_eq!(no_path, None, "no PATH means nothing is found");
}

#[test]
fn uzdoom_base_builds_the_arguments_env_and_unset() {
    let dir = Path::new("/w");
    let iwad = Path::new("/i.wad");
    let files = vec![PathBuf::from("/a.pk3"), PathBuf::from("/b.pk3")];
    let (args, env, unset) = uzdoom_base(dir, iwad, &files);
    let text: Vec<String> = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        text,
        vec![
            "-nosound",
            "-config",
            "/w/engine.ini",
            "-savedir",
            "/w",
            "-iwad",
            "/i.wad",
            "-file",
            "/a.pk3",
            "/b.pk3",
        ],
        "the base arguments, then the -file list"
    );
    assert_eq!(
        env,
        vec![
            ("SDL_VIDEODRIVER".to_owned(), "offscreen".to_owned()),
            ("SDL_VIDEO_DRIVER".to_owned(), "offscreen".to_owned()),
            ("SDL_AUDIODRIVER".to_owned(), "dummy".to_owned()),
        ],
        "the offscreen SDL environment every run needs"
    );
    assert_eq!(
        unset,
        vec!["DISPLAY".to_owned(), "WAYLAND_DISPLAY".to_owned()],
        "the display variables every run removes"
    );
}

#[test]
fn uzdoom_base_omits_the_file_argument_without_files() {
    let (args, env, unset) = uzdoom_base(Path::new("/w"), Path::new("/i.wad"), &[]);
    let text: Vec<String> = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        text,
        vec![
            "-nosound",
            "-config",
            "/w/engine.ini",
            "-savedir",
            "/w",
            "-iwad",
            "/i.wad",
        ],
        "no -file list without files"
    );
    assert_eq!(env.len(), 3, "the environment stands");
    assert_eq!(unset.len(), 2, "the unset list stands");
}

#[test]
fn a_work_directory_is_unique_and_gone_after_drop() {
    let pid = std::process::id();
    let first = WorkDir::create().expect("the first work dir");
    let first_path = first.path().to_path_buf();
    assert!(first_path.is_dir(), "the directory exists");
    assert!(
        first_path.starts_with(std::env::temp_dir()),
        "under the temp dir: {}",
        first_path.display()
    );
    let name = first_path
        .file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned();
    assert!(
        name.starts_with(&format!("cyberdemon-{pid}-")),
        "the name carries the prefix and the pid: {name}"
    );
    let second = WorkDir::create().expect("the second work dir");
    assert_ne!(
        first_path,
        second.path().to_path_buf(),
        "the names are unique"
    );
    drop(first);
    assert!(
        !first_path.exists(),
        "the first directory is gone after drop"
    );
    assert!(second.path().exists(), "the second directory stands");
}

#[test]
fn the_cap_keeps_the_first_and_last_halves_and_marks_dropped_bytes() {
    let mut small = Cap::new(64);
    small.push_line(b"first\n");
    assert_eq!(small.finish(), "first\n", "under the cap everything stands");

    let mut big = Cap::new(64);
    for index in 0..100_usize {
        big.push_line(format!("line-{index:03}\n").as_bytes());
    }
    let text = big.finish();
    assert!(text.starts_with("line-000\n"), "the head is kept");
    assert!(text.ends_with("line-099\n"), "the last bytes are kept");
    assert!(
        text.contains(TRUNCATION_MARKER),
        "the marker line is there: {text}"
    );
}

#[test]
fn strip_ansi_removes_whole_sequences_and_keeps_the_rest() {
    let coloured = strip_ansi(b"pre \x1b[31mmid\x1b[0m post");
    assert_eq!(coloured, b"pre mid post", "whole sequences are removed");
    let lone = strip_ansi(b"a\x1bb");
    assert_eq!(lone, b"a\x1bb", "a lone ESC stands");
    let open = strip_ansi(b"a\x1b[31");
    assert_eq!(open, b"a\x1b[31", "an incomplete sequence stands");
    let other = strip_ansi(b"\x1b]0;title\x07bell");
    assert_eq!(
        other, b"\x1b]0;title\x07bell",
        "a non-CSI escape stands: only ESC [ ... letter is removed"
    );
}

/// Writes `body` as an executable `/bin/sh` script under `dir`, named
/// `name`, and returns its path.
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

/// Runs `script` through the runner from a fresh [`WorkDir`], falling
/// back to `/bin/sh script` when a freshly written script cannot be
/// exec'd directly ("text file busy" on some filesystems).
#[cfg(unix)]
async fn run_script(script: &Path, timeout: Duration, stop_when: Option<StopWhen>) -> RunOutcome {
    let work = WorkDir::create().expect("the work dir");
    let direct = run(RunRequest {
        program: script.to_path_buf(),
        args: Vec::new(),
        env: Vec::new(),
        unset: Vec::new(),
        dir: work.path().to_path_buf(),
        timeout,
        stop_when,
    })
    .await;
    match direct {
        Ok(outcome) => outcome,
        Err(_error) => run(RunRequest {
            program: PathBuf::from("/bin/sh"),
            args: vec![script.as_os_str().to_owned()],
            env: Vec::new(),
            unset: Vec::new(),
            dir: work.path().to_path_buf(),
            timeout,
            stop_when,
        })
        .await
        .expect("the script runs through /bin/sh"),
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_script_runs_and_its_exit_code_and_stderr_come_back() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(dir.path(), "exit3.sh", "echo out\necho err >&2\nexit 3\n");
    let outcome = run_script(&script, Duration::from_secs(10), None).await;
    assert_eq!(outcome.exit, Some(3_i32), "the script's exit code");
    assert!(!outcome.timed_out, "the timeout did not fire");
    assert!(!outcome.stopped, "no stop predicate ran");
    assert!(
        outcome.output.contains("out"),
        "stdout is captured: {}",
        outcome.output
    );
    assert!(
        outcome.output.contains("err"),
        "stderr is captured: {}",
        outcome.output
    );
    assert!(outcome.elapsed_ms < 10_000, "elapsed is recorded");
}

#[cfg(unix)]
#[tokio::test]
async fn an_endless_script_is_killed_within_its_timeout() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(dir.path(), "endless.sh", "exec sleep 300\n");
    let started = Instant::now();
    let outcome = run_script(&script, Duration::from_secs(1), None).await;
    assert!(outcome.timed_out, "the timeout fired");
    assert_eq!(outcome.exit, None, "a killed child has no exit code");
    assert!(!outcome.stopped, "no stop predicate ran");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the kill lands soon after the timeout"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_script_trapping_term_is_still_killed_by_stop_when() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(
        dir.path(),
        "trap.sh",
        "trap '' TERM\necho ready\nwhile :; do sleep 1; done\n",
    );
    let outcome = run_script(
        &script,
        Duration::from_secs(5),
        Some(|line: &str| line == "ready"),
    )
    .await;
    assert!(outcome.stopped, "stop_when fired");
    assert!(!outcome.timed_out, "the timeout did not fire");
    assert_eq!(outcome.exit, None, "SIGKILL leaves no exit code");
    assert!(
        outcome.output.contains("ready"),
        "the line that stopped it is captured: {}",
        outcome.output
    );
}

#[cfg(unix)]
#[tokio::test]
async fn stop_when_stops_the_run_early() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(
        dir.path(),
        "lines.sh",
        "echo first\necho second\nexec sleep 300\n",
    );
    let started = Instant::now();
    let outcome = run_script(
        &script,
        Duration::from_secs(30),
        Some(|line: &str| line == "second"),
    )
    .await;
    assert!(outcome.stopped, "stop_when fired on the second line");
    assert!(!outcome.timed_out, "well inside the timeout");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the run stopped early, not at the timeout"
    );
    assert_eq!(outcome.exit, None, "killed, no exit code");
    assert!(
        outcome.output.contains("first"),
        "lines before the stop are kept: {}",
        outcome.output
    );
}

#[cfg(unix)]
#[tokio::test]
async fn the_output_cap_keeps_the_first_and_last_halves_with_a_marker() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(
        dir.path(),
        "flood.sh",
        "i=0\nwhile [ \"$i\" -lt 20000 ]; do\n  echo line-$i-0123456789abcdefghij\n  i=$((i + 1))\ndone\n",
    );
    let outcome = run_script(&script, Duration::from_secs(30), None).await;
    assert_eq!(outcome.exit, Some(0_i32), "the flood script completes");
    assert!(
        outcome.output.starts_with("line-0-"),
        "the first bytes are kept"
    );
    assert!(
        outcome.output.ends_with("0123456789abcdefghij\n"),
        "the last bytes are kept"
    );
    assert!(
        outcome.output.contains(TRUNCATION_MARKER),
        "the marker line is there"
    );
    assert!(
        outcome.output.len() < 300_000,
        "the output stays near the cap, not the full flood: {} bytes",
        outcome.output.len()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn ansi_escapes_are_stripped_from_the_output() {
    let dir = tempfile::tempdir().expect("temp dir");
    let script = write_script(
        dir.path(),
        "color.sh",
        "printf '\\033[31mred\\033[0m\\nplain\\n'\n",
    );
    let outcome = run_script(&script, Duration::from_secs(10), None).await;
    assert_eq!(outcome.exit, Some(0_i32), "the script completes");
    assert!(
        outcome.output.contains("red"),
        "the text stands: {}",
        outcome.output
    );
    assert!(outcome.output.contains("plain"), "the second line stands");
    assert!(
        !outcome.output.contains('\u{1b}'),
        "no escape byte survives: {:?}",
        outcome.output
    );
}
