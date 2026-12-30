//! The resolution pass's unit tests, all on hand-made maps: the two
//! `UZDoom`-measured cases - the `Plane_Align` strip whose front floor
//! rises to the back sector's height, and the `Plane_Copy` line
//! carrying a tag-31 sector's `z = x/2` equation across unchanged -
//! plus the align to front and to back, the ceiling through `args[1]`
//! and through the packed bits, the target's own stored height at the
//! far vertex, the two align values sharing one `args[0]` word, the
//! later line overwriting the earlier, the missing tag, the one-sided
//! line, the `Doom` family's flat planes, the dangling references and
//! the `moreids` matching.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;

use crate::wad::classify::MapFormat;
use crate::wad::map::Plane;
use crate::wad::map::model::{Linedef, Map, Sector, Sidedef, Vertex};
use crate::wad::map::planes::resolve_planes;
use crate::wad::map::tags::has_tag;
use crate::wad::name::LumpName;

/// The `Plane_Align` linedef special.
const PLANE_ALIGN: i32 = 181;
/// The `Plane_Copy` linedef special.
const PLANE_COPY: i32 = 118;

/// A valid parsed name for test data.
fn name(text: &str) -> LumpName {
    LumpName::parse(text).expect("test names are valid")
}

/// A vertex at `x`/`y`.
fn vertex(x: i32, y: i32) -> Vertex {
    Vertex {
        x,
        y,
        extra: BTreeMap::new(),
    }
}

/// A sidedef over `sector`.
fn side(sector: usize) -> Sidedef {
    Sidedef {
        sector,
        ..Default::default()
    }
}

/// A sector with the given heights and tag.
fn sector(floor: i32, ceiling: i32, tag: i32) -> Sector {
    Sector {
        floor_height: floor,
        ceiling_height: ceiling,
        tag,
        ..Default::default()
    }
}

/// A linedef from vertex `v1` to `v2` wearing the two sides.
fn line(v1: usize, v2: usize, front: Option<usize>, back: Option<usize>) -> Linedef {
    Linedef {
        v1,
        v2,
        front,
        back,
        ..Default::default()
    }
}

/// The measured equation `a = -0.5, b = 0, c = 1, d = 0`, which the
/// engine reads as `z = x / 2`: 3500 at x 7000 and 3628 at x 7256.
fn half_slope_equation() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("floorplane_a".to_owned(), "-0.5".to_owned()),
        ("floorplane_b".to_owned(), "0.0".to_owned()),
        ("floorplane_c".to_owned(), "1.0".to_owned()),
        ("floorplane_d".to_owned(), "0.0".to_owned()),
    ])
}

/// The three-sector strip the align tests walk: `S0` (x 0..128) floor 0,
/// `S1` (x 128..256) floor 0, `S2` (x 256..384) floor 128, all y 0..128,
/// the ceilings 256, 256 and 384. The `Plane_Align` candidate is
/// linedef 6, the two-sided line at x = 256 running (256, 128) to
/// (256, 0) with `S1` in front and `S2` behind.
fn strip_map() -> Map {
    Map {
        name: name("MAP01"),
        format: MapFormat::Udmf,
        udmf_namespace: None,
        vertices: vec![
            vertex(0, 0),
            vertex(128, 0),
            vertex(256, 0),
            vertex(384, 0),
            vertex(0, 128),
            vertex(128, 128),
            vertex(256, 128),
            vertex(384, 128),
        ],
        linedefs: vec![
            line(0, 4, Some(0), None),
            line(0, 1, Some(1), None),
            line(5, 4, Some(2), None),
            line(1, 5, Some(3), Some(4)),
            line(1, 2, Some(5), None),
            line(6, 5, Some(6), None),
            align_candidate(),
            line(2, 3, Some(9), None),
            line(7, 6, Some(10), None),
            line(3, 7, Some(11), None),
        ],
        sidedefs: vec![
            side(0),
            side(0),
            side(0),
            side(0),
            side(1),
            side(1),
            side(1),
            side(1),
            side(2),
            side(2),
            side(2),
            side(2),
        ],
        sectors: vec![sector(0, 256, 0), sector(0, 256, 0), sector(128, 384, 0)],
        ..Map::default()
    }
}

/// The `Plane_Align` candidate of the strip: the two-sided line at
/// x = 256, `S1` in front and `S2` behind, `args[0] = 1`.
fn align_candidate() -> Linedef {
    let mut candidate = line(6, 2, Some(7), Some(8));
    candidate.special = PLANE_ALIGN;
    candidate.args = [1_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    candidate
}

/// The measured copy map: the source sector (index 0) carries tag 31
/// and the measured half-slope floor equation; the destination sector
/// (index 1) sits in front of the two-sided `Plane_Copy` line with
/// `args[0] = 31`.
fn copy_map() -> Map {
    Map {
        name: name("MAP01"),
        format: MapFormat::Udmf,
        udmf_namespace: None,
        vertices: vec![
            vertex(0, 0),
            vertex(128, 0),
            vertex(256, 0),
            vertex(384, 0),
            vertex(0, 128),
            vertex(128, 128),
            vertex(256, 128),
            vertex(384, 128),
        ],
        linedefs: vec![copy_candidate()],
        sidedefs: vec![side(1), side(0)],
        sectors: vec![source_sector(), sector(0, 256, 0)],
        ..Map::default()
    }
}

/// The `Plane_Copy` line of the copy map: front the destination, back
/// the source, `args[0] = 31`.
fn copy_candidate() -> Linedef {
    let mut candidate = line(6, 2, Some(0), Some(1));
    candidate.special = PLANE_COPY;
    candidate.args = [31_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    candidate
}

/// The copy source: tag 31 with the measured half-slope equation.
fn source_sector() -> Sector {
    Sector {
        tag: 31,
        extra: half_slope_equation(),
        ..sector(0, 256, 0)
    }
}

#[test]
fn the_measured_align_slopes_the_front_floor_to_the_back_height() {
    let resolved = resolve_planes(&strip_map());
    assert_eq!(resolved.len(), 3, "one row per sector, in order");
    let sloped = resolved.get(1).expect("the middle sector");
    assert_eq!(
        sloped.floor.z_at(128, 64),
        0_i32,
        "0 at the far end x = 128"
    );
    assert_eq!(
        sloped.floor.z_at(192, 64),
        64_i32,
        "64 at the middle x = 192"
    );
    assert_eq!(
        sloped.floor.z_at(256, 64),
        128_i32,
        "128 at the line x = 256"
    );
    assert_eq!(
        resolved.first().expect("S0").floor,
        Plane::flat(0),
        "S0 keeps its flat floor"
    );
    assert_eq!(
        resolved.get(2).expect("S2").floor,
        Plane::flat(128),
        "the reference sector keeps its floor"
    );
    assert!(
        resolved.iter().all(|row| row.ceiling.is_flat()),
        "no ceiling was touched"
    );
}

#[test]
fn the_measured_copy_carries_the_equation_across_unchanged() {
    let resolved = resolve_planes(&copy_map());
    let source = resolved.first().expect("the source sector");
    assert_eq!(source.floor.z_at(7000, 64), 3500_i32, "3500 at x 7000");
    assert_eq!(source.floor.z_at(7256, 64), 3628_i32, "3628 at x 7256");
    let copied = resolved.get(1).expect("the destination sector");
    assert_eq!(
        copied.floor, source.floor,
        "the destination holds the same plane equation"
    );
    assert_eq!(
        copied.floor.z_at(7256, 64),
        3628_i32,
        "3628 at x 7256: the equation copied, not moved"
    );
    assert!(!copied.floor.is_flat(), "the copied floor is no flat plane");
}

#[test]
fn align_value_two_slopes_the_back_sector_to_the_front() {
    let mut map = strip_map();
    map.linedefs.get_mut(6).expect("the align line").args = [2_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    let resolved = resolve_planes(&map);
    let sloped = resolved.get(2).expect("the back sector");
    assert_eq!(
        sloped.floor.z_at(256, 64),
        0_i32,
        "0 at the line, the front's height"
    );
    assert_eq!(sloped.floor.z_at(320, 64), 64_i32, "64 at x = 320");
    assert_eq!(
        sloped.floor.z_at(384, 64),
        128_i32,
        "128 at the far end, its own height"
    );
    assert_eq!(
        resolved.get(1).expect("the front sector").floor,
        Plane::flat(0),
        "the front sector keeps its floor"
    );
}

#[test]
fn the_ceiling_aligns_through_args_one() {
    let mut map = strip_map();
    map.linedefs.get_mut(6).expect("the align line").args = [0_i32, 1_i32, 0_i32, 0_i32, 0_i32];
    let resolved = resolve_planes(&map);
    let row = resolved.get(1).expect("the front sector");
    assert_eq!(
        row.ceiling.z_at(128, 64),
        256_i32,
        "its own height at x = 128"
    );
    assert_eq!(row.ceiling.z_at(192, 64), 320_i32, "320 at x = 192");
    assert_eq!(
        row.ceiling.z_at(256, 64),
        384_i32,
        "the back ceiling at the line"
    );
    assert_eq!(row.floor, Plane::flat(0), "the floor stays flat");
}

#[test]
fn one_word_carries_the_floor_and_ceiling_values_apart() {
    let mut map = strip_map();
    // args[0] = 9 packs floor value 1 and ceiling value 2 (9 shifted
    // right by two): the floor meets the back floor, the ceiling the
    // front ceiling, each read from its own bits of the one word.
    map.linedefs.get_mut(6).expect("the align line").args = [9_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    let resolved = resolve_planes(&map);
    let front = resolved.get(1).expect("the front sector");
    assert_eq!(
        front.floor.z_at(256, 64),
        128_i32,
        "the floor meets the back floor"
    );
    assert_eq!(
        front.floor.z_at(128, 64),
        0_i32,
        "rising from its own height"
    );
    let back = resolved.get(2).expect("the back sector");
    assert_eq!(
        back.ceiling.z_at(256, 64),
        256_i32,
        "the ceiling meets the front ceiling"
    );
    assert_eq!(back.ceiling.z_at(320, 64), 320_i32, "midway between");
    assert_eq!(
        back.ceiling.z_at(384, 64),
        384_i32,
        "falling to its own height"
    );
}

#[test]
fn the_align_uses_the_stored_height_not_the_sloped_plane() {
    let mut map = strip_map();
    // S1 carries the half-slope equation (64 at x = 128) with
    // floor_height 0: the far vertex must use the stored 0, never the
    // equation's height at that x.
    let sloped = map.sectors.get_mut(1).expect("S1");
    sloped.extra = half_slope_equation();
    sloped.floor_height = 0_i32;
    let resolved = resolve_planes(&map);
    let floor = &resolved.get(1).expect("S1").floor;
    assert_eq!(
        floor.z_at(128, 64),
        0_i32,
        "the stored height 0 at the far vertex"
    );
    assert_eq!(
        floor.z_at(256, 64),
        128_i32,
        "the reference height at the line"
    );
}

#[test]
fn later_align_lines_overwrite_earlier_ones() {
    let mut map = strip_map();
    // The divider at x = 128 (linedef 3) aligns first: value 2 slopes
    // S1's floor to meet S0's height 0, which flattens it. The line at
    // x = 256 (linedef 6) runs after and overwrites that slope.
    let divider = map.linedefs.get_mut(3).expect("the divider");
    divider.special = PLANE_ALIGN;
    divider.args = [2_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    let resolved = resolve_planes(&map);
    assert_eq!(
        resolved.get(1).expect("S1").floor.z_at(192, 64),
        64_i32,
        "the later align line's slope survives"
    );
    assert_eq!(
        resolved.first().expect("S0").floor,
        Plane::flat(0),
        "the first line sloped the back sector, not S0"
    );
}

#[test]
fn a_missing_tag_copies_nothing() {
    let mut map = copy_map();
    map.linedefs.first_mut().expect("the copy line").args = [99_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    let resolved = resolve_planes(&map);
    assert_eq!(
        resolved.get(1).expect("the destination").floor,
        Plane::flat(0),
        "no sector carries tag 99, the destination keeps its floor"
    );
}

#[test]
fn a_one_sided_align_line_does_nothing() {
    let mut map = strip_map();
    map.linedefs.get_mut(6).expect("the align line").back = None;
    let resolved = resolve_planes(&map);
    let row = resolved.get(1).expect("S1");
    assert!(
        row.floor.is_flat(),
        "the one-sided line leaves the floor flat"
    );
    assert_eq!(row.floor.z_at(192, 64), 0_i32, "and no height anywhere");
}

#[test]
fn a_one_sided_copy_line_still_fills_the_front_sector() {
    let mut map = copy_map();
    map.linedefs.first_mut().expect("the copy line").back = None;
    let resolved = resolve_planes(&map);
    let copied = resolved.get(1).expect("the destination");
    assert_eq!(
        copied.floor.z_at(7256, 64),
        3628_i32,
        "the front still copies"
    );
}

#[test]
fn a_doom_family_map_keeps_its_flat_planes() {
    let mut map = strip_map();
    map.format = MapFormat::Doom;
    // The align line stays, and a copy line naming S2's tag joins it:
    // neither special may touch a Doom family map's planes.
    map.sectors.get_mut(2).expect("S2").tag = 31_i32;
    let copy_side = map.sidedefs.len();
    map.sidedefs.push(side(1));
    let mut copy = line(0, 4, Some(copy_side), None);
    copy.special = PLANE_COPY;
    copy.args = [31_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.linedefs.push(copy);
    let resolved = resolve_planes(&map);
    for (index, row) in resolved.iter().enumerate() {
        assert!(
            row.floor.is_flat() && row.ceiling.is_flat(),
            "sector {index} keeps its flat planes"
        );
    }
    assert_eq!(
        resolved.get(1).expect("S1").floor.z_at(192, 64),
        0_i32,
        "the align line and the copy line both did nothing"
    );
}

#[test]
fn dangling_references_are_skipped_without_failing() {
    let mut broken_align = strip_map();
    broken_align
        .linedefs
        .get_mut(6)
        .expect("the align line")
        .back = Some(99);
    let after_align = resolve_planes(&broken_align);
    assert!(
        after_align.get(1).expect("S1").floor.is_flat(),
        "a dangling back side skips the align line"
    );
    let mut broken_vertex = strip_map();
    broken_vertex
        .linedefs
        .get_mut(6)
        .expect("the align line")
        .v1 = 99_usize;
    let after_vertex = resolve_planes(&broken_vertex);
    assert!(
        after_vertex.get(1).expect("S1").floor.is_flat(),
        "a dangling vertex skips the align line"
    );
    let mut broken_copy = copy_map();
    broken_copy
        .linedefs
        .first_mut()
        .expect("the copy line")
        .front = Some(99);
    let after_copy = resolve_planes(&broken_copy);
    assert_eq!(
        after_copy.get(1).expect("the destination").floor,
        Plane::flat(0),
        "a dangling front side skips the copy line"
    );
    let mut broken_back = copy_map();
    broken_back
        .linedefs
        .first_mut()
        .expect("the copy line")
        .back = Some(99);
    let after_back = resolve_planes(&broken_back);
    assert_eq!(
        after_back.get(1).expect("the destination").floor,
        Plane::flat(0),
        "a dangling back side skips the two-sided copy line"
    );
}

#[test]
fn moreids_matching_reads_the_quoted_tag_list() {
    let mut tagged = sector(0, 256, 7);
    assert!(
        !has_tag(&tagged, 31),
        "no tag and no moreids matches nothing"
    );
    tagged
        .extra
        .insert("moreids".to_owned(), "\"31 42\"".to_owned());
    assert!(has_tag(&tagged, 31), "the first moreids number");
    assert!(has_tag(&tagged, 42), "the second moreids number");
    assert!(has_tag(&tagged, 7), "the modelled tag still matches");
    assert!(!has_tag(&tagged, 43), "a number the list does not carry");
    tagged
        .extra
        .insert("moreids".to_owned(), "31 42".to_owned());
    assert!(has_tag(&tagged, 31), "an unquoted list parses too");
    tagged
        .extra
        .insert("moreids".to_owned(), "\"31 junk 42\"".to_owned());
    assert!(has_tag(&tagged, 31), "a junk token is skipped");
    assert!(has_tag(&tagged, 42), "and the numbers around it still read");
}

#[test]
fn the_copy_step_finds_a_source_through_moreids() {
    let mut map = copy_map();
    let source = map.sectors.first_mut().expect("the source");
    source
        .extra
        .insert("moreids".to_owned(), "\"31 42\"".to_owned());
    map.linedefs.first_mut().expect("the copy line").args = [42_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    let resolved = resolve_planes(&map);
    assert_eq!(
        resolved
            .get(1)
            .expect("the destination")
            .floor
            .z_at(7256, 64),
        3628_i32,
        "tag 42 resolves through the source's moreids list"
    );
}
