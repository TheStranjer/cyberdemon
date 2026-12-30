//! Reading `ZIP`/`PK3` archives: archives built by hand, entry by entry
//! and header by header, so every refusal and every format corner gets an
//! archive that exercises exactly it, and every read goes back through
//! [`read_zip`].
//!
//! The builders at the bottom assemble a whole archive — local headers
//! and bodies, the data descriptor a streaming writer leaves, the central
//! directory and the end-of-central-directory record — and the patch
//! helpers rewrite single fields after the fact, which is how the `ZIP64`
//! and lying-size tests make an archive disagree with itself.

use std::io::Write as _;

use crate::error::CyberError;
use crate::wad::bytes::Writer;
use crate::wad::zip::{MAX_UNCOMPRESSED_PER_ENTRY, ZipEntry, is_zip, read_zip};

/// The general-purpose flag that marks the local sizes as zero.
const DATA_DESCRIPTOR_FLAG: u16 = 0x0008;

/// One archive entry the tests build by hand: the raw name bytes, the
/// bytes that follow the local header, and the central-header numbers the
/// test controls — which is how the refusal tests make the archive lie.
struct Entry<'entry> {
    /// The raw name bytes as both headers carry them.
    name: &'entry [u8],
    /// The bytes stored after the local header: the payload for method 0,
    /// the raw `deflate` stream for method 8.
    body: &'entry [u8],
    /// The compression method number.
    method: u16,
    /// The general-purpose flags.
    flags: u16,
    /// The `CRC32` the central header declares.
    crc: u32,
    /// The compressed size the central header declares.
    compressed_size: u32,
    /// The uncompressed size the central header declares.
    uncompressed_size: u32,
}

impl<'entry> Entry<'entry> {
    /// An honest stored entry: the `CRC` and sizes are those of `payload`.
    fn stored(name: &'entry [u8], payload: &'entry [u8]) -> Self {
        Self {
            name,
            body: payload,
            method: 0,
            flags: 0,
            crc: crc32fast::hash(payload),
            compressed_size: length32(payload),
            uncompressed_size: length32(payload),
        }
    }

    /// An honest `deflate` entry: `stream` is the raw `deflate` encoding of
    /// `payload`, and the `CRC` and sizes are those of the decompressed
    /// bytes.
    fn deflated(name: &'entry [u8], payload: &'entry [u8], stream: &'entry [u8]) -> Self {
        Self {
            name,
            body: stream,
            method: 8,
            flags: 0,
            crc: crc32fast::hash(payload),
            compressed_size: length32(stream),
            uncompressed_size: length32(payload),
        }
    }

    /// A directory entry: a path ending in a slash, no payload.
    fn directory(name: &'entry [u8]) -> Self {
        Self {
            name,
            body: b"",
            method: 0,
            flags: 0,
            crc: 0,
            compressed_size: 0,
            uncompressed_size: 0,
        }
    }
}

/// The raw `deflate` stream of `payload`, the method-8 body form.
fn deflate(payload: &[u8]) -> Vec<u8> {
    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder
        .write_all(payload)
        .expect("the encoder accepts the payload");
    encoder.finish().expect("the encoder finishes")
}

/// The `u32` form of a test length, which always fits.
fn length32(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).expect("test lengths fit a u32")
}

/// The `u16` form of a test length, which always fits.
fn length16(bytes: &[u8]) -> u16 {
    u16::try_from(bytes.len()).expect("test lengths fit a u16")
}

/// The local file header for `entry`: signature, version, the entry's
/// flags and method, zero time and date, the `CRC` and sizes — zeroed when
/// the data-descriptor flag is set, as a streaming writer leaves them —
/// then the name length, a zero extra length and the name bytes.
fn local_header(entry: &Entry<'_>) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.put_bytes(b"PK\x03\x04");
    writer.put_u16(20);
    writer.put_u16(entry.flags);
    writer.put_u16(entry.method);
    writer.put_u16(0);
    writer.put_u16(0);
    if entry.flags & DATA_DESCRIPTOR_FLAG != 0 {
        writer.put_u32(0);
        writer.put_u32(0);
        writer.put_u32(0);
    } else {
        writer.put_u32(entry.crc);
        writer.put_u32(entry.compressed_size);
        writer.put_u32(entry.uncompressed_size);
    }
    writer.put_u16(length16(entry.name));
    writer.put_u16(0);
    writer.put_bytes(entry.name);
    writer.into_inner()
}

/// The data descriptor a streaming writer leaves after the payload when
/// the data-descriptor flag is set: signature, `CRC` and the two sizes.
fn data_descriptor(entry: &Entry<'_>) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.put_bytes(b"PK\x07\x08");
    writer.put_u32(entry.crc);
    writer.put_u32(entry.compressed_size);
    writer.put_u32(entry.uncompressed_size);
    writer.into_inner()
}

/// The central header for `entry` at `local_offset`, plus its name bytes:
/// every number is the honest one the reader is supposed to trust.
fn central_header(entry: &Entry<'_>, local_offset: u32) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.put_bytes(b"PK\x01\x02");
    writer.put_u16(45);
    writer.put_u16(20);
    writer.put_u16(entry.flags);
    writer.put_u16(entry.method);
    writer.put_u16(0);
    writer.put_u16(0);
    writer.put_u32(entry.crc);
    writer.put_u32(entry.compressed_size);
    writer.put_u32(entry.uncompressed_size);
    writer.put_u16(length16(entry.name));
    writer.put_u16(0);
    writer.put_u16(0);
    writer.put_u16(0);
    writer.put_u16(0);
    writer.put_u32(0);
    writer.put_u32(local_offset);
    writer.put_bytes(entry.name);
    writer.into_inner()
}

/// The end-of-central-directory record for `count` entries whose central
/// directory spans `cd_size` bytes from `cd_offset`, followed by `comment`.
fn end_of_central_directory(count: u16, cd_size: u32, cd_offset: u32, comment: &[u8]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.put_bytes(b"PK\x05\x06");
    writer.put_u16(0);
    writer.put_u16(0);
    writer.put_u16(count);
    writer.put_u16(count);
    writer.put_u32(cd_size);
    writer.put_u32(cd_offset);
    writer.put_u16(length16(comment));
    writer.put_bytes(comment);
    writer.into_inner()
}

/// Assembles a whole archive: every entry's local header and body, plus
/// its data descriptor when the flag asks for one, then the central
/// directory, then the end-of-central-directory record with `comment`.
fn archive(entries: &[Entry<'_>], comment: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut offsets = Vec::new();
    for entry in entries {
        offsets.push(length32(&out));
        out.extend_from_slice(&local_header(entry));
        out.extend_from_slice(entry.body);
        if entry.flags & DATA_DESCRIPTOR_FLAG != 0 {
            out.extend_from_slice(&data_descriptor(entry));
        }
    }
    let cd_offset = length32(&out);
    for (entry, offset) in entries.iter().zip(&offsets) {
        out.extend_from_slice(&central_header(entry, *offset));
    }
    let cd_size = length32(&out)
        .checked_sub(cd_offset)
        .expect("the directory follows the entries");
    let count = u16::try_from(entries.len()).expect("test archives are small");
    out.extend_from_slice(&end_of_central_directory(
        count, cd_size, cd_offset, comment,
    ));
    out
}

/// Writes `encoded` at `offset` in `bytes`; the callers pass a `to_le_bytes`
/// array, which is how the tests patch single fields after the fact.
fn write_le(bytes: &mut [u8], offset: usize, encoded: &[u8]) {
    let end = offset
        .checked_add(encoded.len())
        .expect("the offset plus the width fits");
    let target = bytes
        .get_mut(offset..end)
        .expect("the offset is inside the file");
    target.copy_from_slice(encoded);
}

/// The offset of the first central directory header in `bytes`.
fn central_directory_offset(bytes: &[u8]) -> usize {
    bytes
        .windows(4)
        .position(|window| *window == *b"PK\x01\x02")
        .expect("the test archives carry a central directory")
}

/// The refusal for `result`, asserted to be a `format_error`.
fn format_refusal(result: Result<Vec<ZipEntry>, CyberError>) -> CyberError {
    let error = result.expect_err("the archive is refused");
    assert_eq!(
        error.code(),
        "format_error",
        "the refusal is a format error"
    );
    error
}

#[test]
fn a_stored_entry_round_trips() {
    let payload = b"hello from a plain stored entry";
    let bytes = archive(&[Entry::stored(b"hello.txt", payload)], b"");
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "one entry comes back");
    assert_eq!(entries[0].path, "hello.txt", "the path round-trips");
    assert_eq!(entries[0].data, payload, "the payload round-trips");
}

#[test]
fn a_deflated_entry_round_trips() {
    let text = "the quick brown fox jumps over the lazy dog ".repeat(8);
    let payload = text.as_bytes();
    let stream = deflate(payload);
    let bytes = archive(&[Entry::deflated(b"maps/map01.lmp", payload, &stream)], b"");
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "one entry comes back");
    assert_eq!(entries[0].path, "maps/map01.lmp", "the path round-trips");
    assert_eq!(entries[0].data, payload, "the payload inflates back");
}

#[test]
fn stored_and_deflated_entries_mix_in_directory_order() {
    let payload = b"second file payload";
    let stream = deflate(b"first file payload");
    let first = Entry::deflated(b"a.txt", b"first file payload", &stream);
    let second = Entry::stored(b"b.txt", payload);
    let bytes = archive(&[first, second], b"");
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 2, "both entries come back");
    assert_eq!(entries[0].path, "a.txt", "directory order kept");
    assert_eq!(entries[1].path, "b.txt", "directory order kept");
}

#[test]
fn a_comment_after_the_eocd_is_accepted() {
    let payload = b"commented archive";
    let plain = archive(&[Entry::stored(b"a.txt", payload)], b"");
    let bytes = archive(
        &[Entry::stored(b"a.txt", payload)],
        b"built by hand for the tests",
    );
    assert!(
        bytes.len() > plain.len(),
        "the comment makes the file longer"
    );
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "the entry still comes back");
    assert_eq!(entries[0].data, payload, "the payload is intact");
}

#[test]
fn the_data_descriptor_flag_with_zero_local_sizes_is_accepted() {
    let payload = b"streamed payload with a data descriptor";
    let mut entry = Entry::stored(b"streamed.txt", payload);
    entry.flags = DATA_DESCRIPTOR_FLAG;
    let bytes = archive(&[entry], b"");
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "one entry comes back");
    assert_eq!(
        entries[0].data, payload,
        "the central sizes and CRC win over the zero local ones"
    );
}

#[test]
fn directory_entries_are_skipped() {
    let payload = b"a file among directories";
    let bytes = archive(
        &[
            Entry::directory(b"textures/"),
            Entry::stored(b"file.txt", payload),
            Entry::directory(b"empty/"),
        ],
        b"",
    );
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "only the file comes back");
    assert_eq!(entries[0].path, "file.txt", "the directory rows are gone");
    assert_eq!(entries[0].data, payload, "the file is intact");
}

#[test]
fn backslash_names_become_slashes() {
    let payload = b"windows-style names";
    let bytes = archive(
        &[
            Entry::stored(b"sprites\\player.pnk", payload),
            Entry::directory(b"maps\\"),
        ],
        b"",
    );
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "the backslash directory is skipped");
    assert_eq!(
        entries[0].path, "sprites/player.pnk",
        "the backslash became a slash"
    );
}

#[test]
fn leading_slashes_and_dot_slashes_are_stripped() {
    let bytes = archive(
        &[
            Entry::stored(b"/textures/foo.png", b"absolute"),
            Entry::stored(b"./sprites/bar.png", b"relative"),
        ],
        b"",
    );
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 2, "both entries come back");
    assert_eq!(
        entries[0].path, "textures/foo.png",
        "the leading slash went"
    );
    assert_eq!(entries[1].path, "sprites/bar.png", "the leading ./ went");
}

#[test]
fn duplicate_paths_keep_both_in_order() {
    let bytes = archive(
        &[
            Entry::stored(b"override.txt", b"first"),
            Entry::stored(b"override.txt", b"second"),
        ],
        b"",
    );
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 2, "both copies stay");
    assert_eq!(entries[0].data, b"first", "the first keeps its place");
    assert_eq!(entries[1].data, b"second", "the later one follows");
}

#[test]
fn invalid_utf8_names_decode_lossily() {
    let bytes = archive(&[Entry::stored(&[b'f', 0xE9, b'x'], b"lossy")], b"");
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(
        entries[0].path, "f\u{FFFD}x",
        "the invalid byte became a replacement character"
    );
}

#[test]
fn an_empty_archive_has_no_entries() {
    let bytes = archive(&[], b"");
    let entries = read_zip(&bytes).expect("the empty archive parses");
    assert!(entries.is_empty(), "no entries come back");
}

#[test]
fn is_zip_recognizes_both_opening_signatures() {
    assert!(is_zip(b"PK\x03\x04anything"), "a local header opens a ZIP");
    assert!(
        is_zip(&archive(&[], b"")),
        "an empty archive opens with the EOCD"
    );
    assert!(
        !is_zip(b"RIFF\0\0\0\0WAVEfmt "),
        "another format is not a ZIP"
    );
    assert!(!is_zip(b""), "nothing at all is not a ZIP");
}

#[test]
fn a_truncated_file_is_refused() {
    let bytes = archive(&[Entry::stored(b"a.txt", b"hello there")], b"");
    let cut = bytes.len().saturating_sub(30);
    let truncated = bytes.get(..cut).expect("the cut is inside the file");
    let error = format_refusal(read_zip(truncated));
    assert!(
        error.to_string().contains("end-of-central-directory"),
        "the truncation refusal names the record that ran out: {error}"
    );
}

#[test]
fn a_missing_eocd_is_refused() {
    let error = format_refusal(read_zip(b"not a zip file at all, just plain bytes"));
    assert!(
        error.to_string().contains("end-of-central-directory"),
        "the refusal names the missing record: {error}"
    );
}

#[test]
fn a_bad_crc_is_refused() {
    let mut entry = Entry::stored(b"a.txt", b"hello");
    entry.crc = entry.crc.wrapping_add(1);
    let bytes = archive(&[entry], b"");
    let error = format_refusal(read_zip(&bytes));
    assert!(
        error.to_string().contains("CRC32") && error.to_string().contains("a.txt"),
        "the refusal names the entry and the check: {error}"
    );
}

#[test]
fn a_wrong_declared_length_is_refused() {
    let payload = b"hello";
    let stream = deflate(payload);
    let mut entry = Entry::deflated(b"a.txt", payload, &stream);
    entry.uncompressed_size += 1;
    let bytes = archive(&[entry], b"");
    let error = format_refusal(read_zip(&bytes));
    assert!(
        error.to_string().contains("declares"),
        "the refusal names the disagreement: {error}"
    );
}

#[test]
fn a_stream_that_decodes_past_its_declared_size_is_refused() {
    let payload = b"a payload longer than the declaration allows";
    let stream = deflate(payload);
    let mut entry = Entry::deflated(b"a.txt", payload, &stream);
    entry.uncompressed_size = 3;
    let bytes = archive(&[entry], b"");
    let error = format_refusal(read_zip(&bytes));
    assert!(
        error.to_string().contains("decoded to 4 bytes"),
        "the cap stopped the stream one past the declaration: {error}"
    );
}

#[test]
fn an_unknown_method_is_refused_with_a_hint() {
    let mut entry = Entry::stored(b"a.txt", b"payload");
    entry.method = 12;
    let bytes = archive(&[entry], b"");
    let error = format_refusal(read_zip(&bytes));
    assert!(
        error.to_string().contains("a.txt") && error.to_string().contains("12"),
        "the refusal names the entry and the method: {error}"
    );
    assert!(
        error.hint().contains("deflate"),
        "the hint says to re-pack with deflate: {}",
        error.hint()
    );
}

#[test]
fn an_encrypted_entry_is_refused() {
    let mut entry = Entry::stored(b"secret.txt", b"payload");
    entry.flags = 0x0001;
    let bytes = archive(&[entry], b"");
    let error = format_refusal(read_zip(&bytes));
    assert!(
        error.to_string().contains("secret.txt") && error.to_string().contains("encrypted"),
        "the refusal names the entry: {error}"
    );
}

#[test]
fn a_parent_segment_path_is_refused() {
    for name in ["../escape.txt", "a/../../b.txt", ".."] {
        let bytes = archive(&[Entry::stored(name.as_bytes(), b"x")], b"");
        let error = format_refusal(read_zip(&bytes));
        assert!(
            error.to_string().contains(".."),
            "the refusal names the segment for {name:?}: {error}"
        );
    }
}

#[test]
fn an_empty_path_is_refused() {
    for name in ["", "/", "./"] {
        let bytes = archive(&[Entry::stored(name.as_bytes(), b"x")], b"");
        let error = format_refusal(read_zip(&bytes));
        assert!(
            error.to_string().contains("empty path"),
            "the refusal names the empty path for {name:?}: {error}"
        );
    }
}

#[test]
fn zip64_markers_are_refused() {
    let mut by_count = archive(&[Entry::stored(b"a.txt", b"x")], b"");
    let eocd = by_count
        .len()
        .checked_sub(22)
        .expect("the archive carries an EOCD");
    write_le(
        &mut by_count,
        eocd.checked_add(8).expect("inside the EOCD"),
        &0xFFFF_u16.to_le_bytes(),
    );
    write_le(
        &mut by_count,
        eocd.checked_add(10).expect("inside the EOCD"),
        &0xFFFF_u16.to_le_bytes(),
    );
    let count_refusal = format_refusal(read_zip(&by_count));
    assert!(
        count_refusal.to_string().contains("ZIP64"),
        "the entry count refusal says ZIP64: {count_refusal}"
    );

    for (field, name) in [
        (20, "compressed size"),
        (24, "uncompressed size"),
        (42, "local offset"),
    ] {
        let mut by_field = archive(&[Entry::stored(b"a.txt", b"x")], b"");
        let central = central_directory_offset(&by_field);
        write_le(
            &mut by_field,
            central
                .checked_add(field)
                .expect("inside the central header"),
            &0xFFFF_FFFF_u32.to_le_bytes(),
        );
        let field_refusal = format_refusal(read_zip(&by_field));
        assert!(
            field_refusal.to_string().contains("ZIP64"),
            "the {name} refusal says ZIP64: {field_refusal}"
        );
    }
}

#[test]
fn an_oversized_entry_is_refused_before_its_payload_is_read() {
    let declared = u32::try_from(MAX_UNCOMPRESSED_PER_ENTRY)
        .expect("the limit fits a u32")
        .saturating_add(1);
    let mut entry = Entry::stored(b"bomb.txt", b"small");
    entry.uncompressed_size = declared;
    let bytes = archive(&[entry], b"");
    let error = read_zip(&bytes).expect_err("the entry is refused");
    assert_eq!(
        error.code(),
        "limit_exceeded",
        "the refusal is a limit error: {error}"
    );
    assert!(
        error.to_string().contains("bomb.txt"),
        "the refusal names the entry: {error}"
    );
}
