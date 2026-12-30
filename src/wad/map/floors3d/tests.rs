//! The 3D-floor core's unit tests, all on hand-made maps: one solid
//! slab in a 0..256 room giving gaps 0..64 and 80..256, two slabs,
//! overlapping slabs, the slabs outside the sector clamping away, the
//! swimmable and non-solid kinds leaving the gap whole, the tag's high
//! byte and the legacy line-id form, `moreids`, one control sector
//! with two special lines, two target sectors, the `Vavoom` inversion,
//! the alpha, flags and side texture reads, the `Doom` family's
//! silence, the zero thickness slab and the dangling references.

use alloc::collections::BTreeSet;
use alloc::vec;
use alloc::vec::Vec;

use super::{SideTexture, SlabKind, control_sectors, is_solid, openings, slabs};
use crate::wad::classify::MapFormat;
use crate::wad::map::model::{Linedef, Map, Sector, Sidedef};
use crate::wad::name::LumpName;

/// A valid parsed name for test data.
fn name(text: &str) -> LumpName {
    LumpName::parse(text).expect("test names are valid")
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

/// A sidedef over `sector` dressing its middle texture.
fn side(sector: usize, middle: &str) -> Sidedef {
    Sidedef {
        sector,
        middle: middle.to_owned(),
        ..Default::default()
    }
}

/// A `Sector_Set3DFloor` line over the front sidedef `front` wearing
/// the five arguments `args`.
fn floor_line(front: Option<usize>, args: [i32; 5]) -> Linedef {
    Linedef {
        front,
        special: 160_i32,
        args,
        ..Default::default()
    }
}

/// A `Hexen` family `UDMF` map (no namespace writes as `zdoom`) with
/// the given sectors, linedefs and sidedefs.
fn hexen_map(sectors: Vec<Sector>, linedefs: Vec<Linedef>, sidedefs: Vec<Sidedef>) -> Map {
    Map {
        name: name("MAP01"),
        format: MapFormat::Udmf,
        sectors,
        linedefs,
        sidedefs,
        ..Map::default()
    }
}

/// The room-and-controls map: sector 0 is the 0..256 room tagged 7 and
/// every `(floor, ceiling)` pair becomes a control sector tagged 0
/// with a special-160 line (arguments `[7, 1, 0, 255, 0]`, middle
/// texture "BRIDGE") fronted over it, so every control drops one
/// solid slab into the room.
fn floor_map(controls: &[(i32, i32)]) -> Map {
    let mut sectors = vec![sector(0_i32, 256_i32, 7_i32)];
    let mut linedefs = Vec::new();
    let mut sidedefs = Vec::new();
    for span in controls {
        let (floor, ceiling) = *span;
        let control_index = sectors.len();
        sectors.push(sector(floor, ceiling, 0_i32));
        let side_index = sidedefs.len();
        sidedefs.push(side(control_index, "BRIDGE"));
        let args = [7_i32, 1_i32, 0_i32, 255_i32, 0_i32];
        linedefs.push(floor_line(Some(side_index), args));
    }
    hexen_map(sectors, linedefs, sidedefs)
}

#[test]
fn one_solid_slab_in_a_room_leaves_two_gaps() {
    let map = floor_map(&[(64_i32, 80_i32)]);
    let per_sector = slabs(&map);
    assert_eq!(per_sector.len(), 2_usize, "one list per sector");
    let room = per_sector.first().expect("the room's list");
    assert_eq!(room.len(), 1_usize, "the room holds the slab");
    assert_eq!(
        openings(0_i32, 256_i32, room),
        vec![(0_i32, 64_i32), (80_i32, 256_i32)]
    );
}

#[test]
fn the_slab_reads_its_control_facts() {
    let mut map = floor_map(&[(64_i32, 80_i32)]);
    map.sectors[1].floor_flat = "FLOORB".to_owned();
    map.sectors[1].ceiling_flat = "CEILB".to_owned();
    map.sectors[1].light = 160_i32;
    let per_sector = slabs(&map);
    let slab = &per_sector[0][0];
    assert_eq!(slab.control_sector, 1_usize, "the front sector controls it");
    assert_eq!(slab.line, 0_usize, "the special line owns it");
    assert_eq!(slab.top, 80_i32, "the control's ceiling is the top");
    assert_eq!(slab.bottom, 64_i32, "the control's floor is the bottom");
    assert_eq!(slab.top_flat, "CEILB");
    assert_eq!(slab.bottom_flat, "FLOORB");
    assert_eq!(slab.side, SideTexture::Named("BRIDGE".to_owned()));
    assert_eq!(slab.kind, SlabKind::Solid);
    assert_eq!(slab.flags, 0_i32, "the raw args[2] is kept");
    assert_eq!(slab.alpha, 255_i32);
    assert_eq!(slab.light, 160_i32, "the control's light level");
    assert!(is_solid(slab), "a solid slab blocks");
}

#[test]
fn two_slabs_leave_three_gaps_highest_first() {
    let map = floor_map(&[(64_i32, 80_i32), (128_i32, 160_i32)]);
    let per_sector = slabs(&map);
    let room = &per_sector[0];
    assert_eq!(room.len(), 2_usize);
    assert_eq!(room[0].top, 160_i32, "highest top first");
    assert_eq!(room[0].line, 1_usize);
    assert_eq!(room[1].top, 80_i32);
    assert_eq!(room[1].line, 0_usize);
    assert_eq!(
        openings(0_i32, 256_i32, room),
        vec![(0_i32, 64_i32), (80_i32, 128_i32), (160_i32, 256_i32)]
    );
}

#[test]
fn overlapping_slabs_merge_into_one_blocked_span() {
    let map = floor_map(&[(64_i32, 96_i32), (80_i32, 128_i32)]);
    let per_sector = slabs(&map);
    let room = &per_sector[0];
    assert_eq!(room.len(), 2_usize);
    assert_eq!(
        openings(0_i32, 256_i32, room),
        vec![(0_i32, 64_i32), (128_i32, 256_i32)]
    );
}

#[test]
fn a_slab_above_the_ceiling_blocks_nothing() {
    let map = floor_map(&[(280_i32, 300_i32)]);
    let per_sector = slabs(&map);
    let room = &per_sector[0];
    assert_eq!(room.len(), 1_usize, "the slab is still read");
    assert_eq!(
        openings(0_i32, 256_i32, room),
        vec![(0_i32, 256_i32)],
        "but clamps away"
    );
}

#[test]
fn a_slab_straddling_the_sector_clamps_to_its_edges() {
    let straddling = floor_map(&[(200_i32, 300_i32)]);
    assert_eq!(
        openings(0_i32, 256_i32, &slabs(&straddling)[0]),
        vec![(0_i32, 200_i32)],
        "the part above the ceiling clamps away"
    );
    let below = floor_map(&[(-64_i32, -32_i32)]);
    assert_eq!(
        openings(0_i32, 256_i32, &slabs(&below)[0]),
        vec![(0_i32, 256_i32)],
        "a slab under the floor clamps away whole"
    );
}

#[test]
fn a_swimmable_or_non_solid_slab_leaves_the_gap_whole() {
    let mut swimmable = floor_map(&[(64_i32, 80_i32)]);
    swimmable.linedefs[0].args[1] = 2_i32;
    let swimmable_slabs = slabs(&swimmable);
    let swimmable_room = &swimmable_slabs[0];
    assert_eq!(swimmable_room[0].kind, SlabKind::Swimmable);
    assert!(!is_solid(&swimmable_room[0]), "swimmable does not block");
    assert_eq!(
        openings(0_i32, 256_i32, swimmable_room),
        vec![(0_i32, 256_i32)]
    );

    let mut non_solid = floor_map(&[(64_i32, 80_i32)]);
    non_solid.linedefs[0].args[1] = 3_i32;
    let non_solid_slabs = slabs(&non_solid);
    let non_solid_room = &non_solid_slabs[0];
    assert_eq!(non_solid_room[0].kind, SlabKind::NonSolid);
    assert!(!is_solid(&non_solid_room[0]));
    assert_eq!(
        openings(0_i32, 256_i32, non_solid_room),
        vec![(0_i32, 256_i32)]
    );
}

#[test]
fn the_target_tag_takes_its_high_byte_from_args_four() {
    let map = hexen_map(
        vec![
            sector(0_i32, 256_i32, 5_i32),
            sector(0_i32, 256_i32, 773_i32),
            sector(64_i32, 80_i32, 0_i32),
        ],
        vec![floor_line(
            Some(0_usize),
            [5_i32, 1_i32, 0_i32, 255_i32, 3_i32],
        )],
        vec![side(2_usize, "BRIDGE")],
    );
    let per_sector = slabs(&map);
    assert!(per_sector[0].is_empty(), "tag 5 alone is not the target");
    assert_eq!(per_sector[1].len(), 1_usize, "5 + 256 * 3 = 773 is");
    assert!(per_sector[2].is_empty(), "the control is not a target");
}

#[test]
fn the_legacy_form_reads_args_zero_alone() {
    let map = hexen_map(
        vec![
            sector(0_i32, 256_i32, 5_i32),
            sector(0_i32, 256_i32, 773_i32),
            sector(64_i32, 80_i32, 0_i32),
        ],
        vec![floor_line(
            Some(0_usize),
            [5_i32, 9_i32, 0_i32, 255_i32, 3_i32],
        )],
        vec![side(2_usize, "BRIDGE")],
    );
    let per_sector = slabs(&map);
    assert_eq!(per_sector[0].len(), 1_usize, "args[0] is the whole tag");
    assert!(
        per_sector[1].is_empty(),
        "args[4] is a line id, not the high byte"
    );
}

#[test]
fn the_target_tag_reads_moreids() {
    let mut room = sector(0_i32, 256_i32, 0_i32);
    room.extra
        .insert("moreids".to_owned(), "\"31 42\"".to_owned());
    let map = hexen_map(
        vec![room, sector(64_i32, 80_i32, 0_i32)],
        vec![floor_line(
            Some(0_usize),
            [31_i32, 1_i32, 0_i32, 255_i32, 0_i32],
        )],
        vec![side(1_usize, "BRIDGE")],
    );
    let per_sector = slabs(&map);
    assert_eq!(per_sector[0].len(), 1_usize, "moreids carries the tag");
    assert_eq!(
        openings(0_i32, 256_i32, &per_sector[0]),
        vec![(0_i32, 64_i32), (80_i32, 256_i32)]
    );
}

#[test]
fn two_special_lines_over_one_control_sector_tie_by_line_index() {
    let map = hexen_map(
        vec![sector(0_i32, 256_i32, 7_i32), sector(64_i32, 80_i32, 0_i32)],
        vec![
            floor_line(Some(0_usize), [7_i32, 1_i32, 0_i32, 255_i32, 0_i32]),
            floor_line(Some(0_usize), [7_i32, 1_i32, 0_i32, 255_i32, 0_i32]),
        ],
        vec![side(1_usize, "BRIDGE")],
    );
    let per_sector = slabs(&map);
    let room = &per_sector[0];
    assert_eq!(room.len(), 2_usize, "both lines place their slab");
    assert_eq!(room[0].top, 80_i32);
    assert_eq!(room[1].top, 80_i32);
    assert_eq!(room[0].line, 0_usize, "ties break by line index");
    assert_eq!(room[1].line, 1_usize);
}

#[test]
fn two_target_sectors_share_one_tag() {
    let map = hexen_map(
        vec![
            sector(0_i32, 256_i32, 7_i32),
            sector(0_i32, 256_i32, 7_i32),
            sector(64_i32, 80_i32, 0_i32),
        ],
        vec![floor_line(
            Some(0_usize),
            [7_i32, 1_i32, 0_i32, 255_i32, 0_i32],
        )],
        vec![side(2_usize, "BRIDGE")],
    );
    let per_sector = slabs(&map);
    assert_eq!(per_sector[0].len(), 1_usize);
    assert_eq!(per_sector[1].len(), 1_usize);
    assert_eq!(per_sector[2].len(), 0_usize, "the control is not a target");
}

#[test]
fn the_vavoom_style_inverts_the_control_sector() {
    let mut control = sector(128_i32, 64_i32, 0_i32);
    control.floor_flat = "VTOP".to_owned();
    control.ceiling_flat = "VBOT".to_owned();
    let map = hexen_map(
        vec![sector(0_i32, 256_i32, 7_i32), control],
        vec![floor_line(
            Some(0_usize),
            [7_i32, 0_i32, 0_i32, 128_i32, 0_i32],
        )],
        vec![side(1_usize, "BRIDGE")],
    );
    let per_sector = slabs(&map);
    let room = &per_sector[0];
    assert_eq!(room.len(), 1_usize);
    let slab = &room[0];
    assert_eq!(slab.kind, SlabKind::Solid, "solid in the Vavoom style");
    assert_eq!(slab.alpha, 255_i32, "opaque whatever args[3] says");
    assert_eq!(slab.top, 128_i32, "the control's floor is the top");
    assert_eq!(slab.bottom, 64_i32, "the control's ceiling is the bottom");
    assert_eq!(slab.top_flat, "VTOP");
    assert_eq!(slab.bottom_flat, "VBOT");
    assert!(is_solid(slab));
    assert_eq!(
        openings(0_i32, 256_i32, room),
        vec![(0_i32, 64_i32), (128_i32, 256_i32)]
    );
}

#[test]
fn the_alpha_flags_and_side_texture_read() {
    let mut upper = floor_map(&[(64_i32, 80_i32)]);
    upper.linedefs[0].args[2] = 16_i32;
    let upper_slabs = slabs(&upper);
    let slab = &upper_slabs[0][0];
    assert_eq!(slab.side, SideTexture::TargetUpper);
    assert_eq!(slab.flags, 16_i32, "the raw args[2] is kept");

    let mut lower = floor_map(&[(64_i32, 80_i32)]);
    lower.linedefs[0].args[2] = 32_i32;
    assert_eq!(slabs(&lower)[0][0].side, SideTexture::TargetLower);

    let mut both = floor_map(&[(64_i32, 80_i32)]);
    both.linedefs[0].args[2] = 48_i32;
    assert_eq!(
        slabs(&both)[0][0].side,
        SideTexture::TargetUpper,
        "the upper bit wins when both are set"
    );

    let mut alpha = floor_map(&[(64_i32, 80_i32)]);
    alpha.linedefs[0].args[3] = 128_i32;
    assert_eq!(slabs(&alpha)[0][0].alpha, 128_i32);

    let mut over = floor_map(&[(64_i32, 80_i32)]);
    over.linedefs[0].args[3] = 300_i32;
    assert_eq!(slabs(&over)[0][0].alpha, 255_i32, "alpha clamps up");

    let mut under = floor_map(&[(64_i32, 80_i32)]);
    under.linedefs[0].args[3] = -5_i32;
    assert_eq!(slabs(&under)[0][0].alpha, 0_i32, "and down");
}

#[test]
fn a_doom_family_map_holds_no_slabs() {
    let mut binary = floor_map(&[(64_i32, 80_i32)]);
    binary.format = MapFormat::Doom;
    assert!(slabs(&binary).iter().all(Vec::is_empty), "no slabs at all");
    assert!(control_sectors(&binary).is_empty(), "no control sectors");

    let mut udmf_doom = floor_map(&[(64_i32, 80_i32)]);
    udmf_doom.format = MapFormat::Udmf;
    udmf_doom.udmf_namespace = Some("doom".to_owned());
    assert!(slabs(&udmf_doom).iter().all(Vec::is_empty));
    assert!(control_sectors(&udmf_doom).is_empty());
}

#[test]
fn dangling_references_are_skipped() {
    let mut no_front = floor_map(&[(64_i32, 80_i32)]);
    no_front.linedefs[0].front = None;

    let mut bad_side = floor_map(&[(64_i32, 80_i32)]);
    bad_side.linedefs[0].front = Some(99_usize);

    let mut bad_sector = floor_map(&[(64_i32, 80_i32)]);
    bad_sector.sidedefs[0].sector = 99_usize;

    for map in [&no_front, &bad_side, &bad_sector] {
        assert!(
            slabs(map).iter().all(Vec::is_empty),
            "a dangling control side places no slab"
        );
        assert!(control_sectors(map).is_empty(), "and reads no control");
    }
}

#[test]
fn a_line_without_a_target_or_the_wrong_special_places_nothing() {
    let mut no_target = floor_map(&[(64_i32, 80_i32)]);
    no_target.linedefs[0].args[0] = 99_i32;
    assert!(
        slabs(&no_target).iter().all(Vec::is_empty),
        "tag 99 matches nothing"
    );

    let mut other_special = floor_map(&[(64_i32, 80_i32)]);
    other_special.linedefs[0].special = 181_i32;
    assert!(
        slabs(&other_special).iter().all(Vec::is_empty),
        "only special 160 counts"
    );
}

#[test]
fn control_sectors_lists_every_front_sector() {
    let map = floor_map(&[(64_i32, 80_i32), (128_i32, 160_i32)]);
    assert_eq!(control_sectors(&map), BTreeSet::from([1_usize, 2_usize]));
    let single = floor_map(&[(64_i32, 80_i32)]);
    assert_eq!(control_sectors(&single), BTreeSet::from([1_usize]));
}

#[test]
fn a_zero_thickness_slab_blocks_nothing() {
    let map = floor_map(&[(64_i32, 64_i32)]);
    let per_sector = slabs(&map);
    let room = &per_sector[0];
    assert_eq!(room[0].top, 64_i32);
    assert_eq!(room[0].bottom, 64_i32);
    assert_eq!(openings(0_i32, 256_i32, room), vec![(0_i32, 256_i32)]);
}

#[test]
fn a_full_height_slab_closes_the_room() {
    let map = floor_map(&[(0_i32, 256_i32)]);
    assert!(
        openings(0_i32, 256_i32, &slabs(&map)[0]).is_empty(),
        "no gap is left"
    );
}

#[test]
fn openings_of_no_slabs_is_the_whole_room() {
    assert_eq!(openings(0_i32, 256_i32, &[]), vec![(0_i32, 256_i32)]);
}
