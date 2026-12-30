//! Engine overlays for the definition tables: the per-port rows that
//! extend a game's tables without ever touching them.
//!
//! `UZDoom` adds linedef specials the `Hexen` table does not know, so
//! [`hexen_specials_for`] folds the rows of every engine in an
//! [`Engine::lineage`] into the `Hexen` specials and answers the merged
//! table sorted by number. `UZDoom` also adds editor things — cameras,
//! dynamic lights, slope makers, map spots and ambient sounds — to
//! every game, so [`overlay_engine_things`] folds those rows into a
//! game's thing table: the game's own row of a number stays, and the
//! custom-definition overlay runs after and wins over both. The rows
//! live under `data/engines/<name>/` and parse once behind a `LazyLock`
//! like the game tables do; a broken overlay is a build bug reported as
//! [`CyberError::Internal`], never a panic. The special overlay applies
//! to `Hexen`-family maps only: it never mixes into the `Doom`-family
//! tables.
//!
//! [`Engine::lineage`]: crate::engine::Engine::lineage

use std::sync::LazyLock;

use alloc::vec::Vec;

use crate::defs::registry::{DefinitionTables, Definitions, definitions_for, hexen_specials};
use crate::defs::table::{SpecialDef, ThingDef, parse_special_table, parse_thing_table};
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

/// The `UZDoom` thing overlay, compiled into the binary from
/// `data/engines/uzdoom/things.tsv`: the placeable things `UZDoom` adds
/// to every game — slopes, cameras, portals, polyobjects, bridges, map
/// spots, effects, sector actions, sounds and dynamic lights. Every row
/// names the `zdoom` game column (every game) and carries a `-` sprite
/// and frame, the marker the editors draw for them; the engine itself is
/// stamped on each row at parse time.
pub(crate) const UZDOOM_THINGS_TSV: &str = include_str!("../../data/engines/uzdoom/things.tsv");

/// The parsed [`UZDOOM_THINGS_TSV`] in file order, every row stamped
/// with its engine, under the same broken-data policy as the game tables.
static UZDOOM_THINGS: LazyLock<Result<Vec<ThingDef>, String>> = LazyLock::new(|| {
    parse_thing_table(UZDOOM_THINGS_TSV).map(|rows| {
        rows.into_iter()
            .map(|row| ThingDef {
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

/// The thing rows `engine` adds to the game tables, empty for an engine
/// that ships no overlay table.
///
/// Unlike the special overlay these rows apply to every game: the
/// `zdoom` game column of the file is a marker for "every game", never
/// a filter.
///
/// # Errors
///
/// [`embedded`]'s [`CyberError::Internal`] for malformed embedded data.
#[inline]
pub fn engine_things(engine: Engine) -> Result<&'static [ThingDef], CyberError> {
    match engine {
        Engine::Vanilla => Ok(&[]),
        Engine::Uzdoom => Ok(embedded(&UZDOOM_THINGS, "uzdoom thing table")?.as_slice()),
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

/// The editing definitions for `game` with the engine overlay folded
/// in, before any custom definitions.
///
/// The thing rows of every engine in `engine`'s lineage join the game's
/// tables: a number the game's own table carries keeps the game's row,
/// and the merged table arrives sorted by type number.
///
/// # Errors
///
/// [`definitions_for`]'s and [`overlay_engine_things`]'s
/// [`CyberError::Internal`] for malformed embedded data.
#[inline]
pub fn definitions_for_engine(game: Game, engine: Engine) -> Result<Definitions, CyberError> {
    let mut defs = definitions_for(game)?;
    overlay_engine_things(&mut defs, engine)?;
    defs.things.sort_by_key(|row| row.kind);
    defs.reindex_things();
    Ok(defs)
}

/// Folds the engine overlay's thing rows into `defs`.
///
/// A number the game's own table carries keeps the game's row, and the
/// thing indexes stay true. The rows of every engine in `engine`'s
/// lineage join in; the custom-definition overlay
/// ([`crate::defs::custom`]) runs after this and so wins over both.
///
/// # Errors
///
/// [`engine_things`]'s [`CyberError::Internal`] for malformed embedded
/// data.
#[inline]
pub fn overlay_engine_things(defs: &mut Definitions, engine: Engine) -> Result<(), CyberError> {
    let mut rows: Vec<ThingDef> = Vec::new();
    for ancestor in engine.lineage() {
        rows.extend(engine_things(ancestor)?.iter().cloned());
    }
    for row in rows {
        if defs.thing(row.kind).is_none() {
            defs.put_thing(row);
        }
    }
    Ok(())
}

/// The engine whose overlay table knows linedef special `number`, with
/// its row.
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

/// The engine whose overlay table knows thing type `kind`, with its row.
///
/// The lookup warning and the validation message name it when the table a
/// call consulted lacks the type. Callers ask only after the table they
/// folded over the engine they target lacks it, so an engine that overlay
/// folds in can never answer here.
#[must_use]
#[inline]
pub fn engine_thing_owner(kind: u32) -> Option<(Engine, &'static ThingDef)> {
    Engine::ALL.iter().copied().find_map(|owner| {
        let rows = engine_things(owner).ok()?;
        rows.iter()
            .find(|row| row.kind == kind)
            .map(|row| (owner, row))
    })
}

#[cfg(test)]
mod tests;
