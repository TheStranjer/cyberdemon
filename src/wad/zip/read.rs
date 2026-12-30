//! The walking of a `ZIP` archive: the end-of-central-directory scan, the
//! central and local header reads, the stored and `deflate` decodings and
//! the path rules, behind the two entry points [`read_zip`] and [`is_zip`].
//!
//! Every number is read through [`Reader`], little-endian like the rest of
//! the `wad` module. The sizes and the `CRC32` come from the central
//! header — the local ones may be zero when the data-descriptor flag is
//! set — and only the two length fields come from the local one. A lying
//! header cannot expand a `deflate` stream without bound: the decoder is
//! capped at the declared size plus one, and a decoded length or a `CRC`
//! that disagrees with the central header is a [`CyberError::Format`]
//! naming the entry. `ZIP64` archives are refused outright.

use std::io::Read as _;

use crate::error::CyberError;
use crate::wad::bytes::{Reader, u16_at, u32_to_usize};
use crate::wad::zip::{MAX_ENTRIES, MAX_TOTAL_UNCOMPRESSED, MAX_UNCOMPRESSED_PER_ENTRY, ZipEntry};

/// The four bytes that open a local file header.
const LOCAL_SIGNATURE: [u8; 4] = *b"PK\x03\x04";
/// The four bytes that open a central directory header.
const CENTRAL_SIGNATURE: [u8; 4] = *b"PK\x01\x02";
/// The four bytes that open the end-of-central-directory record.
const EOCD_SIGNATURE: [u8; 4] = *b"PK\x05\x06";

/// Bytes in the end-of-central-directory record before its comment.
const EOCD_LEN: usize = 22;
/// Offset of the comment-length field within the end-of-central-directory
/// record.
const EOCD_COMMENT_AT: usize = 20;
/// Bytes in every record signature this reader checks.
const SIGNATURE_LEN: usize = 4;
/// The longest comment the `u16` comment-length field can carry.
const MAX_COMMENT_LEN: usize = 0xFFFF;
/// Bytes between the local header's signature and its two length fields.
const LOCAL_SKIP_LEN: usize = 22;

/// The general-purpose flag that marks an entry encrypted.
const ENCRYPTED_FLAG: u16 = 0x0001;

/// The stored compression method: no compression at all.
const METHOD_STORED: u16 = 0;
/// The raw `deflate` compression method.
const METHOD_DEFLATED: u16 = 8;

/// The entry count that announces a `ZIP64` archive.
const ZIP64_COUNT_MARKER: u16 = 0xFFFF;
/// The size or offset that announces a `ZIP64` field.
const ZIP64_SIZE_MARKER: u32 = 0xFFFF_FFFF;

/// Whether `bytes` open a `ZIP` archive: the local file header signature,
/// or the end-of-central-directory record an empty archive starts with.
#[must_use]
#[inline]
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(&LOCAL_SIGNATURE) || bytes.starts_with(&EOCD_SIGNATURE)
}

/// Reads every file of a `ZIP`/`PK3` archive into memory: one [`ZipEntry`]
/// per central-directory entry, in directory order, directories skipped
/// and duplicate paths kept in order (a later one wins in the engine).
///
/// # Errors
///
/// [`CyberError::Format`] for a buffer that is not a readable archive: no
/// end-of-central-directory record, a bad signature, an encrypted entry,
/// an unknown compression method, a `..` or empty path, a `ZIP64` marker,
/// a truncated payload, a decoded length or a `CRC32` that disagrees with
/// the central header. [`CyberError::LimitExceeded`] past the entry,
/// per-entry and total uncompressed-size limits.
#[inline]
pub fn read_zip(bytes: &[u8]) -> Result<Vec<ZipEntry>, CyberError> {
    let directory = parse_end_of_central_directory(bytes)?;
    let mut reader = Reader::at(bytes, directory.cd_offset);
    let mut entries = Vec::new();
    let mut total = 0_usize;
    for _ in 0..directory.entries {
        if let Some(entry) = read_entry(bytes, &mut reader)? {
            total = add_to_total(total, entry.data.len())?;
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// One central-directory entry, parsed and path-normalized, ready for its
/// payload read or its refusal.
struct CentralEntry {
    /// The general-purpose flags.
    flags: u16,
    /// The compression method number.
    method: u16,
    /// The `CRC32` the payload must produce.
    crc: u32,
    /// The compressed size the payload occupies in the file.
    compressed_size: u32,
    /// The uncompressed size the payload must decode to.
    uncompressed_size: u32,
    /// The offset of the entry's local file header.
    local_offset: u32,
    /// The normalized path.
    path: String,
}

/// The parsed end-of-central-directory record: the entry count and the
/// central directory's offset, with every `ZIP64`, limit and bounds
/// refusal raised here.
struct CentralDirectory {
    /// The number of central-directory entries the record declares.
    entries: u16,
    /// The offset the central directory starts at.
    cd_offset: usize,
}

/// Finds the end-of-central-directory record and parses it: the scan
/// walks at most 65557 bytes back from the end of `bytes` and accepts the
/// signature whose comment length reaches exactly the end of the file.
///
/// # Errors
///
/// [`CyberError::Format`] when no record matches, when an entry count is
/// the `ZIP64` marker, or when the central directory does not fit inside
/// the file; [`CyberError::LimitExceeded`] past the entry limit or when a
/// `u32` offset does not fit a `usize`.
fn parse_end_of_central_directory(bytes: &[u8]) -> Result<CentralDirectory, CyberError> {
    let eocd_pos = find_eocd(bytes)?;
    let mut reader = Reader::at(bytes, eocd_pos);
    expect_signature(
        &mut reader,
        EOCD_SIGNATURE,
        "end-of-central-directory record",
    )?;
    reader.read_u16()?;
    reader.read_u16()?;
    let entries_here = reader.read_u16()?;
    let entries_total = reader.read_u16()?;
    let cd_size = reader.read_u32()?;
    let cd_offset = reader.read_u32()?;
    reader.read_u16()?;
    if entries_here == ZIP64_COUNT_MARKER || entries_total == ZIP64_COUNT_MARKER {
        return Err(zip64_refusal("the entry count is 0xFFFF"));
    }
    if usize::from(entries_total) > MAX_ENTRIES {
        return Err(CyberError::LimitExceeded(format!(
            "the archive declares {entries_total} entries, over the {MAX_ENTRIES}-entry limit"
        )));
    }
    let cd_start = u32_to_usize(cd_offset)?;
    let cd_span = u32_to_usize(cd_size)?;
    if cd_start
        .checked_add(cd_span)
        .is_none_or(|end| end > bytes.len())
    {
        return Err(CyberError::Format(
            "the central directory does not fit inside the file".to_owned(),
        ));
    }
    Ok(CentralDirectory {
        entries: entries_total,
        cd_offset: cd_start,
    })
}

/// Reads one central-directory entry and its payload; `None` for a
/// directory entry, whose path ends in a slash and which is skipped.
///
/// # Errors
///
/// [`CyberError::Format`] for a bad header signature, a `ZIP64` size or
/// offset, an encrypted entry, an unknown compression method, a bad path,
/// a truncated or lying payload; [`CyberError::LimitExceeded`] past the
/// per-entry uncompressed limit.
fn read_entry(bytes: &[u8], directory: &mut Reader<'_>) -> Result<Option<ZipEntry>, CyberError> {
    let entry = parse_central_entry(directory)?;
    if entry.compressed_size == ZIP64_SIZE_MARKER
        || entry.uncompressed_size == ZIP64_SIZE_MARKER
        || entry.local_offset == ZIP64_SIZE_MARKER
    {
        return Err(zip64_refusal("a size or offset is 0xFFFFFFFF"));
    }
    if entry.path.ends_with('/') {
        return Ok(None);
    }
    if entry.flags & ENCRYPTED_FLAG != 0 {
        return Err(CyberError::Format(format!(
            "entry {:?} is encrypted; the reader does not decrypt archives",
            entry.path
        )));
    }
    if entry.method != METHOD_STORED && entry.method != METHOD_DEFLATED {
        return Err(CyberError::Format(format!(
            "entry {:?} uses compression method {}, which is neither stored (0) nor deflate (8)",
            entry.path, entry.method
        ))
        .with_hint("re-pack the archive with deflate compression"));
    }
    let declared = u32_to_usize(entry.uncompressed_size)?;
    if declared > MAX_UNCOMPRESSED_PER_ENTRY {
        return Err(CyberError::LimitExceeded(format!(
            "entry {:?} declares {declared} uncompressed bytes, over the {MAX_UNCOMPRESSED_PER_ENTRY}-byte per-entry limit",
            entry.path
        )));
    }
    let data = read_payload(bytes, &entry)?;
    Ok(Some(ZipEntry {
        path: entry.path,
        data,
    }))
}

/// Parses one 46-byte central header plus its name, extra and comment,
/// and normalizes the name into the entry's path.
///
/// # Errors
///
/// [`CyberError::Format`] for a bad signature, a truncated header or a
/// path the rules refuse; the `u32` length fields cannot overflow a
/// `usize` on any target this crate builds for.
fn parse_central_entry(directory: &mut Reader<'_>) -> Result<CentralEntry, CyberError> {
    expect_signature(directory, CENTRAL_SIGNATURE, "central directory entry")?;
    directory.read_u16()?;
    directory.read_u16()?;
    let flags = directory.read_u16()?;
    let method = directory.read_u16()?;
    directory.read_u16()?;
    directory.read_u16()?;
    let crc = directory.read_u32()?;
    let compressed_size = directory.read_u32()?;
    let uncompressed_size = directory.read_u32()?;
    let name_len = directory.read_u16()?;
    let extra_len = directory.read_u16()?;
    let comment_len = directory.read_u16()?;
    directory.read_u16()?;
    directory.read_u16()?;
    directory.read_u32()?;
    let local_offset = directory.read_u32()?;
    let name = directory.read_bytes(usize::from(name_len))?;
    directory.read_bytes(usize::from(extra_len))?;
    directory.read_bytes(usize::from(comment_len))?;
    let path = normalize_path(name)?;
    Ok(CentralEntry {
        flags,
        method,
        crc,
        compressed_size,
        uncompressed_size,
        local_offset,
        path,
    })
}

/// Reads one entry's payload at its local file header: the two lengths
/// from the local header, the sizes and the `CRC32` from the central one,
/// the bytes decoded by method and checked against both.
///
/// # Errors
///
/// [`CyberError::Format`] for a bad local signature, a truncated header
/// or payload, a stream that does not inflate, a decoded length or a
/// `CRC32` that disagrees with the central header; [`CyberError::Internal`]
/// when the local lengths overflow a `usize`, which cannot happen on any
/// realistic target.
fn read_payload(bytes: &[u8], entry: &CentralEntry) -> Result<Vec<u8>, CyberError> {
    let local_offset = u32_to_usize(entry.local_offset)?;
    let mut local = Reader::at(bytes, local_offset);
    expect_signature(&mut local, LOCAL_SIGNATURE, "local file header")?;
    local.read_bytes(LOCAL_SKIP_LEN)?;
    let local_name_len = local.read_u16()?;
    let local_extra_len = local.read_u16()?;
    let skipped = usize::from(local_name_len)
        .checked_add(usize::from(local_extra_len))
        .ok_or_else(|| {
            CyberError::Internal("the local header lengths overflow a usize".to_owned())
        })?;
    local.read_bytes(skipped)?;
    let compressed = local.read_bytes(u32_to_usize(entry.compressed_size)?)?;
    let data = decode_payload(compressed, entry)?;
    let declared = u32_to_usize(entry.uncompressed_size)?;
    if data.len() != declared {
        return Err(CyberError::Format(format!(
            "entry {:?} decoded to {} bytes; the central header declares {declared}",
            entry.path,
            data.len()
        )));
    }
    let computed = crc32fast::hash(&data);
    if computed != entry.crc {
        return Err(CyberError::Format(format!(
            "entry {:?} fails its CRC32 check: the central header declares {:#010X}, the bytes compute {computed:#010X}",
            entry.path, entry.crc
        )));
    }
    Ok(data)
}

/// Decodes one entry's compressed bytes: the stored bytes pass through,
/// method 8 inflates through a decoder capped at the declared size plus
/// one, so a lying header cannot expand without bound.
///
/// # Errors
///
/// [`CyberError::Format`] when the stream does not inflate; the length
/// disagreement with the declared size is caught by the caller.
fn decode_payload(compressed: &[u8], entry: &CentralEntry) -> Result<Vec<u8>, CyberError> {
    if entry.method == METHOD_STORED {
        return Ok(compressed.to_vec());
    }
    let cap = u64::from(entry.uncompressed_size) + 1;
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(compressed)
        .take(cap)
        .read_to_end(&mut out)
        .map_err(|error| {
            CyberError::Format(format!("entry {:?} does not inflate: {error}", entry.path))
        })?;
    Ok(out)
}

/// Normalizes one entry name into its path: decoded as `UTF-8`, lossy when
/// invalid, backslashes turned into slashes, leading slashes and `./`
/// stripped.
///
/// # Errors
///
/// [`CyberError::Format`] for an empty path or a `..` segment.
fn normalize_path(name: &[u8]) -> Result<String, CyberError> {
    let decoded = String::from_utf8_lossy(name);
    let slashed = decoded.replace('\\', "/");
    let trimmed = slashed.trim_start_matches('/').trim_start_matches("./");
    if trimmed.is_empty() {
        return Err(CyberError::Format(format!(
            "entry {decoded:?} has an empty path after normalization"
        )));
    }
    if trimmed.split('/').any(|segment| segment == "..") {
        return Err(CyberError::Format(format!(
            "entry path {trimmed:?} contains a .. segment"
        )));
    }
    Ok(trimmed.to_owned())
}

/// The offset of the end-of-central-directory record: the scan walks at
/// most 65557 bytes back from the end of `bytes` and accepts the first
/// signature whose comment length reaches exactly the end of the file.
///
/// # Errors
///
/// [`CyberError::Format`] when no record matches.
fn find_eocd(bytes: &[u8]) -> Result<usize, CyberError> {
    let len = bytes.len();
    let last = len.saturating_sub(EOCD_LEN);
    let first = len.saturating_sub(EOCD_LEN + MAX_COMMENT_LEN);
    for pos in (first..=last).rev() {
        if eocd_matches_at(bytes, pos) {
            return Ok(pos);
        }
    }
    Err(missing_eocd(len))
}

/// Whether a record with the `EOCD` signature sits at `pos` and its
/// comment length reaches exactly the end of `bytes`.
fn eocd_matches_at(bytes: &[u8], pos: usize) -> bool {
    if !has_signature(bytes, pos, EOCD_SIGNATURE) {
        return false;
    }
    let Some(comment_at) = pos.checked_add(EOCD_COMMENT_AT) else {
        return false;
    };
    let Ok(comment_len) = u16_at(bytes, comment_at) else {
        return false;
    };
    bytes
        .len()
        .checked_sub(pos)
        .and_then(|rest| rest.checked_sub(EOCD_LEN))
        .is_some_and(|bytes_left| bytes_left == usize::from(comment_len))
}

/// Whether the four signature bytes sit at `offset` in `bytes`.
fn has_signature(bytes: &[u8], offset: usize, signature: [u8; 4]) -> bool {
    offset
        .checked_add(SIGNATURE_LEN)
        .is_some_and(|end| bytes.get(offset..end) == Some(signature.as_slice()))
}

/// Consumes a four-byte signature and refuses any other bytes, `what`
/// naming the record the signature opens.
///
/// # Errors
///
/// [`CyberError::Format`] for a truncated buffer or the wrong bytes.
fn expect_signature(
    reader: &mut Reader<'_>,
    signature: [u8; 4],
    what: &str,
) -> Result<(), CyberError> {
    let bytes = reader.read_array::<4>()?;
    if bytes != signature {
        return Err(CyberError::Format(format!(
            "expected the {what} signature, found {bytes:?} instead of {signature:?}"
        )));
    }
    Ok(())
}

/// Adds one entry's decoded size to the running total, refusing past the
/// total uncompressed limit.
///
/// # Errors
///
/// [`CyberError::LimitExceeded`] when the sum overflows a `usize` or
/// passes [`MAX_TOTAL_UNCOMPRESSED`].
fn add_to_total(total: usize, added: usize) -> Result<usize, CyberError> {
    let sum = total.checked_add(added).ok_or_else(|| {
        CyberError::LimitExceeded("the archive's uncompressed size overflows the total".to_owned())
    })?;
    if sum > MAX_TOTAL_UNCOMPRESSED {
        return Err(CyberError::LimitExceeded(format!(
            "the archive's uncompressed bytes reach {sum}, over the {MAX_TOTAL_UNCOMPRESSED}-byte total limit"
        )));
    }
    Ok(sum)
}

/// The `ZIP64` refusal, with `detail` naming the marker that tripped it.
fn zip64_refusal(detail: &str) -> CyberError {
    CyberError::Format(format!(
        "ZIP64 is not supported: {detail}; re-pack the archive without ZIP64"
    ))
}

/// The refusal for a buffer whose last 65557 bytes hold no end-of-central-
/// directory record.
fn missing_eocd(len: usize) -> CyberError {
    CyberError::Format(format!(
        "no end-of-central-directory record in the last {} bytes of the {len}-byte file; the file is not a ZIP or PK3 archive",
        EOCD_LEN + MAX_COMMENT_LEN
    ))
}
