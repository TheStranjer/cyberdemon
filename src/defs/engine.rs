//! Engine overlays for the definition tables: the per-port rows that
//! extend a game's tables without ever touching them.
//!
//! `UZDoom` adds linedef specials the `Hexen` table does not know, so
//! [`hexen_specials_for`] folds the rows of every engine in an
//! [`Engine::lineage`] into the `Hexen` specials and answers the merged
//! table sorted by number. The rows live under `data/engines/<name>/` and
//! parse once behind a `LazyLock` like the game tables do; a broken
//! overlay is a build bug reported as [`CyberError::Internal`], never a
//! panic. These specials apply to `Hexen`-family maps only: the overlay
//! never mixes into the `Doom`-family tables.
//!
//! [`Engine::lineage`]: crate::engine::Engine::lineage

use std::sync::LazyLock;

use alloc::vec::Vec;

use crate::defs::registry::{DefinitionTables, Definitions, hexen_specials};
use crate::defs::table::{SpecialDef, parse_special_table};
use crate::defs::tsv::embedded;
use crate::engine::Engine;
use crate::error::CyberError;
use crate::named::Named as _;
use crate::wad::game::Game;

/// The `UZDoom` linedef-special overlay, compiled into the binary from
/// `data/engines/uzdoom/specials.tsv`. Its rows name their script
/// arguments and the `zdoom` game column; the engine itself is stamped on
/// each row at parse time.
pub(crate) const UZDOOM_SPECIALS_TSV: &str = include_str!("../../data/engines/uzdoom/specials.tsv");

/// The parsed [`UZDOOM_SPECIALS_TSV`] in file order, every row stamped
/// with its engine, under the same broken-data policy as the game tables.
static UZDOOM_SPECIALS: LazyLock<Result<Vec<SpecialDef>, String>> = LazyLock::new(|| {
    parse_special_table(UZDOOM_SPECIALS_TSV).map(|rows| {
        rows.into_iter()
            .map(|row| SpecialDef {
                engine: Some(Engine::Uzdoom),
                ..row
            })
            .collect()
    })
});

/// The linedef-special rows `engine` adds to the game tables, empty for
/// an engine that ships no overlay table.
///
/// # Errors
///
/// [`embedded`]'s [`CyberError::Internal`] for malformed embedded data.
#[inline]
pub fn engine_specials(engine: Engine) -> Result<&'static [SpecialDef], CyberError> {
    match engine {
        Engine::Vanilla => Ok(&[]),
        Engine::Uzdoom => Ok(embedded(&UZDOOM_SPECIALS, "uzdoom special table")?.as_slice()),
    }
}

/// The `Hexen` linedef specials overlaid with the rows of every engine in
/// `engine`'s lineage, sorted by special number.
///
/// The merged table serves `Hexen`-family maps only; the `Doom`-family
/// tables never take the overlay rows. A number the base table and every
/// overlay row share keeps its first row, exactly as a [`Definitions`]
/// index answers.
///
/// # Errors
///
/// [`embedded`]'s [`CyberError::Internal`] for malformed embedded data.
#[inline]
pub fn hexen_specials_for(engine: Engine) -> Result<Definitions, CyberError> {
    let mut rows = hexen_specials()?;
    for ancestor in engine.lineage() {
        rows.extend(engine_specials(ancestor)?.iter().cloned());
    }
    rows.sort_by_key(|row| row.number);
    Ok(Definitions::new(
        Game::Hexen,
        DefinitionTables {
            specials: rows,
            ..DefinitionTables::default()
        },
    ))
}

/// The engine whose overlay table knows special `number`, with its row.
///
/// The lookup warning and the validation message name it when the table a
/// call consulted lacks the number. Callers ask only after the table they
/// folded over the engine they target lacks it, so an engine that overlay
/// folds in can never answer here.
#[must_use]
#[inline]
pub fn engine_special_owner(number: u32) -> Option<(Engine, &'static SpecialDef)> {
    Engine::ALL.iter().copied().find_map(|owner| {
        let rows = engine_specials(owner).ok()?;
        rows.iter()
            .find(|row| row.number == number)
            .map(|row| (owner, row))
    })
}

#[cfg(test)]
mod tests;
