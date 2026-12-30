//! The engine check tool: [`Cyberdemon::check_with_engine`], the optional
//! compile of the project's scripts and definitions in the user's own
//! `UZDoom`.
//!
//! Only `UZDoom` can say for sure whether `ZScript`, DECORATE and
//! definition lumps are right, so the tool runs the user's own port over
//! the session and returns its errors. The run is optional: without a
//! configured program everything else in the server works, and the call
//! refuses with a clear error. The flow is two-stage so the session lock
//! never spans a port run (see [`crate::launcher`]):
//!
//! 1. under the lock, the engine guard ([`require_capability`] with
//!    [`Capability::Launcher`]) and the snapshot — the IWAD path, the
//!    resource paths and a clone of the working archive; no IWAD refuses
//!    with a conflict pointing at `open_iwad`, while an empty session
//!    still runs;
//! 2. outside the lock, [`stage`] writes the working archive to
//!    `<WorkDir>/project.wad`, the run carries the `UZDoom` base
//!    arguments plus `-norun -errorlog`, and the captured output is
//!    parsed by [`parse`].
//!
//! The result answers `ok` (exit 57 — `1337 & 0xFF`, the clean `-norun`
//! code — and no errors), the parsed error and warning rows capped at
//! 100 each with the omitted counts, the log tail and the fix-and-recheck
//! steps. A failed check is a successful call with `ok: false`; only a
//! missing program, no IWAD or an IO failure is an error. The unit tests
//! live in `tests.rs`.

mod parse;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use core::time::Duration;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{ErrorData, tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{Capability, Engine};
use crate::error::CyberError;
use crate::launcher::run::{self, RunOutcome};
use crate::launcher::{WorkDir, configured_program, find_program, stage, uzdoom_base};
use crate::server::Cyberdemon;
use crate::session::LayerRole;
use crate::state::AppState;
use crate::tools::engine_check::parse::{
    Message, SEVERITY_ERROR, SEVERITY_WARNING, parse_messages,
};
use crate::tools::engines::require_capability;
use crate::tools::reply;
use crate::wad::archive::Wad;

/// The exit code a clean `-norun` compile ends with: `UZDoom` exits
/// `1337 & 0xFF`, which is 57.
const CLEAN_EXIT: i32 = 57;

/// The timeout a check waits with when the call gives none: script
/// compiles usually take 10 to 20 seconds.
const DEFAULT_TIMEOUT_SECONDS: u32 = 60;

/// The lowest timeout the wire accepts.
const MIN_TIMEOUT_SECONDS: u32 = 5;

/// The highest timeout the wire accepts.
const MAX_TIMEOUT_SECONDS: u32 = 300;

/// How many messages each result list carries before the rest is only
/// counted in the omitted field.
const LIST_CAP: usize = 100;

/// How many output lines the result's `log_tail` keeps.
const LOG_TAIL_LINES: usize = 40;

/// The errorlog file the run points `-errorlog` at. The file itself may
/// never be created, so the captured output is what gets parsed.
const ERROR_LOG: &str = "errors.txt";

/// The steps a failed check reports in `next_steps`.
const FAILURE_STEPS: [&str; 3] = [
    "read the lump with get_lump",
    "fix it with edit_zscript or edit_decorate",
    "run the check again",
];

/// Arguments for [`Cyberdemon::check_with_engine`].
#[derive(Debug, Deserialize, JsonSchema)]
struct CheckParams {
    /// The engine to run the check with: `"uzdoom"`, matched
    /// case-insensitively. Defaults to the session's engine; a session
    /// on `vanilla` refuses.
    engine: Option<String>,
    /// How long to wait for the engine before killing it, in seconds
    /// (default 60, range 5 to 300). A script check usually takes 10 to
    /// 20 seconds.
    timeout_seconds: Option<u32>,
}

/// Structured result of [`Cyberdemon::check_with_engine`].
#[derive(Debug, Serialize)]
struct CheckReport {
    /// The engine the check ran against.
    engine: Engine,
    /// Whether the engine accepted the project: [`CLEAN_EXIT`] and no
    /// errors.
    ok: bool,
    /// The engine's exit code, `null` when it was killed.
    exit_code: Option<i32>,
    /// Whether the timeout fired and killed the engine.
    timed_out: bool,
    /// How long the run took, in milliseconds.
    elapsed_ms: u64,
    /// The parsed error messages, capped at [`LIST_CAP`].
    errors: Vec<Message>,
    /// How many error messages were left out past the cap.
    errors_omitted: usize,
    /// The parsed warning messages, capped at [`LIST_CAP`].
    warnings: Vec<Message>,
    /// How many warning messages were left out past the cap.
    warnings_omitted: usize,
    /// The engine output's last [`LOG_TAIL_LINES`] lines.
    log_tail: String,
    /// The fix-and-recheck steps, empty when the check passed.
    next_steps: Vec<String>,
}

/// What the session lock hands the run: the archive paths and a clone of
/// the working archive, snapshotted together so the engine never reads a
/// session that moved under it.
struct Snapshot {
    /// The IWAD layer's file path.
    iwad: PathBuf,
    /// The resource layers' file paths, in load order.
    resources: Vec<PathBuf>,
    /// The working archive, cloned under the lock.
    working: Wad,
}

/// The validated `timeout_seconds`: the default when unset, else the
/// given value, which must sit between the minimum and maximum timeout
/// or the call refuses naming the parameter and the range.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] outside the range.
fn parse_timeout(value: Option<u32>) -> Result<u32, CyberError> {
    let Some(seconds) = value else {
        return Ok(DEFAULT_TIMEOUT_SECONDS);
    };
    if (MIN_TIMEOUT_SECONDS..=MAX_TIMEOUT_SECONDS).contains(&seconds) {
        return Ok(seconds);
    }
    Err(CyberError::InvalidArgument(format!(
        "timeout_seconds {seconds} is out of range: pass a value between \
         {MIN_TIMEOUT_SECONDS} and {MAX_TIMEOUT_SECONDS}"
    )))
}

/// The engine guard and the session snapshot, both under the session
/// lock: the guard refuses a session whose engine lacks
/// [`Capability::Launcher`], and the snapshot takes the IWAD path, the
/// resource paths and a clone of the working archive. An empty session
/// still runs; no IWAD refuses.
///
/// # Errors
///
/// [`require_capability`]'s refusal, and [`CyberError::Conflict`] naming
/// the missing base game with the `open_iwad` hint when no IWAD is
/// loaded.
fn snapshot(state: &AppState, engine: Option<&str>) -> Result<(Engine, Snapshot), CyberError> {
    state.with_session(|session| {
        let target = require_capability(session, engine, Capability::Launcher)?;
        let iwad = session
            .iwad()
            .map(|layer| layer.path.clone())
            .ok_or_else(|| {
                CyberError::Conflict(
                    "no IWAD is loaded, so the engine has no base game to run against".to_owned(),
                )
                .with_hint("open a base game archive first with open_iwad")
            })?;
        let resources = session
            .layers()
            .iter()
            .filter(|layer| layer.role == LayerRole::Resource)
            .map(|layer| layer.path.clone())
            .collect();
        Ok((
            target,
            Snapshot {
                iwad,
                resources,
                working: session.working().clone(),
            },
        ))
    })
}

/// The engine's program: the configured path when the environment names
/// one ([`configured_program`]), else the `PATH` search.
///
/// # Errors
///
/// [`find_program`]'s [`CyberError::NotFound`] when nothing is found,
/// and its [`CyberError::InvalidArgument`] for a configured path that is
/// not an absolute path to an existing file.
fn find_engine_program(engine: Engine) -> Result<PathBuf, CyberError> {
    let configured = configured_program(engine);
    let text = configured.as_deref().and_then(Path::to_str);
    find_program(engine, text)
}

/// The tool's run: validates the timeout, takes the guard and the
/// snapshot under the lock, finds the engine program, and runs the check
/// outside the lock.
///
/// # Errors
///
/// [`parse_timeout`], [`snapshot`] and [`find_engine_program`]'s errors
/// — the missing program, the missing IWAD — and whatever
/// [`run_check`] reports.
async fn check_run(state: &AppState, args: &CheckParams) -> Result<CheckReport, CyberError> {
    let timeout_seconds = parse_timeout(args.timeout_seconds)?;
    let (engine, snapshot) = snapshot(state, args.engine.as_deref())?;
    let program = find_engine_program(engine)?;
    run_check(engine, program, timeout_seconds, &snapshot).await
}

/// Runs the engine over the snapshot: stages the files into a fresh work
/// directory, carries the `UZDoom` base arguments plus
/// `-norun -errorlog`, and folds the outcome into the report. The
/// program is a parameter so the tests can drive the run with canned
/// `/bin/sh` scripts.
///
/// # Errors
///
/// [`WorkDir::create`]'s errors, [`stage::stage_files`]'s errors and
/// [`run::run`]'s [`CyberError::Io`] for a program that cannot launch.
async fn run_check(
    engine: Engine,
    program: PathBuf,
    timeout_seconds: u32,
    snapshot: &Snapshot,
) -> Result<CheckReport, CyberError> {
    let work = WorkDir::create()?;
    let files = stage::stage_files(work.path(), &snapshot.resources, &snapshot.working)?;
    let (mut args, env, unset) = uzdoom_base(work.path(), &snapshot.iwad, &files);
    push_check_args(&mut args, work.path());
    let outcome = run::run(run::RunRequest {
        program,
        args,
        env,
        unset,
        dir: work.path().to_path_buf(),
        timeout: Duration::from_secs(u64::from(timeout_seconds)),
        stop_when: None,
    })
    .await?;
    Ok(report(engine, &outcome))
}

/// Appends the check's own arguments: `-norun` and the errorlog path
/// inside the work directory.
fn push_check_args(args: &mut Vec<OsString>, work_dir: &Path) {
    args.push(OsString::from("-norun"));
    args.push(OsString::from("-errorlog"));
    args.push(work_dir.join(ERROR_LOG).as_os_str().to_owned());
}

/// The check's answer folded out of one run: the parsed messages split
/// by severity and capped, the exit facts and the fix-and-recheck steps.
fn report(engine: Engine, outcome: &RunOutcome) -> CheckReport {
    let messages = parse_messages(&outcome.output);
    let errors = cap_messages(severity_rows(&messages, SEVERITY_ERROR));
    let warnings = cap_messages(severity_rows(&messages, SEVERITY_WARNING));
    let ok = outcome.exit == Some(CLEAN_EXIT) && errors.0.is_empty();
    CheckReport {
        engine,
        ok,
        exit_code: outcome.exit,
        timed_out: outcome.timed_out,
        elapsed_ms: outcome.elapsed_ms,
        errors: errors.0,
        errors_omitted: errors.1,
        warnings: warnings.0,
        warnings_omitted: warnings.1,
        log_tail: log_tail(&outcome.output),
        next_steps: next_steps(ok),
    }
}

/// The messages carrying `severity`, in order.
fn severity_rows(messages: &[Message], severity: &str) -> Vec<Message> {
    messages
        .iter()
        .filter(|message| message.severity == severity)
        .cloned()
        .collect()
}

/// The first [`LIST_CAP`] messages of `messages` and how many were left
/// out past the cap.
fn cap_messages(messages: Vec<Message>) -> (Vec<Message>, usize) {
    let total = messages.len();
    let kept: Vec<Message> = messages.into_iter().take(LIST_CAP).collect();
    let omitted = total.saturating_sub(kept.len());
    (kept, omitted)
}

/// The output's last [`LOG_TAIL_LINES`] lines, joined with newlines.
fn log_tail(output: &str) -> String {
    let lines: Vec<&str> = output.lines().collect();
    let start = lines.len().saturating_sub(LOG_TAIL_LINES);
    let (_, tail) = lines.split_at(start);
    tail.join("\n")
}

/// The fix-and-recheck steps a failed check points at; a passing check
/// needs no next step.
fn next_steps(ok: bool) -> Vec<String> {
    if ok {
        return Vec::new();
    }
    FAILURE_STEPS.iter().copied().map(str::to_owned).collect()
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "rmcp's documented multi-group layout needs one #[tool_router] impl block per group"
)]
#[tool_router(router = engine_check_router, vis = "pub(crate)")]
impl Cyberdemon {
    /// Compiles the project's scripts and definitions in the user's own
    /// `UZDoom` and reports what the port says.
    #[tool(
        description = "[UZDoom] Compiles the session's ZScript, DECORATE and definition lumps in the user's own UZDoom and returns its errors and warnings. Optional: needs a UZDoom program, found through CYBERDEMON_ENGINE_UZDOOM or PATH. Runs -norun over the IWAD, the resource layers and the working archive; usually takes 10 to 20 seconds. A failed check is a successful call reporting ok false, with the parsed messages, the log tail and next_steps."
    )]
    async fn check_with_engine(
        &self,
        Parameters(args): Parameters<CheckParams>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(check_run(self.state(), &args).await)
    }
}
