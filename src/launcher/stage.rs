//! The shared file staging engine runs hand the port: the session's
//! working archive written into the run's work directory, and the
//! load-order file list that follows.
//!
//! The staging serves `check_with_engine` and every future engine run
//! alike. The working archive is serialized with [`Wad::to_bytes`] into
//! `<work_dir>/project.wad` — the session's original files are never
//! written — and the run's `-file` list is the resource layers in load
//! order, then the staged `project.wad`, but only when it holds lumps: an
//! empty working archive adds no entry, so an empty session still runs.

use std::path::{Path, PathBuf};

use alloc::format;
use alloc::vec::Vec;

use crate::error::CyberError;
use crate::wad::archive::Wad;

/// The file name the working archive is staged under inside the work
/// directory, and the name engine output keys the project's lumps by.
pub(crate) const PROJECT_WAD: &str = "project.wad";

/// Stages the working archive into `work_dir` and answers the file list
/// an engine run passes after `-file`: the `resources` in load order,
/// then the staged `project.wad` when it holds lumps.
///
/// # Errors
///
/// [`Wad::to_bytes`]' [`CyberError::LimitExceeded`] when the archive
/// does not fit the `WAD` format's fields, and [`CyberError::Io`] when
/// the staged file cannot be written.
pub(crate) fn stage_files(
    work_dir: &Path,
    resources: &[PathBuf],
    working: &Wad,
) -> Result<Vec<PathBuf>, CyberError> {
    let project = work_dir.join(PROJECT_WAD);
    let bytes = working.to_bytes()?;
    std::fs::write(&project, &bytes)
        .map_err(|error| CyberError::Io(format!("cannot stage {}: {error}", project.display())))?;
    let mut files = resources.to_vec();
    if !working.is_empty() {
        files.push(project);
    }
    Ok(files)
}
