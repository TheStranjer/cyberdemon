//! Unit tests for the ACS `BEHAVIOR` reader: the two real `acc` samples
//! rebuilt byte for byte, the old directory layout, the plain extended
//! layout with flags and names, the `LOAD` chunk, the synthesized minimal
//! lump, every damage warning and every refusal.

use super::{AcsScript, kind_of, parse_behavior};
use crate::wad::bytes::Writer;

/// The real `acc` 1.60 sample rebuilt byte for byte: 128 bytes, `dir` =
/// 108, chunks from 24 to 100 holding `SPTR` (16), `SNAM` (16) and `STRL`
/// (20), the chunk-start field 24 at 100 and the `ACSe` marker at 104.
fn acc_sample() -> Vec<u8> {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(108_u32);
    lump.put_bytes(&[0_u8; 16]);
    lump.put_bytes(b"SPTR");
    lump.put_u32(16_u32);
    lump.put_bytes(&[0x01, 0x00, 0x00, 0x01, 0x08, 0x00, 0x00, 0x00]);
    lump.put_bytes(&[0xFF, 0xFF, 0x04, 0x00, 0x0E, 0x00, 0x00, 0x00]);
    lump.put_bytes(b"SNAM");
    lump.put_u32(16_u32);
    lump.put_u32(1_u32);
    lump.put_u32(8_u32);
    lump.put_bytes(b"Hello\0\0\0");
    lump.put_bytes(b"STRL");
    lump.put_u32(20_u32);
    lump.put_bytes(&[0_u8; 20]);
    lump.put_u32(24_u32);
    lump.put_bytes(b"ACSe");
    lump.put_bytes(&[0_u8; 20]);
    lump.into_inner()
}

/// The library sample rebuilt byte for byte: `dir` = 64, chunks from 12
/// holding `FUNC` (8), `FNAM` (12) with the single function `f` and `ALIB`
/// (0), the chunk-start field 12 at 56 and the `ACSe` marker at 60.
fn library_sample() -> Vec<u8> {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(64_u32);
    lump.put_bytes(&[0_u8; 4]);
    lump.put_bytes(b"FUNC");
    lump.put_u32(8_u32);
    lump.put_bytes(&[0_u8; 8]);
    lump.put_bytes(b"FNAM");
    lump.put_u32(12_u32);
    lump.put_bytes(&[
        0x01, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x66, 0x00, 0x00, 0x00,
    ]);
    lump.put_bytes(b"ALIB");
    lump.put_u32(0_u32);
    lump.put_u32(12_u32);
    lump.put_bytes(b"ACSe");
    lump.put_bytes(&[0_u8; 16]);
    lump.into_inner()
}

/// The old-layout lump: `dir` = 8, two script records, stored number 1
/// (closed script 1, two arguments) and stored number 1005 (open script
/// 5, three arguments).
fn old_sample() -> Vec<u8> {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(8_u32);
    lump.put_u32(2_u32);
    lump.put_u32(1_u32);
    lump.put_u32(4_u32);
    lump.put_u32(2_u32);
    lump.put_u32(1005_u32);
    lump.put_u32(16_u32);
    lump.put_u32(3_u32);
    lump.into_inner()
}

/// The plain extended lump: magic `ACSE`, `dir` = 8, `SPTR` with a kill
/// script 3 (five arguments, flagged net and clientside), an enter script
/// -1 named `Hi` and a type-9 script reading as `unknown`.
fn plain_sample() -> Vec<u8> {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACSE");
    lump.put_u32(8_u32);
    lump.put_bytes(b"SPTR");
    lump.put_u32(36_u32);
    lump.put_bytes(&[
        0x03, 0x00, 0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    ]);
    lump.put_bytes(&[
        0xFF, 0xFF, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    lump.put_bytes(&[
        0x07, 0x00, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ]);
    lump.put_bytes(b"SFLG");
    lump.put_u32(4_u32);
    lump.put_bytes(&[0x03, 0x00, 0x03, 0x00]);
    lump.put_bytes(b"SNAM");
    lump.put_u32(12_u32);
    lump.put_u32(1_u32);
    lump.put_u32(8_u32);
    lump.put_bytes(b"Hi\0\0");
    lump.into_inner()
}

/// The minimal `BEHAVIOR` lump cyberdemon itself writes for `Hexen` maps
/// without one: the `ACS\0` magic, a `u32` script offset of 8, a `u32`
/// script count of 0 and a `u32` string count of 0 (the same bytes
/// `crate::wad::map::hexen` writes).
const MINIMAL_HEXEN_BEHAVIOR: [u8; 16] = [b'A', b'C', b'S', 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[test]
fn the_hidden_extended_sample_reads_both_scripts() {
    let lump = acc_sample();
    assert_eq!(lump.len(), 128_usize, "the sample is 128 bytes");
    let module = parse_behavior(&lump).expect("the real sample parses");
    assert_eq!(module.format, "ACS0", "the ACS\\0 magic reads as ACS0");
    assert!(
        module.warnings.is_empty(),
        "an undamaged lump warns of nothing"
    );
    assert_eq!(
        module.scripts,
        vec![
            AcsScript {
                number: Some(1_i32),
                name: None,
                kind: "closed",
                args: 1,
                net: false,
                clientside: false,
            },
            AcsScript {
                number: None,
                name: Some("Hello".to_owned()),
                kind: "enter",
                args: 0,
                net: false,
                clientside: false,
            },
        ],
        "script 1 is closed with one argument; script -1 is the enter script named Hello"
    );
    assert!(module.functions.is_empty(), "the sample lists no functions");
    assert!(module.libraries.is_empty(), "the sample lists no libraries");
    assert!(module.has_script(1), "script 1 exists");
    assert!(!module.has_script(2), "script 2 does not");
    assert!(
        !module.has_script(-1),
        "the named script carries no number to match"
    );
    assert!(module.has_named("Hello"), "the name matches as written");
    assert!(module.has_named("hELLO"), "the name ignores ASCII case");
    assert!(!module.has_named("Door"), "an absent name does not match");
}

#[test]
fn the_library_sample_reads_one_function() {
    let lump = library_sample();
    assert_eq!(lump.len(), 80_usize, "the library sample is 80 bytes");
    let module = parse_behavior(&lump).expect("the library sample parses");
    assert_eq!(module.format, "ACS0", "the ACS\\0 magic reads as ACS0");
    assert!(module.scripts.is_empty(), "no SPTR chunk means no scripts");
    assert_eq!(
        module.functions,
        vec!["f".to_owned()],
        "FNAM lists the single function f"
    );
    assert!(
        module.libraries.is_empty(),
        "no LOAD chunk means no libraries"
    );
    assert!(
        module.warnings.is_empty(),
        "an undamaged lump warns of nothing"
    );
}

#[test]
fn the_old_directory_splits_number_from_type() {
    let lump = old_sample();
    assert_eq!(lump.len(), 36_usize, "the old sample is 36 bytes");
    let module = parse_behavior(&lump).expect("the old sample parses");
    assert_eq!(module.format, "ACS0", "the old layout is still ACS0");
    assert_eq!(
        module.scripts,
        vec![
            AcsScript {
                number: Some(1_i32),
                name: None,
                kind: "closed",
                args: 2,
                net: false,
                clientside: false,
            },
            AcsScript {
                number: Some(5_i32),
                name: None,
                kind: "open",
                args: 3,
                net: false,
                clientside: false,
            },
        ],
        "stored 1 is closed script 1; stored 1005 is open script 5"
    );
    assert!(
        module.warnings.is_empty(),
        "a whole directory warns of nothing"
    );
}

#[test]
fn the_plain_extended_lump_reads_sptr_sflg_and_snam() {
    let lump = plain_sample();
    assert_eq!(lump.len(), 84_usize, "the plain sample is 84 bytes");
    let module = parse_behavior(&lump).expect("the plain sample parses");
    assert_eq!(module.format, "ACSE", "the ACSE magic reads as ACSE");
    assert_eq!(
        module.scripts,
        vec![
            AcsScript {
                number: Some(3_i32),
                name: None,
                kind: "kill",
                args: 5,
                net: true,
                clientside: true,
            },
            AcsScript {
                number: None,
                name: Some("Hi".to_owned()),
                kind: "enter",
                args: 0,
                net: false,
                clientside: false,
            },
            AcsScript {
                number: Some(7_i32),
                name: None,
                kind: "unknown",
                args: 0,
                net: false,
                clientside: false,
            },
        ],
        "SFLG flags script 3; the SNAM name lands on script -1; type 9 reads as unknown"
    );
    assert!(
        module.warnings.is_empty(),
        "a whole plain lump warns of nothing"
    );
}

#[test]
fn the_load_chunk_lists_libraries_and_skips_empty_names() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACSe");
    lump.put_u32(8_u32);
    lump.put_bytes(b"LOAD");
    lump.put_u32(12_u32);
    lump.put_bytes(b"core\0extra\0\0");
    let module = parse_behavior(&lump.into_inner()).expect("the LOAD sample parses");
    assert_eq!(module.format, "ACSe", "the ACSe magic reads as ACSe");
    assert_eq!(
        module.libraries,
        vec!["core".to_owned(), "extra".to_owned()],
        "empty names are skipped"
    );
    assert!(module.scripts.is_empty(), "no SPTR chunk means no scripts");
    assert!(
        module.warnings.is_empty(),
        "the LOAD sample warns of nothing"
    );
}

#[test]
fn the_minimal_hexen_lump_parses_with_zero_scripts() {
    let module = parse_behavior(&MINIMAL_HEXEN_BEHAVIOR).expect("the minimal lump parses");
    assert_eq!(module.format, "ACS0", "the minimal lump is the old layout");
    assert!(module.scripts.is_empty(), "zero scripts");
    assert!(module.warnings.is_empty(), "no warnings");
}

#[test]
fn a_truncated_chunk_warns_and_keeps_the_earlier_chunks() {
    let mut lump = acc_sample();
    // SNAM sits at 48 and claims 16 payload bytes; make it claim 60 so
    // the payload runs past the region end at 100.
    lump[52_usize..56_usize].copy_from_slice(&60_u32.to_le_bytes());
    let module = parse_behavior(&lump).expect("a damaged chunk still parses");
    assert_eq!(
        module.scripts.len(),
        2,
        "the intact SPTR chunk is still read"
    );
    assert_eq!(
        module.warnings.len(),
        2,
        "the damaged SNAM and the nameless script -1 each warn"
    );
    assert!(
        module.warnings[0].contains("SNAM"),
        "the first warning names the damaged chunk: {}",
        module.warnings[0]
    );
    assert!(
        module.warnings[1].contains("-1"),
        "the second warning names the script that lost its name: {}",
        module.warnings[1]
    );
    assert!(module.scripts[1].name.is_none(), "script -1 keeps no name");
}

#[test]
fn an_out_of_range_name_offset_warns_and_keeps_the_rest() {
    let mut lump = acc_sample();
    // SNAM's first name offset sits at 60..64; point it past the payload.
    lump[60_usize..64_usize].copy_from_slice(&u32::MAX.to_le_bytes());
    let module = parse_behavior(&lump).expect("the damaged name still parses");
    assert_eq!(module.scripts.len(), 2, "both scripts are still read");
    assert!(
        module.scripts[1].name.is_none(),
        "the named script keeps no name"
    );
    assert_eq!(
        module.warnings.len(),
        1,
        "only the offset warns; the damaged entry needs no second warning"
    );
    assert!(
        module.warnings[0].contains("name offset"),
        "the warning says why: {}",
        module.warnings[0]
    );
}

#[test]
fn trailing_region_bytes_warn() {
    let mut lump = acc_sample();
    // STRL sits at 72 and claims 20 payload bytes; make it claim 16 so
    // four trailing bytes remain before the region end at 100.
    lump[76_usize..80_usize].copy_from_slice(&16_u32.to_le_bytes());
    let module = parse_behavior(&lump).expect("the trailing bytes parse");
    assert_eq!(module.scripts.len(), 2, "the intact chunks are still read");
    assert_eq!(module.warnings.len(), 1, "the trailing bytes warn");
    assert!(
        module.warnings[0].contains("trailing bytes"),
        "the warning says why: {}",
        module.warnings[0]
    );
}

#[test]
fn an_inverted_chunk_region_warns_and_reads_nothing() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(24_u32);
    lump.put_bytes(&[0_u8; 8]);
    lump.put_u32(20_u32);
    lump.put_bytes(b"ACSE");
    let module = parse_behavior(&lump.into_inner()).expect("the inverted region parses");
    assert!(module.scripts.is_empty(), "no chunks are read");
    assert_eq!(module.warnings.len(), 1, "the inversion warns");
    assert!(
        module.warnings[0].contains("first chunk offset"),
        "the warning says why: {}",
        module.warnings[0]
    );
}

#[test]
fn a_truncated_old_directory_warns_and_keeps_what_fits() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(8_u32);
    lump.put_u32(5_u32);
    lump.put_u32(1_u32);
    lump.put_u32(0_u32);
    lump.put_u32(0_u32);
    lump.put_u32(1001_u32);
    lump.put_u32(0_u32);
    lump.put_u32(1_u32);
    let module = parse_behavior(&lump.into_inner()).expect("the truncated directory parses");
    assert_eq!(
        module.scripts.len(),
        2,
        "the two whole records are read; room for 24 bytes holds 2 records"
    );
    assert_eq!(module.warnings.len(), 1, "the shortfall warns");
    assert!(
        module.warnings[0].contains('5'),
        "the warning names the claim: {}",
        module.warnings[0]
    );
}

#[test]
fn an_acs_zero_lump_without_the_hidden_marker_reads_the_old_directory() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(24_u32);
    lump.put_bytes(&[0_u8; 16]);
    lump.put_u32(1_u32);
    lump.put_u32(2_u32);
    lump.put_u32(0_u32);
    lump.put_u32(0_u32);
    let module = parse_behavior(&lump.into_inner()).expect("the fall-through parses");
    assert_eq!(module.format, "ACS0", "still the old layout word");
    assert_eq!(module.scripts.len(), 1, "the old directory is read");
    assert_eq!(module.scripts[0].number, Some(2_i32), "script 2, closed");
    assert_eq!(module.scripts[0].kind, "closed", "type 0 is closed");
}

#[test]
fn a_partial_sflg_entry_warns() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACSE");
    lump.put_u32(8_u32);
    lump.put_bytes(b"SFLG");
    lump.put_u32(6_u32);
    lump.put_bytes(&[0x01, 0x00, 0x01, 0x00, 0x00, 0x00]);
    let module = parse_behavior(&lump.into_inner()).expect("the partial SFLG parses");
    assert_eq!(module.warnings.len(), 1, "the two trailing bytes warn");
    assert!(
        module.warnings[0].contains("flag entry"),
        "the warning says why: {}",
        module.warnings[0]
    );
}

#[test]
fn a_partial_sptr_entry_warns() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(34_u32);
    lump.put_bytes(b"SPTR");
    lump.put_u32(10_u32);
    lump.put_bytes(&[0x01, 0x00, 0x00, 0x01, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00]);
    lump.put_u32(8_u32);
    lump.put_bytes(b"ACSe");
    let module = parse_behavior(&lump.into_inner()).expect("the partial SPTR parses");
    assert_eq!(module.scripts.len(), 1, "the whole entry is read");
    assert_eq!(module.warnings.len(), 1, "the two trailing bytes warn");
    assert!(
        module.warnings[0].contains("script entry"),
        "the warning says why: {}",
        module.warnings[0]
    );
}

#[test]
fn a_short_name_table_warns() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACSE");
    lump.put_u32(8_u32);
    lump.put_bytes(b"SNAM");
    lump.put_u32(2_u32);
    lump.put_bytes(&[0x01, 0x00]);
    let module = parse_behavior(&lump.into_inner()).expect("the short table parses");
    assert_eq!(module.warnings.len(), 1, "the short table warns");
    assert!(
        module.warnings[0].contains("too short"),
        "the warning says why: {}",
        module.warnings[0]
    );
    assert!(module.functions.is_empty(), "no names are read");
}

#[test]
fn a_truncated_name_offset_table_warns() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACSE");
    lump.put_u32(8_u32);
    lump.put_bytes(b"SNAM");
    lump.put_u32(8_u32);
    lump.put_bytes(&[0x03, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00]);
    let module = parse_behavior(&lump.into_inner()).expect("the truncated table parses");
    assert_eq!(
        module.warnings.len(),
        2,
        "the past-end offset and the missing offsets each warn"
    );
    assert!(
        module.warnings[0].contains("name offset"),
        "the first warning says why: {}",
        module.warnings[0]
    );
    assert!(
        module.warnings[1].contains("end after"),
        "the second warning says why: {}",
        module.warnings[1]
    );
}

#[test]
fn the_kind_table_names_every_type() {
    let named = [
        (0_u32, "closed"),
        (1_u32, "open"),
        (2_u32, "respawn"),
        (3_u32, "death"),
        (4_u32, "enter"),
        (5_u32, "pickup"),
        (6_u32, "bluereturn"),
        (7_u32, "redreturn"),
        (8_u32, "whitereturn"),
        (12_u32, "lightning"),
        (13_u32, "unloading"),
        (14_u32, "disconnect"),
        (15_u32, "return"),
        (16_u32, "event"),
        (17_u32, "kill"),
        (18_u32, "reopen"),
    ];
    for (code, word) in named {
        assert_eq!(kind_of(code), word, "type {code} is {word}");
    }
    assert_eq!(
        kind_of(9_u32),
        "unknown",
        "the gap below lightning is unknown"
    );
    assert_eq!(kind_of(19_u32), "unknown", "above the table is unknown");
    assert_eq!(kind_of(u32::MAX), "unknown", "any other code is unknown");
}

#[test]
fn a_lump_shorter_than_the_header_is_refused() {
    for short in [b"ACS\0".to_vec(), vec![b'A', b'C', b'S', 0, 8, 0, 0]] {
        let error = parse_behavior(&short).expect_err("a short lump holds no directory");
        assert_eq!(error.code(), "format_error", "short lumps are Format");
        assert!(
            error.to_string().contains("shorter"),
            "the message says why: {error}"
        );
    }
}

#[test]
fn a_bad_magic_is_refused() {
    let mut lump = Writer::new();
    lump.put_bytes(b"XXXX");
    lump.put_u32(8_u32);
    lump.put_bytes(&[0_u8; 4]);
    let error = parse_behavior(&lump.into_inner()).expect_err("an unknown magic is not ACS");
    assert_eq!(error.code(), "format_error", "a bad magic is Format");
    assert!(
        error.to_string().contains("magic"),
        "the message names the problem: {error}"
    );
}

#[test]
fn a_directory_outside_the_lump_is_refused() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(100_u32);
    lump.put_bytes(&[0_u8; 8]);
    let error = parse_behavior(&lump.into_inner()).expect_err("offset 100 is outside 16 bytes");
    assert_eq!(
        error.code(),
        "format_error",
        "a wild directory offset is Format"
    );
    assert!(
        error.to_string().contains("directory"),
        "the message names the problem: {error}"
    );
}

#[test]
fn a_first_chunk_offset_outside_the_lump_is_refused() {
    let mut lump = Writer::new();
    lump.put_bytes(b"ACS\0");
    lump.put_u32(24_u32);
    lump.put_bytes(&[0_u8; 8]);
    lump.put_u32(0xFF00_u32);
    lump.put_bytes(b"ACSE");
    let error =
        parse_behavior(&lump.into_inner()).expect_err("chunk offset 65280 is outside 24 bytes");
    assert_eq!(
        error.code(),
        "format_error",
        "a wild first-chunk offset is Format"
    );
    assert!(
        error.to_string().contains("first chunk offset"),
        "the message names the problem: {error}"
    );
}
