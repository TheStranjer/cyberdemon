//! The writing half of the `ZIP`/`PK3` core: [`write_zip`] turns entries
//! into the bytes of an archive `UZDoom` can load, the exact counterpart
//! of [`super::read_zip`].
//!
//! Every number is written through [`Writer`], little-endian like the rest
//! of the `wad` module, in the classic non-`ZIP64` layout: the local file
//! headers with their payloads, then the central directory, then the
//! end-of-central-directory record whose fields the reader documents. The
//! archive is a pure function of its entries — a fixed `DOS` timestamp, real
//! `CRC`s and sizes in the local headers, no data descriptors, no extra
//! fields, no comments — so the same entries always give the same bytes.
//! Each payload is stored unless its raw `deflate` stream is the smaller of
//! the two, and an empty payload is always stored.

use std::io::Write as _;

use alloc::collections::BTreeMap;

use crate::error::CyberError;
use crate::wad::bytes::Writer;
use crate::wad::zip::{MAX_ENTRIES, ZipEntry};

/// The four bytes that open a local file header.
const LOCAL_SIGNATURE: [u8; 4] = *b"PK\x03\x04";
/// The four bytes that open a central directory header.
const CENTRAL_SIGNATURE: [u8; 4] = *b"PK\x01\x02";
/// The four bytes that open the end-of-central-directory record.
const EOCD_SIGNATURE: [u8; 4] = *b"PK\x05\x06";

/// The version both headers' version fields carry: 2.0, the first release
/// with the `deflate` method, and enough for what this writer emits.
const VERSION: u16 = 20;
/// The `DOS` time every entry carries: midnight, one half of the archive's
/// fixed timestamp.
const DOS_TIME: u16 = 0;
/// The `DOS` date every entry carries: 1980-01-01, the oldest date a `ZIP`
/// field holds and the other half of the fixed timestamp.
const DOS_DATE: u16 = 0x0021;
/// The general-purpose flag that marks a name as `UTF-8`, set only when
/// the path is not plain `ASCII`.
const UTF8_NAME_FLAG: u16 = 0x0800;

/// The stored compression method: no compression at all.
const METHOD_STORED: u16 = 0;
/// The raw `deflate` compression method.
const METHOD_DEFLATED: u16 = 8;

/// The offset or size a `ZIP64` field announces: this writer never emits
/// one, so any offset or size at or above it is refused.
const ZIP64_BOUND: usize = 0xFFFF_FFFF;

/// Writes `entries` as a `ZIP`/`PK3` archive, the deterministic
/// counterpart of [`super::read_zip`], which reads the bytes back.
///
/// One entry per file in the given order, each stored or raw-`deflate`d by
/// which payload is smaller: the local file headers with their payloads
/// first, then the central directory, then the end-of-central-directory
/// record. The same entries always give the same bytes.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] for an empty path, an absolute path, a
/// backslash, a `..` segment, a path ending in a slash, and two entries
/// whose paths are equal ignoring `ASCII` case.
/// [`CyberError::LimitExceeded`] over [`MAX_ENTRIES`] entries, for a name
/// too long for its length field, or for an offset or size at or above
/// `0xFFFFFFFF`, which would need `ZIP64`.
#[inline]
pub fn write_zip(entries: &[ZipEntry]) -> Result<Vec<u8>, CyberError> {
    let count = entries.len();
    if count > MAX_ENTRIES {
        return Err(CyberError::LimitExceeded(format!(
            "{count} entries are over the {MAX_ENTRIES}-entry limit a non-ZIP64 archive carries"
        )));
    }
    check_paths(entries)?;
    let mut out = Writer::new();
    let mut records: Vec<(&str, Record)> = Vec::with_capacity(count);
    for entry in entries {
        let record = write_local(&mut out, entry)?;
        records.push((entry.path.as_str(), record));
    }
    let cd_start = out.len();
    let cd_offset = field_u32(cd_start, "central directory offset")?;
    for (name, record) in records {
        write_central(&mut out, &record);
        out.put_bytes(name.as_bytes());
    }
    let cd_span = out.len().checked_sub(cd_start).ok_or_else(|| {
        CyberError::Internal(
            "the central directory shrank under the offset that names its start".to_owned(),
        )
    })?;
    let cd_size = field_u32(cd_span, "central directory size")?;
    write_eocd(&mut out, count, cd_offset, cd_size)?;
    Ok(out.into_inner())
}

/// One entry's header numbers, computed once and written twice: the local
/// file header and the central directory header carry the same flags,
/// method, `CRC32`, sizes, name length and fixed timestamp, the central
/// one also the local header's offset.
struct Record {
    /// The general-purpose flags: the `UTF-8` name bit for a non-`ASCII`
    /// path, none otherwise.
    flags: u16,
    /// The compression method number.
    method: u16,
    /// The payload's `CRC32`.
    crc: u32,
    /// The compressed payload's size.
    compressed: u32,
    /// The uncompressed payload's size.
    uncompressed: u32,
    /// The path's length in bytes.
    name_len: u16,
    /// The offset of the entry's local file header.
    local_offset: u32,
}

/// Writes one entry's local file header and its payload — the name, then
/// the stored or `deflate`d bytes — and returns the numbers its central
/// directory header repeats.
///
/// # Errors
///
/// [`CyberError::LimitExceeded`] for an offset or size at or above
/// `0xFFFFFFFF`, or a name too long for its `u16` length field.
fn write_local(out: &mut Writer, entry: &ZipEntry) -> Result<Record, CyberError> {
    let local_offset = field_u32(out.len(), "local header offset")?;
    let (method, compressed) = compress(&entry.data)?;
    let record = Record {
        flags: if entry.path.is_ascii() {
            0
        } else {
            UTF8_NAME_FLAG
        },
        method,
        crc: crc32fast::hash(&entry.data),
        compressed: field_u32(compressed.len(), "compressed size")?,
        uncompressed: field_u32(entry.data.len(), "uncompressed size")?,
        name_len: field_u16(entry.path.len(), "name length")?,
        local_offset,
    };
    out.put_bytes(&LOCAL_SIGNATURE);
    out.put_u16(VERSION);
    out.put_u16(record.flags);
    out.put_u16(record.method);
    out.put_u16(DOS_TIME);
    out.put_u16(DOS_DATE);
    out.put_u32(record.crc);
    out.put_u32(record.compressed);
    out.put_u32(record.uncompressed);
    out.put_u16(record.name_len);
    out.put_u16(0);
    out.put_bytes(entry.path.as_bytes());
    out.put_bytes(&compressed);
    Ok(record)
}

/// Writes one entry's central directory header: the two version fields,
/// the flags, method and timestamp the local header carried, the `CRC` and
/// sizes, the zeroed extra, comment, disk and attribute fields, and the
/// local header's offset. The caller writes the name bytes right after.
fn write_central(out: &mut Writer, record: &Record) {
    out.put_bytes(&CENTRAL_SIGNATURE);
    out.put_u16(VERSION);
    out.put_u16(VERSION);
    out.put_u16(record.flags);
    out.put_u16(record.method);
    out.put_u16(DOS_TIME);
    out.put_u16(DOS_DATE);
    out.put_u32(record.crc);
    out.put_u32(record.compressed);
    out.put_u32(record.uncompressed);
    out.put_u16(record.name_len);
    out.put_u16(0);
    out.put_u16(0);
    out.put_u16(0);
    out.put_u16(0);
    out.put_u32(0);
    out.put_u32(record.local_offset);
}

/// Writes the end-of-central-directory record: both disk numbers zero,
/// the entry count twice, the central directory's size and offset, and no
/// comment.
///
/// # Errors
///
/// [`CyberError::LimitExceeded`] when the count does not fit the 16-bit
/// fields, which the entry-count check upstream rules out.
fn write_eocd(
    out: &mut Writer,
    count: usize,
    cd_offset: u32,
    cd_size: u32,
) -> Result<(), CyberError> {
    let entries = u16::try_from(count).map_err(|error| {
        CyberError::LimitExceeded(format!(
            "the {count}-entry archive does not fit the 16-bit entry-count fields: {error}"
        ))
    })?;
    out.put_bytes(&EOCD_SIGNATURE);
    out.put_u16(0);
    out.put_u16(0);
    out.put_u16(entries);
    out.put_u16(entries);
    out.put_u32(cd_size);
    out.put_u32(cd_offset);
    out.put_u16(0);
    Ok(())
}

/// The payload's bytes and the method number they use: an empty payload is
/// stored, and otherwise the raw `deflate` stream at the default level
/// wins only when it is smaller than the payload itself.
///
/// # Errors
///
/// [`CyberError::Internal`] when the encoder fails, which writing into a
/// `Vec` cannot do.
fn compress(data: &[u8]) -> Result<(u16, Vec<u8>), CyberError> {
    if data.is_empty() {
        return Ok((METHOD_STORED, Vec::new()));
    }
    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    let stream = encoder
        .write_all(data)
        .and_then(|()| encoder.finish())
        .map_err(|error| CyberError::Internal(format!("the payload does not compress: {error}")))?;
    if stream.len() < data.len() {
        Ok((METHOD_DEFLATED, stream))
    } else {
        Ok((METHOD_STORED, data.to_vec()))
    }
}

/// Checks every path against the rules the writer enforces, and that no
/// two paths are equal ignoring `ASCII` case: `UZDoom` looks paths up
/// case-insensitively, so an archive holding both would have one shadow
/// the other.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] for a path the rules refuse, and for a
/// case-insensitive collision, naming both paths.
fn check_paths(entries: &[ZipEntry]) -> Result<(), CyberError> {
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for entry in entries {
        check_path(&entry.path)?;
        let lowered = entry.path.to_ascii_lowercase();
        if let Some(previous) = seen.get(lowered.as_str()) {
            let previous_path = *previous;
            let current_path = entry.path.as_str();
            return Err(CyberError::InvalidArgument(format!(
                "entries {previous_path:?} and {current_path:?} have paths equal ignoring ASCII case, and UZDoom looks paths up case-insensitively; keep only one of them"
            )));
        }
        seen.insert(lowered, entry.path.as_str());
    }
    Ok(())
}

/// Checks one path against the rules the writer enforces: not empty, not
/// absolute, no backslashes, no `..` segment and not a directory.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] naming the rule the path broke.
fn check_path(path: &str) -> Result<(), CyberError> {
    if path.is_empty() {
        return Err(CyberError::InvalidArgument(
            "the entry path is empty; every entry needs a file path".to_owned(),
        ));
    }
    if path.starts_with('/') {
        return Err(CyberError::InvalidArgument(format!(
            "the entry path {path:?} is absolute; PK3 paths are relative to the archive root, so drop the leading slash"
        )));
    }
    if path.contains('\\') {
        return Err(CyberError::InvalidArgument(format!(
            "the entry path {path:?} carries a backslash; PK3 paths separate with /"
        )));
    }
    if path.split('/').any(|segment| segment == "..") {
        return Err(CyberError::InvalidArgument(format!(
            "the entry path {path:?} contains a .. segment"
        )));
    }
    if path.ends_with('/') {
        return Err(CyberError::InvalidArgument(format!(
            "the entry path {path:?} ends in a slash; directory entries are not written"
        )));
    }
    Ok(())
}

/// The `u32` form of an archive offset or size, refused at or above
/// `0xFFFFFFFF`: that value is the `ZIP64` marker, and this writer never
/// emits `ZIP64`.
///
/// # Errors
///
/// [`CyberError::LimitExceeded`] when `value` is at or above the bound, or
/// does not fit a `u32` at all.
pub(super) fn field_u32(value: usize, what: &str) -> Result<u32, CyberError> {
    if value >= ZIP64_BOUND {
        return Err(CyberError::LimitExceeded(format!(
            "the archive's {what} is {value}, at or above the 0xFFFFFFFF bound of a non-ZIP64 field; fewer or smaller entries fit under it"
        )));
    }
    u32::try_from(value).map_err(|error| {
        CyberError::LimitExceeded(format!(
            "the archive's {what} {value} does not fit in 32 bits: {error}"
        ))
    })
}

/// The `u16` form of a name length, refused when the path is longer than
/// the 16-bit length field can count.
///
/// # Errors
///
/// [`CyberError::LimitExceeded`] when `value` does not fit a `u16`.
pub(super) fn field_u16(value: usize, what: &str) -> Result<u16, CyberError> {
    u16::try_from(value).map_err(|error| {
        CyberError::LimitExceeded(format!(
            "the archive's {what} {value} does not fit its 16-bit field: {error}"
        ))
    })
}
