//! The 3D-floor builder's unit tests, all on hand-made `UDMF` `zdoom`
//! maps: the solid build's control sector, special line, tag stamp and
//! openings; the water and non-solid style words; the shared-tag reuse,
//! the minted tag's `tag`/`moreids` stamps and the tag held elsewhere;
//! the height, target and no-vertex refusals; the headroom, overlap and
//! slope warnings; the cell walk's first-free, wrap, right-shift and cap
//! paths; the round-up; and the verify and dress steps' internal
//! refusals.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::{
    CONTROL_SIZE, Floor3DSpec, FloorFlag, FloorKind, build_floor3d, check_heights,
    dress_special_line, flag_word, free_cell, gather_openings, gather_warnings, resolve_tag,
    round_up_column, square, stamp_tags, verify_slabs,
};
use crate::error::CyberError;
use crate::named::Named as _;
use crate::wad::classify::MapFormat;
use crate::wad::map::common::fixtures::{name, room, side, solid_line, vertex};
use crate::wad::map::floors3d::{self, Slab, SlabKind};
use crate::wad::map::geometry::SectorIndex;
use crate::wad::map::model::{Map, Sector};
use crate::wad::map::planes::{Surface, sector_plane};

/// A `UDMF` map with no namespace (which writes as `zdoom`, the `Hexen`
/// family the slabs need): the given sectors over the four-corner room
/// `0,0 256,0 256,256 0,256` with its four one-sided `WALL1` walls.
fn room_map(sectors: Vec<Sector>) -> Map {
    let mut linedefs = Vec::new();
    let mut sidedefs = Vec::new();
    for (index, &next) in [1_usize, 2, 3, 0].iter().enumerate() {
        linedefs.push(solid_line(index, next, index));
        sidedefs.push(side("-", "-", "WALL1", 0_usize));
    }
    Map {
        name: name("MAP01"),
        format: MapFormat::Udmf,
        vertices: vec![
            vertex(0, 0),
            vertex(256, 0),
            vertex(256, 256),
            vertex(0, 256),
        ],
        linedefs,
        sidedefs,
        sectors,
        ..Map::default()
    }
}

/// The one-room fixture: sector 0 is the `0..256` room, light 160,
/// untagged.
fn one_room() -> Map {
    room_map(vec![room(0_i32, 256_i32, 160_i32, 0_i32)])
}

/// A solid spec for the listed sectors at `bottom..top`, borrowing the
/// sector list from the caller.
fn spec_at(sectors: &[usize], bottom: i32, top: i32) -> Floor3DSpec<'_> {
    Floor3DSpec {
        sectors,
        bottom,
        top,
        kind: FloorKind::Solid,
        top_flat: "SLABTOP",
        bottom_flat: "SLABOTM",
        side: "BRIDGE",
        alpha: 255_i32,
        light: 160_i32,
        flags: 0_i32,
        draw_inside: false,
    }
}

/// The error code of `error`, for compact asserts.
fn code(error: &CyberError) -> &str {
    error.code()
}

/// The message of a refusal that must be an `InvalidArgument`.
fn invalid(error: &CyberError) -> String {
    assert_eq!(code(error), "invalid_argument", "refusal code");
    error.to_string()
}

/// The message of a refusal that must be a `Conflict`.
fn conflict(error: &CyberError) -> String {
    assert_eq!(code(error), "conflict", "refusal code");
    error.to_string()
}

/// The message of a refusal that must be an `Internal`.
fn internal(error: &CyberError) -> String {
    assert_eq!(code(error), "internal", "refusal code");
    error.to_string()
}

/// The slabs landing in sector `index`, owned so the reader's
/// temporary never dangles.
fn slabs_in(map: &Map, index: usize) -> Vec<Slab> {
    floors3d::slabs(map)
        .into_iter()
        .nth(index)
        .unwrap_or_default()
}

#[test]
fn the_kind_and_flag_tables_match_the_wire_names() {
    assert_eq!(FloorKind::Solid.name(), "solid");
    assert_eq!(FloorKind::Water.name(), "water");
    assert_eq!(FloorKind::NonSolid.name(), "nonsolid");
    assert_eq!(FloorKind::Solid.style_word(), 1_i32);
    assert_eq!(FloorKind::Water.style_word(), 2_i32);
    assert_eq!(FloorKind::NonSolid.style_word(), 3_i32);
    assert_eq!(FloorKind::default(), FloorKind::Solid);
    assert_eq!(FloorKind::Water.default_alpha(), 128_i32);
    assert_eq!(FloorKind::Solid.default_alpha(), 255_i32);
    assert!(FloorKind::Water.default_draw_inside());
    assert!(!FloorKind::Solid.default_draw_inside());
    assert_eq!(
        FloorFlag::NoShadow.bit() | FloorFlag::Fog.bit(),
        5_i32,
        "the two low bits"
    );
    assert_eq!(
        flag_word(&[FloorFlag::Thin, FloorFlag::NoDamage]),
        8_i32 | 2048_i32,
        "the word is the sum of the bits"
    );
    assert_eq!(flag_word(&[]), 0_i32, "no flags, no word");
}

#[test]
fn a_solid_build_draws_the_control_sector_and_dresses_its_first_line() {
    let mut map = one_room();
    let targets = vec![0_usize];
    let built = build_floor3d(&mut map, &spec_at(&targets, 64_i32, 80_i32)).expect("a solid slab");
    assert_eq!(built.tag, 1_i32, "a fresh tag above the map's tags");
    assert_eq!(built.control_sector, 1_usize, "the appended sector");
    assert_eq!(built.sectors, vec![0_usize], "the targets echo back");

    let control = map.sectors.get(1).expect("the control sector");
    assert_eq!(
        (control.floor_height, control.ceiling_height),
        (64_i32, 80_i32),
        "the control's heights are the slab's"
    );
    assert_eq!(control.floor_flat, "SLABOTM", "the bottom flat");
    assert_eq!(control.ceiling_flat, "SLABTOP", "the top flat");
    assert_eq!(control.light, 160_i32, "the light as given");
    assert_eq!(control.tag, 0_i32, "the control carries no tag");

    let line = map.linedefs.get(built.control_line).expect("the line");
    assert_eq!(line.special, 160_i32, "the Sector_Set3DFloor special");
    assert_eq!(
        line.args,
        [1_i32, 1_i32, 0_i32, 255_i32, 0_i32],
        "the arguments"
    );
    assert_eq!(
        map.side_sector(line.front),
        Some(1_usize),
        "the control sector fronts the special line"
    );
    let front = map
        .sidedefs
        .get(line.front.expect("a front side"))
        .expect("the side");
    assert_eq!(
        front.middle, "BRIDGE",
        "the side texture on the front middle"
    );

    assert_eq!(
        map.sectors.get(0).expect("the target").tag,
        1_i32,
        "the minted tag went into the free tag slot"
    );
    let slabs = slabs_in(&map, 0_usize);
    assert_eq!(slabs.len(), 1_usize, "the room holds the slab");
    assert_eq!(slabs[0].top, 80_i32);
    assert_eq!(slabs[0].bottom, 64_i32);
    assert_eq!(slabs[0].kind, SlabKind::Solid);
    assert_eq!(slabs[0].top_flat, "SLABTOP");
    assert_eq!(slabs[0].bottom_flat, "SLABOTM");
    assert_eq!(
        built.openings.get(&0_usize),
        Some(&vec![(0_i32, 64_i32), (80_i32, 256_i32)]),
        "the gaps under and above the slab"
    );
    assert!(built.warnings.is_empty(), "a roomy slab warns of nothing");
}

#[test]
fn the_control_square_sits_outside_the_map_at_the_column_foot() {
    let mut map = one_room();
    let targets = vec![0_usize];
    let built = build_floor3d(&mut map, &spec_at(&targets, 64_i32, 80_i32)).expect("a solid slab");
    let index = SectorIndex::new(&map);
    let (min_x, min_y, max_x, max_y) = index.bbox(built.control_sector).expect("the control's box");
    assert!(
        min_x >= 384_i32,
        "128 right of the map's 256, rounded: {min_x}"
    );
    assert_eq!(
        min_x.rem_euclid(64_i32),
        0_i32,
        "the column lands on a 64 multiple: {min_x}"
    );
    assert_eq!(max_x.saturating_sub(min_x), CONTROL_SIZE, "32 wide");
    assert_eq!(min_y, 0_i32, "the column foot is the map's min y");
    assert_eq!(max_y.saturating_sub(min_y), CONTROL_SIZE, "32 tall");
    assert!(
        !floors3d::control_sectors(&map).contains(&0_usize),
        "the room is no control"
    );
}

#[test]
fn the_water_and_non_solid_kinds_write_their_style_words() {
    let mut water = one_room();
    let targets = vec![0_usize];
    let mut water_spec = spec_at(&targets, 64_i32, 80_i32);
    water_spec.kind = FloorKind::Water;
    water_spec.alpha = 128_i32;
    water_spec.draw_inside = true;
    let built = build_floor3d(&mut water, &water_spec).expect("water");
    let line = water.linedefs.get(built.control_line).expect("the line");
    assert_eq!(
        line.args,
        [1_i32, 6_i32, 0_i32, 128_i32, 0_i32],
        "swimmable plus the draw-inside bit, alpha 128"
    );
    assert_eq!(slabs_in(&water, 0_usize)[0].kind, SlabKind::Swimmable);

    let mut hollow = one_room();
    let mut hollow_spec = spec_at(&targets, 64_i32, 80_i32);
    hollow_spec.kind = FloorKind::NonSolid;
    let hollow_built = build_floor3d(&mut hollow, &hollow_spec).expect("non-solid");
    let hollow_line = hollow
        .linedefs
        .get(hollow_built.control_line)
        .expect("the line");
    assert_eq!(
        hollow_line.args[1], 3_i32,
        "the non-solid style, inside off"
    );
    assert_eq!(slabs_in(&hollow, 0_usize)[0].kind, SlabKind::NonSolid);
}

#[test]
fn a_shared_tag_is_reused_when_no_other_sector_holds_it() {
    let mut map = room_map(vec![
        room(0_i32, 256_i32, 160_i32, 5_i32),
        room(0_i32, 256_i32, 160_i32, 5_i32),
    ]);
    let targets = vec![0_usize, 1_usize];
    let built =
        build_floor3d(&mut map, &spec_at(&targets, 64_i32, 80_i32)).expect("two targets, one tag");
    assert_eq!(built.tag, 5_i32, "the shared tag is reused");
    assert_eq!(map.sectors.get(0).expect("a").tag, 5_i32, "untouched");
    assert_eq!(map.sectors.get(1).expect("b").tag, 5_i32, "untouched");
    let line = map.linedefs.get(built.control_line).expect("the line");
    assert_eq!(line.args[0], 5_i32, "the line answers with the shared tag");
    assert_eq!(slabs_in(&map, 0_usize).len(), 1_usize);
    assert_eq!(
        slabs_in(&map, 1_usize).len(),
        1_usize,
        "both targets hold it"
    );
}

#[test]
fn a_minted_tag_stamps_the_free_slot_and_appends_moreids() {
    let mut map = room_map(vec![
        room(0_i32, 256_i32, 160_i32, 0_i32),
        room(32_i32, 128_i32, 192_i32, 3_i32),
    ]);
    let targets = vec![0_usize, 1_usize];
    let built =
        build_floor3d(&mut map, &spec_at(&targets, 64_i32, 80_i32)).expect("mixed tags mint");
    assert_eq!(built.tag, 4_i32, "one above the highest tag 3");
    assert_eq!(
        map.sectors.get(0).expect("a").tag,
        4_i32,
        "the free slot takes it"
    );
    let tagged = map.sectors.get(1).expect("b");
    assert_eq!(tagged.tag, 3_i32, "a taken tag stays");
    assert_eq!(
        tagged.extra.get("moreids").map(String::as_str),
        Some("\"4\""),
        "the minted tag rides moreids"
    );
}

#[test]
fn moreids_append_keeps_the_existing_list() {
    let mut sector = room(0_i32, 256_i32, 160_i32, 3_i32);
    sector
        .extra
        .insert("moreids".to_owned(), "\"31 42\"".to_owned());
    let mut map = room_map(vec![sector]);
    let targets = vec![0_usize];
    stamp_tags(&mut map, &targets, 7_i32);
    let stamped = map.sectors.first().expect("the sector");
    assert_eq!(
        stamped.extra.get("moreids").map(String::as_str),
        Some("\"31 42 7\""),
        "the new tag joins the quoted list"
    );
    stamp_tags(&mut map, &targets, 7_i32);
    assert_eq!(
        map.sectors
            .first()
            .expect("the sector")
            .extra
            .get("moreids")
            .map(String::as_str),
        Some("\"31 42 7\""),
        "a tag the list already holds is not appended twice"
    );
}

#[test]
fn a_tag_held_elsewhere_is_minted_instead_of_reused() {
    let mut direct = room_map(vec![
        room(0_i32, 256_i32, 160_i32, 5_i32),
        room(0_i32, 256_i32, 160_i32, 5_i32),
        room(0_i32, 256_i32, 160_i32, 5_i32),
    ]);
    let targets = vec![0_usize, 1_usize];
    let built = build_floor3d(&mut direct, &spec_at(&targets, 64_i32, 80_i32))
        .expect("the third sector holds 5");
    assert_eq!(built.tag, 6_i32, "a fresh tag mints above the 5");
    assert_eq!(direct.sectors[2].tag, 5_i32, "the holder is untouched");

    let mut through_moreids = room_map(vec![
        room(0_i32, 256_i32, 160_i32, 5_i32),
        room(0_i32, 256_i32, 160_i32, 5_i32),
        room(0_i32, 256_i32, 160_i32, 0_i32),
    ]);
    through_moreids.sectors[2]
        .extra
        .insert("moreids".to_owned(), "\"5\"".to_owned());
    let moreids_built = build_floor3d(&mut through_moreids, &spec_at(&targets, 64_i32, 80_i32))
        .expect("moreids counts as a holder");
    assert_eq!(
        moreids_built.tag, 6_i32,
        "a moreids holder blocks the reuse too"
    );
}

#[test]
fn the_heights_need_thickness_unless_thin() {
    let targets = vec![0_usize];
    let upside_down = spec_at(&targets, 80_i32, 64_i32);
    let message = invalid(&check_heights(&upside_down).expect_err("top under bottom"));
    assert!(
        message.contains("top 64 is not above bottom 80"),
        "{message}"
    );
    let same = spec_at(&targets, 64_i32, 64_i32);
    check_heights(&same).expect_err("equal heights need thin too");
    let mut thin = same;
    thin.flags = FloorFlag::Thin.bit();
    check_heights(&thin).expect("thin takes zero thickness");

    let mut map = one_room();
    let built = build_floor3d(&mut map, &thin).expect("a thin layer builds");
    assert_eq!(slabs_in(&map, 0_usize)[0].top, 64_i32);
    assert_eq!(
        built.openings.get(&0_usize).map(|gaps| gaps.len()),
        Some(1_usize),
        "the zero-thickness layer blocks nothing"
    );
}

#[test]
fn a_slab_that_touches_no_part_of_the_room_is_refused() {
    let mut map = one_room();
    let targets = vec![0_usize];
    let above = spec_at(&targets, 260_i32, 300_i32);
    let upper_message = conflict(&build_floor3d(&mut map, &above).expect_err("above the room"));
    assert!(
        upper_message.contains("does not touch sector 0"),
        "{upper_message}"
    );
    let below = spec_at(&targets, -100_i32, -50_i32);
    let lower_message = conflict(&build_floor3d(&mut map, &below).expect_err("under the room"));
    assert!(
        lower_message.contains("does not touch sector 0"),
        "{lower_message}"
    );
    assert_eq!(map.sectors.len(), 1_usize, "the refusals drew nothing");
}

#[test]
fn a_control_sector_cannot_target_itself() {
    let mut map = one_room();
    let targets = vec![0_usize];
    let built =
        build_floor3d(&mut map, &spec_at(&targets, 64_i32, 80_i32)).expect("the first slab");
    let selfish = vec![built.control_sector];
    let message = conflict(
        &build_floor3d(&mut map, &spec_at(&selfish, 96_i32, 112_i32))
            .expect_err("a control target"),
    );
    assert!(
        message.contains(&format!("sector {} is itself", built.control_sector)),
        "{message}"
    );
}

#[test]
fn a_sector_outside_the_map_is_refused_and_a_vertexless_map_refused_too() {
    let mut map = one_room();
    let stray = vec![9_usize];
    {
        let message = invalid(
            &build_floor3d(&mut map, &spec_at(&stray, 64_i32, 80_i32)).expect_err("no sector 9"),
        );
        assert!(message.contains("sector 9 is outside"), "{message}");
    }

    let mut hollow = Map {
        format: MapFormat::Udmf,
        sectors: vec![room(0_i32, 256_i32, 160_i32, 0_i32)],
        ..Map::default()
    };
    let targets = vec![0_usize];
    let message = invalid(
        &build_floor3d(&mut hollow, &spec_at(&targets, 64_i32, 80_i32)).expect_err("no vertices"),
    );
    assert!(message.contains("no vertices"), "{message}");
}

#[test]
fn the_headroom_warnings_name_the_tight_sector() {
    let map = one_room();
    let targets = vec![0_usize];
    let warnings = gather_warnings(&map, &spec_at(&targets, 16_i32, 240_i32));
    assert_eq!(warnings.len(), 2_usize, "both gaps are tight");
    assert!(
        warnings[0].contains("sector 0") && warnings[0].contains("floor"),
        "{:?}",
        warnings[0]
    );
    assert!(
        warnings[1].contains("sector 0") && warnings[1].contains("ceiling"),
        "{:?}",
        warnings[1]
    );
    let roomy = gather_warnings(&map, &spec_at(&targets, 64_i32, 80_i32));
    assert!(
        roomy.is_empty(),
        "56 units of headroom each side warn of nothing"
    );
}

#[test]
fn a_sloped_target_warns() {
    let mut map = one_room();
    let sector = map.sectors.get_mut(0).expect("the room");
    sector
        .extra
        .insert("floorplane_a".to_owned(), "0".to_owned());
    sector
        .extra
        .insert("floorplane_b".to_owned(), "1".to_owned());
    sector
        .extra
        .insert("floorplane_c".to_owned(), "1".to_owned());
    sector
        .extra
        .insert("floorplane_d".to_owned(), "0".to_owned());
    assert!(
        !sector_plane(sector, Surface::Floor).is_flat(),
        "the stored equation reads sloped"
    );
    let targets = vec![0_usize];
    let warnings = gather_warnings(&map, &spec_at(&targets, 64_i32, 80_i32));
    assert_eq!(warnings.len(), 1_usize, "only the floor is sloped");
    assert!(warnings[0].contains("floor is sloped"), "{:?}", warnings[0]);
}

/// The map the overlap tests ride: the tagged room plus a hand-built
/// control sector 1 (the `64..96` control) - a real 32-square at
/// `640,0` outside the map with a special-160 line placing a solid
/// `64..96` slab into the tagged room - so the overlay rebuild has real
/// geometry to keep.
fn room_with_existing_slab() -> Map {
    let mut map = room_map(vec![
        room(0_i32, 256_i32, 160_i32, 7_i32),
        room(64_i32, 96_i32, 160_i32, 0_i32),
    ]);
    map.vertices.extend([
        vertex(640, 0),
        vertex(672, 0),
        vertex(672, 32),
        vertex(640, 32),
    ]);
    for _ in 0_usize..4_usize {
        map.sidedefs.push(side("-", "-", "BRIDGE", 1_usize));
    }
    let mut special = solid_line(4, 5, 4);
    special.special = 160_i32;
    special.args = [7_i32, 1_i32, 0_i32, 255_i32, 0_i32];
    map.linedefs.push(special);
    map.linedefs.push(solid_line(5, 6, 5));
    map.linedefs.push(solid_line(6, 7, 6));
    map.linedefs.push(solid_line(7, 4, 7));
    map
}

#[test]
fn an_overlap_with_an_existing_solid_slab_warns() {
    let map = room_with_existing_slab();
    assert_eq!(
        slabs_in(&map, 0_usize).len(),
        1_usize,
        "the hand-built line places its slab"
    );
    let targets = vec![0_usize];
    let warnings = gather_warnings(&map, &spec_at(&targets, 80_i32, 120_i32));
    assert_eq!(warnings.len(), 1_usize, "the overlap is the one warning");
    assert!(
        warnings[0].contains("overlaps the existing solid slab 64..96"),
        "{:?}",
        warnings[0]
    );
}

#[test]
fn the_overlapping_build_lands_both_slabs_and_merges_their_spans() {
    let mut map = room_with_existing_slab();
    let targets = vec![0_usize];
    let built = build_floor3d(&mut map, &spec_at(&targets, 80_i32, 120_i32))
        .expect("the overlapping slab builds");
    assert_eq!(built.tag, 7_i32, "the shared tag is reused");
    assert_eq!(slabs_in(&map, 0_usize).len(), 2_usize, "both slabs land");
    assert_eq!(
        built.openings.get(&0_usize),
        Some(&vec![(0_i32, 64_i32), (120_i32, 256_i32)]),
        "the overlapping spans merge"
    );
}

#[test]
fn a_second_build_stacks_another_control_sector_on_the_shared_tag() {
    let mut map = one_room();
    let targets = vec![0_usize];
    let first =
        build_floor3d(&mut map, &spec_at(&targets, 64_i32, 80_i32)).expect("the first slab");
    let second =
        build_floor3d(&mut map, &spec_at(&targets, 120_i32, 140_i32)).expect("the second slab");
    assert_eq!(second.tag, first.tag, "the second build reuses the tag");
    assert_ne!(
        second.control_sector, first.control_sector,
        "two control sectors in different cells"
    );
    assert_ne!(second.control_line, first.control_line);
    assert_eq!(floors3d::control_sectors(&map).len(), 2_usize);
    assert_eq!(slabs_in(&map, 0_usize).len(), 2_usize);
    assert_eq!(
        gather_openings(&map, &targets).get(&0_usize),
        Some(&vec![
            (0_i32, 64_i32),
            (80_i32, 120_i32),
            (140_i32, 256_i32)
        ]),
        "three gaps between the two slabs"
    );
}

#[test]
fn the_cell_walk_takes_the_first_free_cell() {
    // The column starts 128 right of 512, rounded to 640.
    {
        let (column, row) = free_cell(512_i32, 0_i32, &[]).expect("a free map");
        assert_eq!((column, row), (640_i64, 0_i32), "the column foot");
    }
    // A box on the first cell pushes the walk one step up.
    {
        let taken = vec![(640_i32, 0_i32, 672_i32, 32_i32)];
        let (column, row) = free_cell(512_i32, 0_i32, &taken).expect("the next cell");
        assert_eq!((column, row), (640_i64, 64_i32), "one step up the column");
    }
    // A box covering the whole column wraps to the next column, 64 right.
    {
        let full = vec![(640_i32, 0_i32, 672_i32, 32_032_i32)];
        let (column, row) = free_cell(512_i32, 0_i32, &full).expect("a new column");
        assert_eq!(
            (column, row),
            (704_i64, 0_i32),
            "64 to the right, foot again"
        );
    }
}

#[test]
fn the_cell_walk_refuses_to_run_past_its_cap() {
    // Two whole columns of occupied cells: the walk outlasts the cap
    // before the third column comes free.
    let boxes = vec![
        (640_i32, 0_i32, 672_i32, 32_032_i32),
        (704_i32, 0_i32, 736_i32, 32_032_i32),
    ];
    let message = internal(&free_cell(512_i32, 0_i32, &boxes).expect_err("no free cell"));
    assert!(message.contains("no free control cell"), "{message}");
}

#[test]
fn the_round_up_lands_on_multiples_and_the_square_is_32_wide() {
    assert_eq!(round_up_column(0_i32), 0_i64);
    assert_eq!(round_up_column(100_i32), 128_i64);
    assert_eq!(round_up_column(640_i32), 640_i64, "a multiple stays");
    assert_eq!(round_up_column(-10_i32), 0_i64, "negatives round up too");
    assert_eq!(
        square(640_i64, 0_i32),
        vec![(640_i64, 0_i64), (672, 0), (672, 32), (640, 32)],
        "counterclockwise from the lower left"
    );
}

#[test]
fn the_resolve_tag_helper_matches_the_build() {
    let map = one_room();
    let targets = vec![0_usize];
    assert_eq!(
        resolve_tag(&map, &targets),
        1_i32,
        "a fresh tag on one room"
    );
    let tagged = room_map(vec![room(0_i32, 256_i32, 160_i32, 9_i32)]);
    assert_eq!(resolve_tag(&tagged, &targets), 9_i32, "the held tag wins");
}

#[test]
fn the_verify_step_refuses_a_map_where_no_slab_landed() {
    let map = one_room();
    let before = BTreeMap::new();
    let targets = vec![0_usize];
    let message = internal(
        &verify_slabs(&map, &before, &spec_at(&targets, 64_i32, 80_i32), 1_usize)
            .expect_err("no slab there"),
    );
    assert!(message.contains("did not land in sector 0"), "{message}");
}

#[test]
fn dress_special_line_refuses_a_sector_fronting_no_line() {
    let mut map = Map::default();
    let targets = vec![0_usize];
    let message = internal(
        &dress_special_line(&mut map, 0_usize, &spec_at(&targets, 64_i32, 80_i32), 1_i32)
            .expect_err("no lines at all"),
    );
    assert!(message.contains("fronts no linedef"), "{message}");
}
