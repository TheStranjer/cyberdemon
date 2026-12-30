//! Writing `ZIP`/`PK3` archives: the round trips back through the reader,
//! the determinism of the bytes, the stored-or-deflate choice, the
//! hand-checked layout of a one-entry archive and every refusal the writer
//! raises.

use crate::error::CyberError;
use crate::wad::zip::write::field_u32;
use crate::wad::zip::{MAX_ENTRIES, ZipEntry, is_zip, read_zip, write_zip};

/// One entry the tests write: a path and its payload.
fn entry(path: &str, data: &[u8]) -> ZipEntry {
    ZipEntry {
        path: path.to_owned(),
        data: data.to_owned(),
    }
}

/// A deterministic payload no `deflate` pass can shrink: all 256 byte
/// values once each, so every symbol needs at least an eight-bit code and
/// the stream can only grow.
fn incompressible() -> Vec<u8> {
    (0..=0xFF_u8).collect()
}

/// The refusal `write_zip` gives for `entries`, asserted to carry `code`.
fn refusal(entries: &[ZipEntry], code: &str) -> CyberError {
    let error = write_zip(entries).expect_err("the archive is refused");
    assert_eq!(error.code(), code, "the refusal carries its code");
    error
}

/// The offset of the first central directory header in `bytes`.
fn first_central_offset(bytes: &[u8]) -> usize {
    bytes
        .windows(4)
        .position(|window| *window == *b"PK\x01\x02")
        .expect("the archive carries a central directory")
}

/// The little-endian `u16` at `offset` in `bytes`.
fn read_le_u16(bytes: &[u8], offset: usize) -> u16 {
    let end = offset.checked_add(2).expect("two bytes follow");
    u16::from_le_bytes(
        bytes[offset..end]
            .try_into()
            .expect("the slice is two bytes"),
    )
}

/// The little-endian `u32` at `offset` in `bytes`.
fn read_le_u32(bytes: &[u8], offset: usize) -> u32 {
    let end = offset.checked_add(4).expect("four bytes follow");
    u32::from_le_bytes(
        bytes[offset..end]
            .try_into()
            .expect("the slice is four bytes"),
    )
}

/// The `u16` central-directory field `offset` bytes past the header's
/// signature: the flags sit at 8 and the method at 10.
fn central_u16(bytes: &[u8], offset: usize) -> u16 {
    let field = first_central_offset(bytes)
        .checked_add(offset)
        .expect("the field offset fits");
    read_le_u16(bytes, field)
}

/// The `u32` central-directory field `offset` bytes past the header's
/// signature: the compressed size sits at 20.
fn central_u32(bytes: &[u8], offset: usize) -> u32 {
    let field = first_central_offset(bytes)
        .checked_add(offset)
        .expect("the field offset fits");
    read_le_u32(bytes, field)
}

#[test]
fn an_empty_archive_round_trips() {
    let bytes = write_zip(&[]).expect("the empty archive writes");
    assert!(is_zip(&bytes), "the empty archive opens with the EOCD");
    let entries = read_zip(&bytes).expect("the empty archive parses");
    assert!(entries.is_empty(), "no entries come back");
}

#[test]
fn a_stored_entry_round_trips() {
    let payload = incompressible();
    let bytes = write_zip(&[entry("noise.bin", &payload)]).expect("the entry writes");
    assert!(is_zip(&bytes), "the archive opens with a local header");
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "one entry comes back");
    assert_eq!(entries[0].path, "noise.bin", "the path round-trips");
    assert_eq!(entries[0].data, payload, "the payload round-trips");
}

#[test]
fn a_deflated_entry_round_trips() {
    let text = "the quick brown fox jumps over the lazy dog ".repeat(16);
    let payload = text.as_bytes();
    let bytes = write_zip(&[entry("maps/map01.lmp", payload)]).expect("the entry writes");
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "one entry comes back");
    assert_eq!(entries[0].path, "maps/map01.lmp", "the path round-trips");
    assert_eq!(entries[0].data, payload, "the payload inflates back");
}

#[test]
fn nested_paths_round_trip_in_order() {
    let entries_in = vec![
        entry("textures/foo/bar.png", b"pixel data"),
        entry("maps/map01.lmp", b"map blob"),
        entry("DECORATE.zsc", b"class Test"),
    ];
    let bytes = write_zip(&entries_in).expect("the archive writes");
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 3, "every entry comes back");
    let paths: Vec<&str> = entries.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["textures/foo/bar.png", "maps/map01.lmp", "DECORATE.zsc"],
        "the directory order is kept"
    );
    assert_eq!(entries[0].data, b"pixel data", "the payloads are intact");
    assert_eq!(entries[2].data, b"class Test", "the payloads are intact");
}

#[test]
fn a_non_ascii_name_sets_the_utf8_flag_and_round_trips() {
    // "héllo.txt" in `UTF-8`, spelled in byte escapes so no source literal
    // carries a non-`ASCII` character.
    let name = String::from_utf8(vec![
        b'h', 0xC3, 0xA9, b'l', b'l', b'o', b'.', b't', b'x', b't',
    ])
    .expect("the bytes spell UTF-8");
    let bytes = write_zip(&[entry(&name, b"unicode payload")]).expect("the entry writes");
    assert_eq!(
        read_le_u16(&bytes, 6),
        0x0800,
        "the local header sets the UTF-8 flag bit"
    );
    assert_eq!(
        central_u16(&bytes, 8),
        0x0800,
        "the central header sets the same flag"
    );
    let entries = read_zip(&bytes).expect("the archive parses");
    assert_eq!(entries.len(), 1, "one entry comes back");
    assert_eq!(entries[0].path, name, "the UTF-8 path round-trips");
    assert_eq!(
        entries[0].data, b"unicode payload",
        "the payload round-trips"
    );
}

#[test]
fn the_same_entries_give_identical_bytes() {
    let entries_in = vec![
        entry("a.txt", b"first file"),
        entry("textures/b.png", &incompressible()),
        entry("maps/c.lmp", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
    ];
    let first = write_zip(&entries_in).expect("the first write");
    let second = write_zip(&entries_in).expect("the second write");
    assert_eq!(
        first, second,
        "the writer is a pure function of its entries"
    );
}

#[test]
fn a_compressible_payload_really_shrinks() {
    let text = "the quick brown fox jumps over the lazy dog ".repeat(32);
    let payload = text.as_bytes();
    let bytes = write_zip(&[entry("repeat.txt", payload)]).expect("the entry writes");
    assert_eq!(
        central_u16(&bytes, 10),
        8,
        "the smaller stream wins the deflate method"
    );
    let declared = u32::try_from(payload.len()).expect("the test payload fits a u32");
    assert!(
        central_u32(&bytes, 20) < declared,
        "the deflate stream is smaller than the payload"
    );
}

#[test]
fn an_incompressible_payload_is_stored() {
    let payload = incompressible();
    let bytes = write_zip(&[entry("noise.bin", &payload)]).expect("the entry writes");
    assert_eq!(
        central_u16(&bytes, 10),
        0,
        "method 0 stores the payload the deflate stream cannot beat"
    );
    let declared = u32::try_from(payload.len()).expect("the test payload fits a u32");
    assert_eq!(
        central_u32(&bytes, 20),
        declared,
        "the stored size is the payload's own"
    );
    assert!(
        bytes.windows(payload.len()).any(|window| window == payload),
        "the payload bytes sit in the archive verbatim"
    );
}

#[test]
fn the_one_entry_archive_is_the_hand_checked_bytes() {
    // "a.txt" holding "hi": stored, because the deflate stream of two
    // bytes is longer than the two bytes. Every field is spelled out at
    // its offset, the `CRC32` of "hi" included.
    let bytes = write_zip(&[entry("a.txt", b"hi")]).expect("the entry writes");
    let expected: Vec<u8> = vec![
        // the local file header
        0x50, 0x4B, 0x03, 0x04, // local signature
        0x14, 0x00, // version needed: 2.0
        0x00, 0x00, // flags: an ASCII name carries none
        0x00, 0x00, // method 0: stored
        0x00, 0x00, // time: midnight
        0x21, 0x00, // date: 1980-01-01
        0xAC, 0x2A, 0x93, 0xD8, // CRC32 of "hi"
        0x02, 0x00, 0x00, 0x00, // compressed size: 2
        0x02, 0x00, 0x00, 0x00, // uncompressed size: 2
        0x05, 0x00, // name length: 5
        0x00, 0x00, // no extra field
        0x61, 0x2E, 0x74, 0x78, 0x74, // "a.txt"
        0x68, 0x69, // "hi"
        // the central directory header
        0x50, 0x4B, 0x01, 0x02, // central signature
        0x14, 0x00, // version made by: 2.0
        0x14, 0x00, // version needed: 2.0
        0x00, 0x00, // flags
        0x00, 0x00, // method 0
        0x00, 0x00, // time
        0x21, 0x00, // date
        0xAC, 0x2A, 0x93, 0xD8, // CRC32 of "hi"
        0x02, 0x00, 0x00, 0x00, // compressed size
        0x02, 0x00, 0x00, 0x00, // uncompressed size
        0x05, 0x00, // name length
        0x00, 0x00, // extra length
        0x00, 0x00, // comment length
        0x00, 0x00, // disk number start
        0x00, 0x00, // internal attributes
        0x00, 0x00, 0x00, 0x00, // external attributes
        0x00, 0x00, 0x00, 0x00, // local header offset: 0
        0x61, 0x2E, 0x74, 0x78, 0x74, // "a.txt"
        // the end-of-central-directory record
        0x50, 0x4B, 0x05, 0x06, // EOCD signature
        0x00, 0x00, // disk
        0x00, 0x00, // central directory disk
        0x01, 0x00, // entries on this disk
        0x01, 0x00, // entries total
        0x33, 0x00, 0x00, 0x00, // central directory size: 51
        0x25, 0x00, 0x00, 0x00, // central directory offset: 37
        0x00, 0x00, // no comment
    ];
    assert_eq!(
        bytes,
        expected,
        "the archive is exactly the hand-checked layout, {} bytes",
        expected.len()
    );
}

#[test]
fn an_empty_path_is_refused() {
    let error = refusal(&[entry("", b"x")], "invalid_argument");
    assert!(
        error.to_string().contains("empty"),
        "the refusal names the rule: {error}"
    );
}

#[test]
fn an_absolute_path_is_refused() {
    for path in ["/textures/foo.png", "//double.png"] {
        let error = refusal(&[entry(path, b"x")], "invalid_argument");
        assert!(
            error.to_string().contains("absolute"),
            "the refusal names the rule for {path:?}: {error}"
        );
    }
}

#[test]
fn a_backslash_path_is_refused() {
    let error = refusal(&[entry("sprites\\player.pnk", b"x")], "invalid_argument");
    assert!(
        error.to_string().contains("backslash"),
        "the refusal names the rule: {error}"
    );
}

#[test]
fn a_parent_segment_path_is_refused() {
    for path in ["../escape.txt", "a/../../b.txt", ".."] {
        let error = refusal(&[entry(path, b"x")], "invalid_argument");
        assert!(
            error.to_string().contains(".."),
            "the refusal names the segment for {path:?}: {error}"
        );
    }
}

#[test]
fn a_directory_path_is_refused() {
    let error = refusal(&[entry("textures/", b"")], "invalid_argument");
    assert!(
        error.to_string().contains("slash"),
        "the refusal names the rule: {error}"
    );
}

#[test]
fn a_case_insensitive_collision_is_refused_naming_both() {
    for (first, second) in [
        ("Textures/Foo.PNG", "textures/foo.png"),
        ("override.txt", "OVERRIDE.TXT"),
        ("same.txt", "same.txt"),
    ] {
        let entries_in = vec![entry(first, b"one"), entry(second, b"two")];
        let error = refusal(&entries_in, "invalid_argument");
        let message = error.to_string();
        assert!(
            message.contains(first),
            "the refusal names the first path {first:?}: {message}"
        );
        assert!(
            message.contains(second),
            "the refusal names the second path {second:?}: {message}"
        );
    }
}

#[test]
fn over_the_entry_limit_is_refused() {
    let entries_in: Vec<ZipEntry> = (0..=MAX_ENTRIES)
        .map(|index| entry(&format!("f{index}.txt"), b""))
        .collect();
    let error = refusal(&entries_in, "limit_exceeded");
    let needle = format!("{MAX_ENTRIES}-entry");
    assert!(
        error.to_string().contains(needle.as_str()),
        "the refusal names the limit: {error}"
    );
}

#[test]
fn the_entry_limit_itself_is_written() {
    let entries_in: Vec<ZipEntry> = (0..MAX_ENTRIES)
        .map(|index| entry(&format!("f{index}.txt"), b""))
        .collect();
    let bytes = write_zip(&entries_in).expect("the limit-count archive writes");
    let entries = read_zip(&bytes).expect("the limit-count archive parses");
    assert_eq!(
        entries.len(),
        MAX_ENTRIES,
        "every entry comes back at the limit"
    );
}

#[test]
fn a_path_longer_than_its_length_field_is_refused() {
    let long_name = "x".repeat(0x1_0000);
    let error = refusal(&[entry(&long_name, b"")], "limit_exceeded");
    assert!(
        error.to_string().contains("16-bit"),
        "the refusal names the field: {error}"
    );
}

#[test]
fn the_field_helpers_refuse_their_bounds() {
    assert_eq!(
        field_u32(0xFFFF_FFFE, "size").expect("one below the bound converts"),
        0xFFFF_FFFE,
        "the top value a non-ZIP64 field carries"
    );
    for value in [0xFFFF_FFFF_usize, 0x1_0000_0000] {
        let error = field_u32(value, "offset").expect_err("the bound is refused");
        assert_eq!(
            error.code(),
            "limit_exceeded",
            "the refusal is a limit error for {value}"
        );
        assert!(
            error.to_string().contains("0xFFFFFFFF"),
            "the message names the bound: {error}"
        );
    }
}
