//! The compiled `ACS` of a map: the `BEHAVIOR` lump as the list of its
//! scripts.
//!
//! `ACS` is the ZDoom/Hexen map-script language, and its compiled form is
//! the `BEHAVIOR` lump. [`parse_behavior`] is a pure reader: it lists the
//! lump's scripts, function names and library names so a tool can check
//! that a line's `ACS_Execute` target exists. It never disassembles script
//! code.
//!
//! A lump opens with the magic `ACS\0`, `ACSE` or `ACSe` and a `u32`
//! offset `dir`, and one of three layouts follows:
//!
//! 1. Hidden extended, what the `acc` compiler writes today: magic
//!    `ACS\0`, `dir >= 24` and the four bytes at `dir - 4` are `ACSE` or
//!    `ACSe`. The chunks run from the `u32` stored at `dir - 8` up to
//!    `dir - 8`; the old directory at `dir` is ignored.
//! 2. Old: any other `ACS\0` lump. At `dir` a `u32` script count, then
//!    12 bytes per script: a `u32` number, a `u32` code offset and a
//!    `u32` argument count. The script's real number is `number % 1000`
//!    and its type is `number / 1000`.
//! 3. Plain extended: magic `ACSE` or `ACSe`; the chunks run from `dir`
//!    to the end of the lump.
//!
//! A chunk is a four-byte id, a `u32` payload length and the payload. The
//! reader keeps `SPTR` (the scripts), `SFLG` (the per-script net and
//! clientside flags), `SNAM` (script names), `LOAD` (library names) and
//! `FNAM` (function names) and skips every other id (`STRL`, `FUNC`,
//! `ALIB`, ...). No `SPTR` chunk means no scripts. A named script carries
//! a negative number and takes the `SNAM` name at index `-number - 1`.
//!
//! A lump shorter than eight bytes, a bad magic or an offset outside the
//! lump for the directory or the first chunk is a [`CyberError::Format`].
//! A damaged single chunk or a name offset out of range is a warning in
//! [`AcsModule::warnings`] and the rest is still read. The chunk walking
//! itself lives in the private `chunks` module.

mod chunks;

use crate::error::CyberError;
use crate::wad::acs::chunks::{ChunkRead, RawScript, SptrShape};
use crate::wad::bytes::{Reader, u32_at, u32_to_usize};

/// The length of the ACS header: the four-byte magic and the `u32`
/// directory offset.
const ACS_HEADER_LEN: usize = 8_usize;

/// The length of the four-byte ACS magic.
const ACS_MAGIC_LEN: usize = 4_usize;

/// The smallest `dir` a hidden extended layout can carry.
const HIDDEN_MIN_DIR: usize = 24_usize;

/// How far back from `dir` the hidden layout stores its extended marker.
const HIDDEN_MARKER_BACK: usize = 4_usize;

/// How far back from `dir` the hidden layout stores its chunk start.
const HIDDEN_CHUNK_FIELD_BACK: usize = 8_usize;

/// The length of one old-directory script record.
const OLD_ENTRY_LEN: usize = 12_usize;

/// The modulus splitting an old-directory number into number and type.
const OLD_NUMBER_MODULUS: u32 = 1000_u32;

/// The SFLG net bit.
const SFLG_NET: u16 = 1_u16;

/// The SFLG clientside bit.
const SFLG_CLIENTSIDE: u16 = 2_u16;

/// The byte span of a lump's chunk region: `[start, end)`.
#[derive(Clone, Copy, Debug)]
struct Region {
    /// The offset of the first chunk.
    start: usize,
    /// The offset one past the last chunk byte.
    end: usize,
}

/// One script of an [`AcsModule`]: a numbered script carries `number`, a
/// named script carries `name` and no number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcsScript {
    /// The script's number, `None` for a named script.
    pub number: Option<i32>,
    /// The script's name, `None` for a numbered script or a named script
    /// whose `SNAM` entry was damaged.
    pub name: Option<String>,
    /// The script's type as a word: `closed`, `open`, `respawn`, `death`,
    /// `enter`, `pickup`, `bluereturn`, `redreturn`, `whitereturn`,
    /// `lightning`, `unloading`, `disconnect`, `return`, `event`, `kill`,
    /// `reopen`, or `unknown` for any other type code.
    pub kind: &'static str,
    /// The script's argument count.
    pub args: u32,
    /// Whether the SFLG net bit is set for this script.
    pub net: bool,
    /// Whether the SFLG clientside bit is set for this script.
    pub clientside: bool,
}

/// Everything one `BEHAVIOR` lump lists: its scripts, its function and
/// library names, and the warnings any damaged part raised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcsModule {
    /// The lump's format word: `"ACS0"` for the `ACS\0` magic, `"ACSE"`
    /// or `"ACSe"` as written.
    pub format: &'static str,
    /// The scripts in lump order; a lump without an `SPTR` chunk has
    /// none.
    pub scripts: Vec<AcsScript>,
    /// The `FNAM` function names in table order.
    pub functions: Vec<String>,
    /// The `LOAD` library names, empty ones skipped.
    pub libraries: Vec<String>,
    /// One message per damaged chunk, name offset or truncated table; an
    /// undamaged lump yields none.
    pub warnings: Vec<String>,
}

impl AcsModule {
    /// Whether any script carries this number. Named scripts carry no
    /// number and never match.
    #[must_use]
    #[inline]
    pub fn has_script(&self, number: i32) -> bool {
        self.scripts
            .iter()
            .any(|script| script.number == Some(number))
    }

    /// Whether any script carries this name, ignoring ASCII case.
    #[must_use]
    #[inline]
    pub fn has_named(&self, name: &str) -> bool {
        self.scripts
            .iter()
            .filter_map(|script| script.name.as_deref())
            .any(|held| held.eq_ignore_ascii_case(name))
    }
}

/// Lists the scripts, functions and libraries of one `BEHAVIOR` lump.
///
/// The three layouts the lump can carry are documented in the module
/// header; this reader names what each script is (number, name, type,
/// argument count, flags) and never touches the script code.
///
/// # Errors
///
/// [`CyberError::Format`] for a lump shorter than eight bytes, a magic
/// that is not `ACS\0`, `ACSE` or `ACSe`, or a directory or first-chunk
/// offset outside the lump. A damaged single chunk or a name offset out
/// of range is an [`AcsModule::warnings`] entry instead, and the rest is
/// still read.
#[inline]
pub fn parse_behavior(bytes: &[u8]) -> Result<AcsModule, CyberError> {
    if bytes.len() < ACS_HEADER_LEN {
        let len = bytes.len();
        return Err(CyberError::Format(format!(
            "BEHAVIOR lump is {len} bytes, shorter than the {ACS_HEADER_LEN}-byte ACS header"
        )));
    }
    let mut header = Reader::new(bytes);
    let magic = header.read_array::<ACS_MAGIC_LEN>()?;
    let dir = u32_to_usize(header.read_u32()?)?;
    let Some(format) = format_word(&magic) else {
        return Err(CyberError::Format(format!(
            "BEHAVIOR magic {magic:?} is not one of ACS\\0, ACSE or ACSe; the lump is not an ACS object"
        )));
    };
    let mut warnings: Vec<String> = Vec::new();
    let read = read_lump(bytes, dir, format, &mut warnings)?;
    let scripts = assemble_scripts(read.scripts, &read.names, &read.flags, &mut warnings);
    Ok(AcsModule {
        format,
        scripts,
        functions: read.functions,
        libraries: read.libraries,
        warnings,
    })
}

/// The format word a lump magic reads as: `"ACS0"` for `ACS\0`, `"ACSE"`
/// or `"ACSe"` as written, `None` for anything else.
#[must_use]
fn format_word(magic: &[u8]) -> Option<&'static str> {
    if magic == b"ACS\0" {
        return Some("ACS0");
    }
    if magic == b"ACSE" {
        return Some("ACSE");
    }
    if magic == b"ACSe" {
        return Some("ACSe");
    }
    None
}

/// Whether `bytes` are one of the two extended ACS magics, `ACSE` or
/// `ACSe`.
#[must_use]
fn is_extended_magic(bytes: &[u8]) -> bool {
    bytes == b"ACSE" || bytes == b"ACSe"
}

/// The hidden extended chunk region of an `ACS\0` lump, when `dir` hides
/// one: `dir >= 24` and the four bytes at `dir - 4` are an extended
/// magic. The chunks run from the `u32` stored at `dir - 8` up to
/// `dir - 8`.
#[must_use]
fn hidden_region(bytes: &[u8], dir: usize) -> Option<Region> {
    if dir < HIDDEN_MIN_DIR {
        return None;
    }
    let marker_start = dir.checked_sub(HIDDEN_MARKER_BACK)?;
    let marker = bytes.get(marker_start..dir)?;
    if !is_extended_magic(marker) {
        return None;
    }
    let start_field = dir.checked_sub(HIDDEN_CHUNK_FIELD_BACK)?;
    let start = u32_to_usize(u32_at(bytes, start_field).ok()?).ok()?;
    Some(Region {
        start,
        end: start_field,
    })
}

/// Reads one lump's chunk data under its layout word: an `ACS0` lump is
/// the hidden extended layout when `dir` hides one and the old directory
/// otherwise, and an extended magic reads its chunks from `dir` to the
/// end of the lump.
///
/// # Errors
///
/// [`CyberError::Format`] when the directory or first-chunk offset is
/// outside the lump; damaged chunks are [`ChunkRead`] warnings, not
/// errors.
fn read_lump(
    bytes: &[u8],
    dir: usize,
    format: &str,
    warnings: &mut Vec<String>,
) -> Result<ChunkRead, CyberError> {
    if format == "ACS0" {
        return match hidden_region(bytes, dir) {
            Some(region) => read_region(bytes, region, SptrShape::Hidden, warnings),
            None => old_directory(bytes, dir, warnings),
        };
    }
    read_region(
        bytes,
        Region {
            start: dir,
            end: bytes.len(),
        },
        SptrShape::Plain,
        warnings,
    )
}

/// Reads one extended chunk region, refusing a first-chunk offset
/// outside the lump and warning when the region is inverted.
///
/// # Errors
///
/// [`CyberError::Format`] when the first chunk offset is outside the
/// lump.
fn read_region(
    bytes: &[u8],
    region: Region,
    shape: SptrShape,
    warnings: &mut Vec<String>,
) -> Result<ChunkRead, CyberError> {
    if region.start > bytes.len() {
        let (first, len) = (region.start, bytes.len());
        return Err(CyberError::Format(format!(
            "the first chunk offset {first} is outside the {len}-byte lump; the BEHAVIOR lump is damaged"
        )));
    }
    if region.start > region.end {
        let (first, end) = (region.start, region.end);
        warnings.push(format!(
            "the first chunk offset {first} is past the end of the chunk region at {end}; no chunks are read"
        ));
    }
    Ok(chunks::read_chunks(bytes, region, shape, warnings))
}

/// Reads the old-layout script directory at `dir`: a `u32` count, then
/// 12-byte records of `u32` number, `u32` code offset and `u32` argument
/// count. Each stored number splits into the script's real number
/// (`number % 1000`) and its type (`number / 1000`).
///
/// # Errors
///
/// [`CyberError::Format`] when the directory offset is outside the lump.
fn old_directory(
    bytes: &[u8],
    dir: usize,
    warnings: &mut Vec<String>,
) -> Result<ChunkRead, CyberError> {
    let mut cursor = Reader::at(bytes, dir);
    let Ok(claimed) = cursor.read_u32() else {
        let len = bytes.len();
        return Err(CyberError::Format(format!(
            "the old ACS script directory at offset {dir} is outside the {len}-byte lump; the BEHAVIOR lump is damaged"
        )));
    };
    let count_end = cursor.pos();
    let Some(room) = bytes.len().checked_sub(count_end) else {
        let len = bytes.len();
        return Err(CyberError::Format(format!(
            "the old ACS script directory at offset {dir} is outside the {len}-byte lump"
        )));
    };
    let fits = room.checked_div(OLD_ENTRY_LEN).unwrap_or(0_usize);
    let claimed_count = usize::try_from(claimed).unwrap_or(usize::MAX);
    let take = claimed_count.min(fits);
    if take < claimed_count {
        warnings.push(format!(
            "the old script directory claims {claimed_count} scripts but holds room for only {take}; the rest are lost"
        ));
    }
    let mut read = ChunkRead::default();
    for index in 0..take {
        let Some(step) = index.checked_mul(OLD_ENTRY_LEN) else {
            break;
        };
        let Some(entry_pos) = count_end.checked_add(step) else {
            break;
        };
        let mut entry = Reader::at(bytes, entry_pos);
        let Ok(stored) = entry.read_u32() else {
            break;
        };
        let Ok(_code_offset) = entry.read_u32() else {
            break;
        };
        let Ok(args) = entry.read_u32() else {
            break;
        };
        read.scripts.push(RawScript {
            number: i32::try_from(stored.checked_rem(OLD_NUMBER_MODULUS).unwrap_or_default())
                .unwrap_or_default(),
            kind_code: stored.checked_div(OLD_NUMBER_MODULUS).unwrap_or_default(),
            args,
        });
    }
    Ok(read)
}

/// Folds the raw rows, the `SNAM` table and the `SFLG` rows into the
/// module's scripts: a negative number names a script and takes its
/// `SNAM` name, a non-negative one is the script's number.
#[must_use]
fn assemble_scripts(
    rows: Vec<RawScript>,
    script_names: &[Option<String>],
    flags: &[(i32, u16)],
    warnings: &mut Vec<String>,
) -> Vec<AcsScript> {
    rows.into_iter()
        .map(|row| assemble_one(row, script_names, flags, warnings))
        .collect()
}

/// Folds one raw row into an [`AcsScript`].
#[must_use]
fn assemble_one(
    row: RawScript,
    script_names: &[Option<String>],
    flags: &[(i32, u16)],
    warnings: &mut Vec<String>,
) -> AcsScript {
    let (net, clientside) = flags_for(flags, row.number);
    AcsScript {
        number: (row.number >= 0).then_some(row.number),
        name: (row.number < 0)
            .then(|| named_name(row.number, script_names, warnings))
            .flatten(),
        kind: kind_of(row.kind_code),
        args: row.args,
        net,
        clientside,
    }
}

/// The name of a named script: its `SNAM` entry at index `-number - 1`,
/// or `None` with a warning when the table holds no such entry.
#[must_use]
fn named_name(
    number: i32,
    script_names: &[Option<String>],
    warnings: &mut Vec<String>,
) -> Option<String> {
    // A negative number in the i16 range SPTR carries always has an
    // index; the fallback keeps the lookup total without a second
    // warning site, and an index past the table warns below.
    let index = name_table_index(number).unwrap_or(usize::MAX);
    match script_names.get(index).cloned() {
        Some(Some(name)) => Some(name),
        Some(None) => None,
        None => {
            let count = script_names.len();
            warnings.push(format!(
                "script {number} is a named script but the SNAM table holds only {count} names"
            ));
            None
        }
    }
}

/// The `SNAM` index a negative script number names: `-number - 1`.
#[must_use]
fn name_table_index(number: i32) -> Option<usize> {
    usize::try_from(number.checked_neg()?.checked_sub(1)?).ok()
}

/// The net and clientside bits of one script's SFLG row, both false
/// without one.
#[must_use]
fn flags_for(flags: &[(i32, u16)], number: i32) -> (bool, bool) {
    let mut net = false;
    let mut clientside = false;
    for &(flag_number, word) in flags {
        if flag_number == number {
            net = word & SFLG_NET != 0;
            clientside = word & SFLG_CLIENTSIDE != 0;
        }
    }
    (net, clientside)
}

/// The word an SPTR type code reads as; every code outside the table is
/// `unknown`.
#[must_use]
const fn kind_of(kind_code: u32) -> &'static str {
    match kind_code {
        0_u32 => "closed",
        1_u32 => "open",
        2_u32 => "respawn",
        3_u32 => "death",
        4_u32 => "enter",
        5_u32 => "pickup",
        6_u32 => "bluereturn",
        7_u32 => "redreturn",
        8_u32 => "whitereturn",
        12_u32 => "lightning",
        13_u32 => "unloading",
        14_u32 => "disconnect",
        15_u32 => "return",
        16_u32 => "event",
        17_u32 => "kill",
        18_u32 => "reopen",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests;
