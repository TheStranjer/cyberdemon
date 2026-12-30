//! The chunk walk of an extended `BEHAVIOR` region: the `SPTR`, `SFLG`,
//! `SNAM`, `LOAD` and `FNAM` chunks in, every other id skipped.
//!
//! A chunk is a four-byte id, a `u32` payload length and the payload;
//! the walk steps chunk by chunk over the region [`read_chunks`] is
//! given. A damaged chunk warns and ends the walk, since the chunks after
//! it have no locatable start, while the chunks before it are kept; a
//! name offset out of its payload warns and yields no name, keeping the
//! table's positions.
//!
//! The shapes the walk collects are [`ChunkRead`] (everything one region
//! yielded), [`RawScript`] (one `SPTR` row before names and flags are
//! folded in, which the parent module does) and [`SptrShape`] (the `SPTR`
//! record shape the lump writes).

use crate::wad::bytes::Reader;

use super::Region;

/// The length of a chunk's four-byte id.
const CHUNK_ID_LEN: usize = 4_usize;

/// The length of a chunk header: id plus `u32` payload length.
const CHUNK_HEADER_LEN: usize = 8_usize;

/// The length of one hidden-extended `SPTR` record.
const SPTR_HIDDEN_LEN: usize = 8_usize;

/// The length of one plain-extended `SPTR` record.
const SPTR_PLAIN_LEN: usize = 12_usize;

/// The length of one `SFLG` row.
const SFLG_LEN: usize = 4_usize;

/// The `SPTR` record shape a lump writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SptrShape {
    /// Hidden extended: an 8-byte record of `i16` number, `u8` type,
    /// `u8` argument count and `u32` code offset.
    Hidden,
    /// Plain extended: a 12-byte record of `i16` number, `u16` type,
    /// `u32` code offset and `u32` argument count.
    Plain,
}

/// One `SPTR` row before names and flags are folded in.
#[derive(Clone, Copy, Debug)]
pub(super) struct RawScript {
    /// The script's stored number: negative for a named script.
    pub(super) number: i32,
    /// The `SPTR` type code, unnamed until the parent's `kind_of` names
    /// it.
    pub(super) kind_code: u32,
    /// The script's argument count.
    pub(super) args: u32,
}

/// Everything one region's chunk walk collected.
#[derive(Debug, Default)]
pub(super) struct ChunkRead {
    /// The `SPTR` rows in lump order.
    pub(super) scripts: Vec<RawScript>,
    /// The `SNAM` names in table order, `None` where an offset ran out
    /// of the payload.
    pub(super) names: Vec<Option<String>>,
    /// The `SFLG` rows: a script number with its flag word.
    pub(super) flags: Vec<(i32, u16)>,
    /// The `FNAM` names in table order.
    pub(super) functions: Vec<String>,
    /// The `LOAD` library names.
    pub(super) libraries: Vec<String>,
}

/// Walks the chunk region `[region.start, region.end)` of `bytes`,
/// collecting the five kept chunk ids and skipping every other. A damaged
/// chunk warns and ends the walk, since the chunks after it have no
/// locatable start; the chunks before it are kept.
#[must_use]
pub(super) fn read_chunks(
    bytes: &[u8],
    region: Region,
    shape: SptrShape,
    warnings: &mut Vec<String>,
) -> ChunkRead {
    let mut pos = region.start;
    let end = region.end;
    let mut walker = Walker {
        bytes,
        region,
        shape,
        warnings,
        read: ChunkRead::default(),
    };
    while pos < end {
        match walker.read_chunk_at(pos) {
            Some(next) => pos = next,
            None => break,
        }
    }
    walker.read
}

/// The state of one chunk-region walk: the bytes, the region, the `SPTR`
/// shape, the warning sink and the collection built so far.
struct Walker<'bytes> {
    /// The lump bytes the region indexes into.
    bytes: &'bytes [u8],
    /// The chunk region being walked.
    region: Region,
    /// The `SPTR` record shape this lump writes.
    shape: SptrShape,
    /// Where damage warnings go.
    warnings: &'bytes mut Vec<String>,
    /// The collection built so far.
    read: ChunkRead,
}

impl<'bytes> Walker<'bytes> {
    /// Reads the chunk header and payload at `pos`, dispatches it and
    /// returns the offset of the next chunk, or `None` when the walk
    /// stops here.
    fn read_chunk_at(&mut self, pos: usize) -> Option<usize> {
        let room = self.region.end.checked_sub(pos)?;
        if room < CHUNK_HEADER_LEN {
            self.warn(format!(
                "the chunk region ends with {room} trailing bytes that do not form a chunk header; the walk stops here"
            ));
            return None;
        }
        let bytes = self.bytes;
        let mut cursor = Reader::at(bytes, pos);
        let Ok(id) = cursor.read_array::<CHUNK_ID_LEN>() else {
            self.warn(format!(
                "the chunk header at {pos} cannot be read; the walk stops here"
            ));
            return None;
        };
        let Ok(claimed) = cursor.read_u32() else {
            self.warn(format!(
                "the chunk header at {pos} cannot be read; the walk stops here"
            ));
            return None;
        };
        let (payload_end, payload) = self.payload_span_at(pos, id, claimed)?;
        self.dispatch(&id, payload);
        Some(payload_end)
    }

    /// The payload span of the chunk at `pos`: its end offset and its
    /// bytes, warning and returning `None` when the claimed payload does
    /// not fit the chunk region.
    fn payload_span_at(
        &mut self,
        pos: usize,
        id: [u8; CHUNK_ID_LEN],
        claimed: u32,
    ) -> Option<(usize, &'bytes [u8])> {
        let word = id_word(&id);
        let Some(header_end) = pos.checked_add(CHUNK_HEADER_LEN) else {
            self.warn(format!(
                "the chunk {word} at {pos} cannot form a header end; the walk stops here"
            ));
            return None;
        };
        let Ok(claimed_len) = usize::try_from(claimed) else {
            self.warn(format!(
                "the chunk {word} at {pos} claims a {claimed}-byte payload that does not fit the address space; the walk stops here"
            ));
            return None;
        };
        let Some(payload_end) = header_end.checked_add(claimed_len) else {
            self.warn(format!(
                "the chunk {word} at {pos} claims a {claimed}-byte payload that overflows the chunk region; the walk stops here"
            ));
            return None;
        };
        if payload_end > self.region.end {
            let remaining = self.region.end.saturating_sub(header_end);
            self.warn(format!(
                "the chunk {word} at {pos} claims a {claimed}-byte payload but only {remaining} bytes remain in the chunk region; the walk stops here"
            ));
            return None;
        }
        let bytes = self.bytes;
        let Some(payload) = bytes.get(header_end..payload_end) else {
            self.warn(format!(
                "the chunk {word} at {pos} reads past the lump; the walk stops here"
            ));
            return None;
        };
        Some((payload_end, payload))
    }

    /// Folds one chunk into the collection, keeping the five known ids
    /// and skipping every other (`STRL`, `FUNC`, `ALIB`, ...).
    fn dispatch(&mut self, id: &[u8], payload: &[u8]) {
        if id == b"SPTR" {
            self.read_sptr(payload);
        } else if id == b"SFLG" {
            sflag_rows(&mut self.read.flags, self.warnings, payload);
        } else if id == b"SNAM" {
            let names = read_name_table(payload, "SNAM", self.warnings);
            self.read.names.extend(names);
        } else if id == b"LOAD" {
            self.read.libraries.extend(parse_load(payload));
        } else if id == b"FNAM" {
            let names = read_name_table(payload, "FNAM", self.warnings);
            self.read.functions.extend(names.into_iter().flatten());
        } else {
            // Every other id (STRL, FUNC, ALIB, ...) is skipped.
        }
    }

    /// Reads one `SPTR` payload into raw script rows, in the record shape
    /// this lump writes.
    fn read_sptr(&mut self, payload: &[u8]) {
        match self.shape {
            SptrShape::Hidden => {
                sptr_rows_hidden(&mut self.read.scripts, self.warnings, payload);
            }
            SptrShape::Plain => {
                sptr_rows_plain(&mut self.read.scripts, self.warnings, payload);
            }
        }
    }

    /// Records one damage warning.
    fn warn(&mut self, message: String) {
        self.warnings.push(message);
    }
}

/// Reads one hidden-extended `SPTR` record from `cursor`: `i16` number,
/// `u8` type, `u8` argument count and `u32` code offset.
fn sptr_record_hidden(cursor: &mut Reader<'_>) -> Option<RawScript> {
    let number = cursor.read_i16().ok()?;
    let type_code = cursor.read_u8().ok()?;
    let args = cursor.read_u8().ok()?;
    let _code_offset = cursor.read_u32().ok()?;
    Some(RawScript {
        number: i32::from(number),
        kind_code: u32::from(type_code),
        args: u32::from(args),
    })
}

/// Reads hidden-extended `SPTR` rows into `scripts`: 8 bytes each of
/// `i16` number, `u8` type, `u8` argument count and `u32` code offset.
fn sptr_rows_hidden(scripts: &mut Vec<RawScript>, warnings: &mut Vec<String>, payload: &[u8]) {
    let count = payload
        .len()
        .checked_div(SPTR_HIDDEN_LEN)
        .unwrap_or(0_usize);
    let mut cursor = Reader::new(payload);
    for _ in 0..count {
        let Some(row) = sptr_record_hidden(&mut cursor) else {
            break;
        };
        scripts.push(row);
    }
    warn_sptr_trailing(warnings, payload.len(), cursor.pos(), SPTR_HIDDEN_LEN);
}

/// Reads one plain-extended `SPTR` record from `cursor`: `i16` number,
/// `u16` type, `u32` code offset and `u32` argument count.
fn sptr_record_plain(cursor: &mut Reader<'_>) -> Option<RawScript> {
    let number = cursor.read_i16().ok()?;
    let type_code = cursor.read_u16().ok()?;
    let _code_offset = cursor.read_u32().ok()?;
    let args = cursor.read_u32().ok()?;
    Some(RawScript {
        number: i32::from(number),
        kind_code: u32::from(type_code),
        args,
    })
}

/// Reads plain-extended `SPTR` rows into `scripts`: 12 bytes each of
/// `i16` number, `u16` type, `u32` code offset and `u32` argument count.
fn sptr_rows_plain(scripts: &mut Vec<RawScript>, warnings: &mut Vec<String>, payload: &[u8]) {
    let count = payload.len().checked_div(SPTR_PLAIN_LEN).unwrap_or(0_usize);
    let mut cursor = Reader::new(payload);
    for _ in 0..count {
        let Some(row) = sptr_record_plain(&mut cursor) else {
            break;
        };
        scripts.push(row);
    }
    warn_sptr_trailing(warnings, payload.len(), cursor.pos(), SPTR_PLAIN_LEN);
}

/// Warns when an `SPTR` payload ends with bytes that are not a whole
/// script entry.
fn warn_sptr_trailing(
    warnings: &mut Vec<String>,
    payload_len: usize,
    read: usize,
    entry_len: usize,
) {
    let trailing = payload_len.saturating_sub(read);
    if trailing > 0 {
        warnings.push(format!(
            "the SPTR chunk ends with {trailing} bytes, not a whole {entry_len}-byte script entry; the partial entry is skipped"
        ));
    }
}

/// Reads one `SFLG` row from `cursor`: an `i16` number and its `u16`
/// flag word.
fn sflag_row(cursor: &mut Reader<'_>) -> Option<(i32, u16)> {
    let number = cursor.read_i16().ok()?;
    let word = cursor.read_u16().ok()?;
    Some((i32::from(number), word))
}

/// Reads the `SFLG` payload into `flags`: 4-byte rows of `i16` number and
/// `u16` flag word (bit 1 net, bit 2 clientside).
fn sflag_rows(flags: &mut Vec<(i32, u16)>, warnings: &mut Vec<String>, payload: &[u8]) {
    let mut cursor = Reader::new(payload);
    while cursor.remaining() >= SFLG_LEN {
        let Some(row) = sflag_row(&mut cursor) else {
            break;
        };
        flags.push(row);
    }
    let trailing = cursor.remaining();
    if trailing > 0 {
        warnings.push(format!(
            "the SFLG chunk ends with {trailing} bytes, not a whole {SFLG_LEN}-byte flag entry; the partial entry is skipped"
        ));
    }
}

/// Reads a `SNAM`/`FNAM` payload: a `u32` count, then `count` `u32`
/// offsets from the payload start, each naming a `NUL`-terminated string.
/// An offset out of the payload warns and yields `None`, keeping the
/// table's positions.
fn read_name_table(payload: &[u8], what: &str, warnings: &mut Vec<String>) -> Vec<Option<String>> {
    let mut names = Vec::new();
    let mut cursor = Reader::new(payload);
    let Ok(claimed) = cursor.read_u32() else {
        let len = payload.len();
        warnings.push(format!(
            "the {what} name table is {len} bytes, too short to hold its u32 count"
        ));
        return names;
    };
    let claimed_count = usize::try_from(claimed).unwrap_or(usize::MAX);
    for index in 0..claimed_count {
        let Ok(offset) = cursor.read_u32() else {
            warnings.push(format!(
                "the {what} name table claims {claimed_count} names but its offsets end after {index}"
            ));
            return names;
        };
        if let Some(name) = name_at(payload, offset) {
            names.push(Some(name));
        } else {
            let len = payload.len();
            warnings.push(format!(
                "the {what} name offset {offset} is outside its {len}-byte payload"
            ));
            names.push(None);
        }
    }
    names
}

/// The `NUL`-terminated name at `offset` in `payload`, `None` when the
/// offset or the string runs out of the payload.
fn name_at(payload: &[u8], offset: u32) -> Option<String> {
    let start = usize::try_from(offset).ok()?;
    let rest = payload.get(start..)?;
    let end = rest.iter().position(|byte| *byte == 0_u8)?;
    let text = rest.get(..end)?;
    Some(String::from_utf8_lossy(text).into_owned())
}

/// The chunk id as displayable text for a warning message.
fn id_word(id: &[u8]) -> String {
    String::from_utf8_lossy(id).into_owned()
}

/// Reads the `LOAD` payload: `NUL`-separated library names, empty ones
/// skipped; a final name without its `NUL` is still taken.
fn parse_load(payload: &[u8]) -> Vec<String> {
    let mut libraries = Vec::new();
    let mut pos = 0_usize;
    while pos < payload.len() {
        let Some(rest) = payload.get(pos..) else {
            break;
        };
        let Some(nul) = rest.iter().position(|byte| *byte == 0_u8) else {
            libraries.extend(library_name(rest));
            break;
        };
        libraries.extend(rest.get(..nul).and_then(library_name));
        let Some(next) = pos.checked_add(nul).and_then(|sum| sum.checked_add(1)) else {
            break;
        };
        pos = next;
    }
    libraries
}

/// The library name for `bytes`, `None` when it is empty.
fn library_name(bytes: &[u8]) -> Option<String> {
    let name = String::from_utf8_lossy(bytes).into_owned();
    (!name.is_empty()).then_some(name)
}
