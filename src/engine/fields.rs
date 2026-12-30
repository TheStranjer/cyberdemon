//! The engine field schemas: the typed `UDMF` field tables the
//! port-specific tools read.
//!
//! `UZDoom`'s `UDMF` maps carry about 300 fields the map model does not
//! hold; today they survive edits as text in each element's `extra` map.
//! This module is the typed schema those tools read: one row per field in
//! the `data/engines/<name>/fields_*.tsv` tables, loaded exactly the way
//! [`crate::defs::registry`] loads its definition tables — `include_str!`,
//! the shared [`crate::defs::tsv`] reader and a `LazyLock` — so a broken
//! table is a [`crate::error::CyberError::Internal`] build bug, never a
//! silent empty table.
//!
//! [`field`] and [`fields`] answer per [`Engine`] and [`ElementKind`]:
//! the lookup is case-insensitive and walks the engine's
//! [`Engine::lineage`], so an engine reads its ancestors' tables too.
//! Names starting with [`USER_PREFIX`] are legal on every kind except
//! vertices (see [`is_user_field`]); they carry no table row, and
//! [`value::to_udmf`] types them from the JSON value itself.
//!
//! This module is pure: no tool, no session change, no archive I/O.

pub mod value;

#[cfg(test)]
mod tests;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use std::sync::LazyLock;

use crate::defs::tsv::{Row, Table, embedded};
use crate::engine::Engine;
use crate::wad::map::query::ElementKind;

/// The prefix every user field name carries: `user_` names are legal on
/// every element kind except vertices, and their type is taken from the
/// JSON value instead of a table row.
pub const USER_PREFIX: &str = "user_";

/// The cell text standing for "no default" or "no note" in a table.
const NONE_CELL: &str = "-";

/// The header every field table must carry, column by column.
const FIELD_HEADER: [&str; 4] = ["field", "type", "default", "note"];

/// The number of tab-separated fields one field row must carry.
const FIELD_FIELDS: usize = 4;

/// One field's schema row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldDef {
    /// The field's name as the tables spell it.
    pub name: String,
    /// The value type the field holds.
    pub ty: FieldType,
    /// The field's `UDMF` default text, `None` when the field has none.
    pub default: Option<String>,
    /// The short note the table carries, empty when it carries none.
    pub note: String,
}

/// The value type of a field, as the tables' `type` column spells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldType {
    /// A whole number.
    Int,
    /// A decimal number, always rendered with a `.`.
    Float,
    /// `true` or `false`.
    Bool,
    /// A quoted, escaped string.
    String,
    /// An integer `0xRRGGBB`, rendered decimal; the glow color's `-1`
    /// off value passes through as `-1`.
    Color,
    /// A texture name, quoted like a string.
    Texture,
    /// A float in degrees.
    Angle,
    /// One of a fixed list of words.
    Enum(Vec<String>),
}

impl FieldType {
    /// The lowercase word the `type` column spells this type as.
    #[must_use]
    #[inline]
    pub const fn word(&self) -> &'static str {
        match *self {
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::String => "string",
            Self::Color => "color",
            Self::Texture => "texture",
            Self::Angle => "angle",
            Self::Enum(_) => "enum",
        }
    }

    /// The type the `type` cell `text` names: one of the plain type
    /// words, or `enum:` followed by `|`-separated words.
    ///
    /// # Errors
    ///
    /// A `String` naming the line when `text` is no known type word or
    /// an `enum:` cell carries an empty word.
    fn parse(row: &Row<'_>, text: &str) -> Result<Self, String> {
        if let Some(words) = text.strip_prefix("enum:") {
            return Self::parse_words(row, words);
        }
        match text {
            "int" => Ok(Self::Int),
            "float" => Ok(Self::Float),
            "bool" => Ok(Self::Bool),
            "string" => Ok(Self::String),
            "color" => Ok(Self::Color),
            "texture" => Ok(Self::Texture),
            "angle" => Ok(Self::Angle),
            other => Err(row.fail(&format!("type {other:?} is no known field type"))),
        }
    }

    /// The `Enum` the `|`-separated `words` of an `enum:` type cell name.
    ///
    /// # Errors
    ///
    /// A `String` naming the line when a word is empty.
    fn parse_words(row: &Row<'_>, words: &str) -> Result<Self, String> {
        if words.split('|').any(str::is_empty) {
            return Err(row.fail("an enum type carries an empty word"));
        }
        let mut parsed = Vec::new();
        for word in words.split('|') {
            parsed.push(word.to_owned());
        }
        Ok(Self::Enum(parsed))
    }
}

/// One embedded field table behind its `LazyLock`.
///
/// The parsed rows keyed by lowercased name, or the parse failure — a
/// build bug reported as [`crate::error::CyberError::Internal`] by every
/// accessor, never a silent empty table.
type FieldTable = Result<BTreeMap<String, FieldDef>, String>;

/// The `UZDoom` thing field table, compiled into the binary from
/// `data/engines/uzdoom/fields_thing.tsv`.
const UZDOOM_THINGS_TSV: &str = include_str!("../../data/engines/uzdoom/fields_thing.tsv");

/// The `UZDoom` linedef field table, compiled into the binary from
/// `data/engines/uzdoom/fields_linedef.tsv`.
const UZDOOM_LINEDEF_TSV: &str = include_str!("../../data/engines/uzdoom/fields_linedef.tsv");

/// The `UZDoom` vertex field table, compiled into the binary from
/// `data/engines/uzdoom/fields_vertex.tsv`.
const UZDOOM_VERTEX_TSV: &str = include_str!("../../data/engines/uzdoom/fields_vertex.tsv");

/// The `UZDoom` sidedef field table, compiled into the binary from
/// `data/engines/uzdoom/fields_sidedef.tsv`.
const UZDOOM_SIDEDEF_TSV: &str = include_str!("../../data/engines/uzdoom/fields_sidedef.tsv");

/// The `UZDoom` sector field table, compiled into the binary from
/// `data/engines/uzdoom/fields_sector.tsv`.
const UZDOOM_SECTOR_TSV: &str = include_str!("../../data/engines/uzdoom/fields_sector.tsv");

/// The parsed [`UZDOOM_THINGS_TSV`], produced on first use. A parse
/// failure means the compiled-in data is broken: it is kept as an error
/// string and reported as [`crate::error::CyberError::Internal`] by every
/// accessor, never a silent empty table.
static UZDOOM_THINGS: LazyLock<FieldTable> =
    LazyLock::new(|| parse_field_table("uzdoom thing fields", UZDOOM_THINGS_TSV));

/// The parsed [`UZDOOM_LINEDEF_TSV`], with the same broken-data policy as
/// [`UZDOOM_THINGS`].
static UZDOOM_LINEDEF: LazyLock<FieldTable> =
    LazyLock::new(|| parse_field_table("uzdoom linedef fields", UZDOOM_LINEDEF_TSV));

/// The parsed [`UZDOOM_VERTEX_TSV`], with the same broken-data policy as
/// [`UZDOOM_THINGS`].
static UZDOOM_VERTEX: LazyLock<FieldTable> =
    LazyLock::new(|| parse_field_table("uzdoom vertex fields", UZDOOM_VERTEX_TSV));

/// The parsed [`UZDOOM_SIDEDEF_TSV`], with the same broken-data policy as
/// [`UZDOOM_THINGS`].
static UZDOOM_SIDEDEF: LazyLock<FieldTable> =
    LazyLock::new(|| parse_field_table("uzdoom sidedef fields", UZDOOM_SIDEDEF_TSV));

/// The parsed [`UZDOOM_SECTOR_TSV`], with the same broken-data policy as
/// [`UZDOOM_THINGS`].
static UZDOOM_SECTOR: LazyLock<FieldTable> =
    LazyLock::new(|| parse_field_table("uzdoom sector fields", UZDOOM_SECTOR_TSV));

/// The schema row of field `name` on element kind `kind` for `engine`:
/// the tables of the engine's [`Engine::lineage`], matched
/// ASCII-case-insensitively on the name, the first engine carrying the
/// name winning.
///
/// A [`USER_PREFIX`] name carries no row on any engine (see
/// [`is_user_field`]); so does an unknown name. A broken embedded table
/// degrades to no rows here: that is a build bug CI's table-parse tests
/// refuse to ship, and [`crate::defs::tsv::embedded`] is the
/// [`crate::error::CyberError::Internal`] report the parse machinery
/// keeps for it.
#[must_use]
#[inline]
pub fn field(engine: Engine, kind: ElementKind, name: &str) -> Option<&'static FieldDef> {
    let lowered = name.to_ascii_lowercase();
    engine
        .lineage()
        .iter()
        .filter_map(|ancestor| table_for(*ancestor, kind))
        .find_map(|table| table.get(lowered.as_str()))
}

/// Every schema row of element kind `kind` for `engine`, sorted by name:
/// the tables of the engine's [`Engine::lineage`], a name carried by two
/// engines keeping the closer one's row.
#[must_use]
#[inline]
pub fn fields(engine: Engine, kind: ElementKind) -> Vec<&'static FieldDef> {
    let mut seen = BTreeMap::new();
    for table in engine
        .lineage()
        .iter()
        .filter_map(|ancestor| table_for(*ancestor, kind))
    {
        for def in table.values() {
            seen.entry(def.name.as_str()).or_insert(def);
        }
    }
    seen.into_values().collect()
}

/// Whether `name` is a user field legal on `kind`.
///
/// Names starting with [`USER_PREFIX`] are legal on every element kind
/// except vertices, and their type is taken from the JSON value instead
/// of a table row ([`value::to_udmf`] with `None` for the definition).
#[must_use]
#[inline]
pub fn is_user_field(kind: ElementKind, name: &str) -> bool {
    name.starts_with(USER_PREFIX) && kind != ElementKind::Vertices
}

/// The embedded table of `engine` for `kind`, `None` when that engine
/// carries no table for the kind: vanilla carries no fields yet.
fn table_for(engine: Engine, kind: ElementKind) -> Option<&'static BTreeMap<String, FieldDef>> {
    match engine {
        Engine::Vanilla => None,
        Engine::Uzdoom => match kind {
            ElementKind::Things => embedded(&UZDOOM_THINGS, "uzdoom thing fields").ok(),
            ElementKind::Linedefs => embedded(&UZDOOM_LINEDEF, "uzdoom linedef fields").ok(),
            ElementKind::Vertices => embedded(&UZDOOM_VERTEX, "uzdoom vertex fields").ok(),
            ElementKind::Sectors => embedded(&UZDOOM_SECTOR, "uzdoom sector fields").ok(),
            ElementKind::Sidedefs => embedded(&UZDOOM_SIDEDEF, "uzdoom sidedef fields").ok(),
        },
    }
}

/// Parse one field table: `text` through the shared [`Table`] reader, one
/// [`FieldDef`] per row, keyed by lowercased name for the
/// case-insensitive lookup.
///
/// # Errors
///
/// A `String` naming the header problem or the line and column of the
/// first malformed row.
fn parse_field_table(label: &'static str, text: &str) -> FieldTable {
    let table = Table::parse(label, &FIELD_HEADER, text)?;
    let mut fields = BTreeMap::new();
    for row in table.rows() {
        let def = parse_field_row(row)?;
        fields.insert(def.name.to_ascii_lowercase(), def);
    }
    Ok(fields)
}

/// Parse one `field type default note` row.
///
/// # Errors
///
/// A `String` naming the line and the column that failed.
fn parse_field_row(row: &Row<'_>) -> Result<FieldDef, String> {
    let [name, ty, default, note] = row.columns::<FIELD_FIELDS>()?;
    Ok(FieldDef {
        name: name.to_owned(),
        ty: FieldType::parse(row, ty)?,
        default: parse_default(default),
        note: parse_note(note),
    })
}

/// The `default` cell: [`None`] for [`NONE_CELL`], else the cell's text.
fn parse_default(text: &str) -> Option<String> {
    if text == NONE_CELL || text.is_empty() {
        return None;
    }
    Some(text.to_owned())
}

/// The `note` cell: empty for [`NONE_CELL`], else the cell's text.
fn parse_note(text: &str) -> String {
    if text == NONE_CELL {
        return String::new();
    }
    text.to_owned()
}
