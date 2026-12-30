//! The external engine launcher: finding, configuring and running the
//! user's own source-port program.
//!
//! Running a real engine — the script checks and real screenshots — is
//! optional: without a configured program everything else in the server
//! works, and callers get a clear error from [`find_program`]. The
//! runner lives in [`run`]: it spawns the program with a hard timeout
//! and an optional `stop_when` line trigger, kills it with `SIGKILL`
//! when either fires (`UZDoom` ignores `SIGTERM` while it shows an
//! error window), and returns everything it saw as a [`run::RunOutcome`].
//! Nothing is ever written to the server's stdout — that is the `MCP`
//! protocol channel.
//!
//! Two rules shape every caller of [`run::run`]:
//!
//! - **Never hold the session lock while running.** A port can run for
//!   the whole timeout; the session must stay free for `undo`,
//!   `render_topdown` and the other tools. Take the paths you need,
//!   drop the session guard, and only then run.
//! - **Every run carries the base arguments.** [`uzdoom_base`] is
//!   needed for every run, script checks included: without the
//!   offscreen `SDL` drivers `UZDoom` aborts with exit 134 on a machine
//!   with no display.
//!
//! The files a run passes ride `stage`: the working archive serialized
//! into the work directory and the load-order list built from it.

pub mod run;
pub mod stage;

use core::sync::atomic::{AtomicUsize, Ordering};

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use std::ffi::{OsStr, OsString};
use std::fs::DirBuilder;
use std::io;
use std::path::{Path, PathBuf};

use crate::engine::Engine;
use crate::error::CyberError;
use crate::named::Named as _;

/// The program names each engine is searched for under, keyed by
/// [`Engine`]: `UZDoom` answers to `uzdoom`, and an engine with no row
/// here (vanilla) has no external program at all. Adding a port later
/// means adding its row here, beside its [`crate::engine::Engine`]
/// variant and profile.
const ENGINE_PROGRAMS: &[(Engine, &[&str])] = &[(Engine::Uzdoom, &["uzdoom"])];

/// The program names `engine` is searched for under `PATH`; empty when
/// the engine has no external program.
fn program_names(engine: Engine) -> &'static [&'static str] {
    ENGINE_PROGRAMS
        .iter()
        .find_map(|row| (row.0 == engine).then_some(row.1))
        .unwrap_or(&[])
}

/// The environment variable that overrides the `PATH` search for
/// `engine`: `CYBERDEMON_ENGINE_UZDOOM` for `UZDoom`. The name is
/// built here so callers and tests never spell the variable by hand.
#[must_use]
#[inline]
pub fn configured_env_name(engine: Engine) -> String {
    format!("CYBERDEMON_ENGINE_{}", engine.name().to_ascii_uppercase())
}

/// The program path `engine` is configured with, read from the
/// environment: the thin wrapper callers hand to [`find_program`], so
/// the lookup itself needs no environment changes to be testable.
#[must_use]
#[inline]
pub fn configured_program(engine: Engine) -> Option<PathBuf> {
    std::env::var_os(configured_env_name(engine)).map(PathBuf::from)
}

/// The program path to run for `engine`.
///
/// `configured` is the value of the `CYBERDEMON_ENGINE_<NAME>`
/// environment variable ([`configured_env_name`], read through
/// [`configured_program`]): when set, it must be an absolute path to an
/// existing file. When unset, `PATH` is searched for the engine's
/// program names (`program_names`).
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] when `configured` is not an absolute
/// path to an existing file; [`CyberError::Unsupported`] when `engine`
/// has no external program; [`CyberError::NotFound`] with the install
/// instruction when the search finds nothing.
#[inline]
pub fn find_program(engine: Engine, configured: Option<&str>) -> Result<PathBuf, CyberError> {
    if let Some(text) = configured {
        return check_configured(engine, text);
    }
    let names = program_names(engine);
    if names.is_empty() {
        return Err(CyberError::Unsupported(format!(
            "the {} engine has no external program to launch",
            engine.label()
        )));
    }
    search_path(names, std::env::var_os("PATH").as_deref()).ok_or_else(|| not_found(engine))
}

/// The configured path as a runnable program: it must be absolute and
/// name an existing file, or the refusal says which rule broke.
fn check_configured(engine: Engine, text: &str) -> Result<PathBuf, CyberError> {
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return Err(CyberError::InvalidArgument(format!(
            "{text} is not an absolute path: give the full path to the {} program",
            engine.label()
        )));
    }
    if !path.is_file() {
        return Err(CyberError::InvalidArgument(format!(
            "{text} is not an existing file: check the {} program path",
            engine.label()
        )));
    }
    Ok(path)
}

/// The refusal for a `PATH` search that found nothing: the install
/// instruction, naming the engine's override variable so the caller
/// knows exactly what to set and where.
fn not_found(engine: Engine) -> CyberError {
    let env_name = configured_env_name(engine);
    CyberError::NotFound(format!("no {} program found on PATH", engine.label())).with_hint(format!(
        "install {}, or set {env_name} to its full path and restart the server",
        engine.label()
    ))
}

/// The first `names` entry found in the `PATH` value `path`, searched
/// directory by directory; `None` when nothing is found or `path` is
/// `None`.
fn search_path(names: &[&str], path: Option<&OsStr>) -> Option<PathBuf> {
    let searched = path?;
    names.iter().find_map(|name| {
        std::env::split_paths(searched)
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())
    })
}

/// A unique scratch directory under the system temp directory, removed
/// on drop: engine runs, script checks and screenshots write here, and
/// the drop removes only the directory the value created itself.
#[derive(Debug)]
pub struct WorkDir {
    /// The directory this value created, and the only one it removes.
    dir: PathBuf,
}

/// The name prefix every work directory carries.
const WORK_PREFIX: &str = "cyberdemon-";

/// How many counter values a creation tries before giving up.
const WORK_ATTEMPTS: usize = 1_000;

/// The counter handing out unique work-directory names in this process.
static WORK_COUNTER: AtomicUsize = AtomicUsize::new(0);

impl WorkDir {
    /// Creates a fresh directory `temp_dir()/cyberdemon-<pid>-<counter>`,
    /// trying the next counter value when a name is already taken.
    ///
    /// # Errors
    ///
    /// [`CyberError::Io`] when a directory cannot be created for a
    /// reason other than a taken name; [`CyberError::Internal`] when no
    /// name comes free within `WORK_ATTEMPTS`.
    #[inline]
    pub fn create() -> Result<Self, CyberError> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _attempt in 0..WORK_ATTEMPTS {
            let counter = WORK_COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir = base.join(format!("{WORK_PREFIX}{pid}-{counter}"));
            match DirBuilder::new().create(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(work_dir_error(&dir, &error)),
            }
        }
        Err(CyberError::Internal(format!(
            "no free work-directory name after {WORK_ATTEMPTS} attempts"
        )))
    }

    /// The directory's path.
    #[must_use]
    #[inline]
    pub fn path(&self) -> &Path {
        &self.dir
    }
}

/// The `Io` refusal for a work directory that could not be created,
/// naming the directory and the filesystem error.
fn work_dir_error(dir: &Path, error: &io::Error) -> CyberError {
    CyberError::Io(format!("cannot create work dir {}: {error}", dir.display()))
}

impl Drop for WorkDir {
    /// Removes the directory this value created — and only that one:
    /// the path is the directory [`WorkDir::create`] made itself, so no
    /// other directory can be caught in the removal. A failure to
    /// remove is harmless — the scratch directory is temporary by
    /// contract — and `Drop` cannot report.
    #[inline]
    fn drop(&mut self) {
        let removal = std::fs::remove_dir_all(&self.dir);
        drop(removal);
    }
}

/// What every `UZDoom` run carries into a [`run::RunRequest`]: the
/// arguments, the environment to add and the variable names to remove.
type UzdoomBase = (Vec<OsString>, Vec<(String, String)>, Vec<String>);

/// The arguments, environment and unset variables every `UZDoom` run
/// needs, script checks included: without the offscreen `SDL` drivers
/// `UZDoom` aborts with exit 134 on a machine with no display.
///
/// `dir` is the run's work directory: the config file lives inside it,
/// and the savedir is the directory itself. `iwad` is the game archive;
/// `files` are the extra resource files, passed as one `-file` list
/// when there are any. The return feeds [`run::RunRequest`] directly.
#[must_use]
#[inline]
pub fn uzdoom_base(dir: &Path, iwad: &Path, files: &[PathBuf]) -> UzdoomBase {
    let mut args = vec![
        OsString::from("-nosound"),
        OsString::from("-config"),
        dir.join("engine.ini").as_os_str().to_owned(),
        OsString::from("-savedir"),
        dir.as_os_str().to_owned(),
        OsString::from("-iwad"),
        iwad.as_os_str().to_owned(),
    ];
    if !files.is_empty() {
        args.push(OsString::from("-file"));
        args.extend(files.iter().map(|file| file.as_os_str().to_owned()));
    }
    let env = vec![
        ("SDL_VIDEODRIVER".to_owned(), "offscreen".to_owned()),
        ("SDL_VIDEO_DRIVER".to_owned(), "offscreen".to_owned()),
        ("SDL_AUDIODRIVER".to_owned(), "dummy".to_owned()),
    ];
    let unset = vec!["DISPLAY".to_owned(), "WAYLAND_DISPLAY".to_owned()];
    (args, env, unset)
}

#[cfg(test)]
mod tests;
