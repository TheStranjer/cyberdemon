//! The slope-things step's unit tests, all on hand-made `Hexen`-family
//! maps: the five `UZDoom`-measured cases - the point-line pair, the
//! set-slope pair, the copy plane, the triangle's `zfloor` vertex and
//! the Vavoom floor - each within 1/50 unit; the ceiling twins 1501,
//! 1505 and 9511; the vertex raised by thing 1504; the square sector
//! that ignores vertex heights; the copy that follows the vertex
//! heights; 9502 at `t = 90` staying flat; and the refusals - a thing
//! outside every sector, no line with the id, a thing lying on its own
//! line - plus the line-id and first-line branches.

use alloc::collections::BTreeMap;

use crate::wad::classify::MapFormat;
use crate::wad::map::Plane;
use crate::wad::map::model::{Linedef, Map, Sector, Sidedef, Thing, Vertex};
use crate::wad::map::planes::resolve_planes;
use crate::wad::name::LumpName;

/// One whole unit in 16.16, as `i64`.
const FRAC: i64 = 0x0001_0000_i64;
/// The ticket's 1/50-unit tolerance in 16.16, rounded up.
const TOL: u64 = 1_311;

/// A valid parsed name for test data.
fn name(text: &str) -> LumpName {
    LumpName::parse(text).expect("test names are valid")
}

/// A new empty `UDMF` map: no namespace, so the `Hexen` flag family
/// whose slopes the pass reads.
fn new_map() -> Map {
    Map {
        name: name("MAP01"),
        format: MapFormat::Udmf,
        udmf_namespace: None,
        ..Map::default()
    }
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

/// A one-sided linedef from vertex `v1` to `v2` wearing sidedef
/// `front`.
fn line(v1: usize, v2: usize, front: usize) -> Linedef {
    Linedef {
        v1,
        v2,
        front: Some(front),
        ..Default::default()
    }
}

/// A thing of the given kind standing at `x`/`y` with spawn height
/// `z`; the caller sets the `angle`, `tid` and `args` it needs.
fn thing_at(kind: i32, x: i32, y: i32, z: i32) -> Thing {
    Thing {
        x,
        y,
        z,
        kind,
        ..Thing::default()
    }
}

/// Adds a square room with its lower-left corner at `corner`, side
/// `extent`, wearing `room` as its sector, every side fronting the
/// room; answers the sector's index and the west line's index, the
/// room's first linedef.
fn add_room(map: &mut Map, corner: (i32, i32), extent: i32, room: Sector) -> (usize, usize) {
    let (x, y) = corner;
    let base = map.vertices.len();
    let right = x.saturating_add(extent);
    let top = y.saturating_add(extent);
    map.vertices.push(vertex(x, y));
    map.vertices.push(vertex(right, y));
    map.vertices.push(vertex(right, top));
    map.vertices.push(vertex(x, top));
    let sector = map.sectors.len();
    map.sectors.push(room);
    let sides = map.sidedefs.len();
    for _ in 0_i32..4_i32 {
        map.sidedefs.push(side(sector));
    }
    let west = map.linedefs.len();
    map.linedefs.push(line(base, base.saturating_add(3), sides));
    map.linedefs.push(line(
        base.saturating_add(3),
        base.saturating_add(2),
        sides.saturating_add(1),
    ));
    map.linedefs.push(line(
        base.saturating_add(2),
        base.saturating_add(1),
        sides.saturating_add(2),
    ));
    map.linedefs
        .push(line(base.saturating_add(1), base, sides.saturating_add(3)));
    (sector, west)
}

/// Adds a triangle sector connecting the three points in order - the
/// sides a→b, b→c and c→a, every side fronting the sector - wearing
/// `room`; answers the sector's index. Wind the points so the front
/// faces inside.
fn add_triangle(map: &mut Map, points: [(i32, i32); 3], room: Sector) -> usize {
    let base = map.vertices.len();
    for (x, y) in points {
        map.vertices.push(vertex(x, y));
    }
    let sector = map.sectors.len();
    map.sectors.push(room);
    let sides = map.sidedefs.len();
    for _ in 0_i32..3_i32 {
        map.sidedefs.push(side(sector));
    }
    map.linedefs.push(line(base, base.saturating_add(1), sides));
    map.linedefs.push(line(
        base.saturating_add(1),
        base.saturating_add(2),
        sides.saturating_add(1),
    ));
    map.linedefs
        .push(line(base.saturating_add(2), base, sides.saturating_add(2)));
    sector
}

/// Asserts `plane` answers `want` whole units over `(x, y)` within the
/// ticket's 1/50-unit tolerance.
fn assert_height(plane: &Plane, x: i64, y: i64, want: i64) {
    let got = plane.z16_at(x, y);
    let expected = want.saturating_mul(FRAC);
    let gap = got
        .checked_sub(expected)
        .expect("the heights are near")
        .unsigned_abs();
    assert!(
        gap <= TOL,
        "at ({x}, {y}) got {got}, want {expected} within 1/50 unit"
    );
}

#[test]
fn the_measured_point_line_pair_slopes_the_floor_and_ceiling() {
    let mut map = new_map();
    let (_room, west) = add_room(&mut map, (1_000_i32, 0_i32), 256, sector(0, 256, 0));
    map.linedefs.get_mut(west).expect("the west line").tag = 7_i32;
    let mut floor_thing = thing_at(9_500, 1_128, 128, 64);
    floor_thing.args = [7_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(floor_thing);
    let mut ceiling_thing = thing_at(9_501, 1_128, 120, -64);
    ceiling_thing.args = [7_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(ceiling_thing);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert_height(&row.floor, 1_000, 64, 0);
    assert_height(&row.floor, 1_128, 64, 64);
    assert_height(&row.floor, 1_256, 64, 128);
    assert_height(&row.ceiling, 1_000, 64, 256);
    assert_height(&row.ceiling, 1_128, 64, 192);
    assert_height(&row.ceiling, 1_256, 64, 128);
}

#[test]
fn the_measured_set_slope_pair_tilts_floor_and_ceiling() {
    let mut map = new_map();
    add_room(&mut map, (2_000_i32, 0_i32), 256, sector(0, 512, 30));
    let mut floor_thing = thing_at(9_502, 2_128, 128, 100);
    floor_thing.args = [45_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(floor_thing);
    let mut ceiling_thing = thing_at(9_503, 2_128, 120, 0);
    ceiling_thing.args = [45_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(ceiling_thing);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert_height(&row.floor, 2_000, 64, 228);
    assert_height(&row.floor, 2_128, 64, 100);
    assert_height(&row.floor, 2_256, 64, -28);
    assert_height(&row.ceiling, 2_000, 64, 640);
    assert_height(&row.ceiling, 2_128, 64, 512);
    assert_height(&row.ceiling, 2_256, 64, 384);
}

#[test]
fn the_measured_copy_thing_carries_the_sloped_floor_across() {
    let mut map = new_map();
    add_room(&mut map, (2_000_i32, 0_i32), 256, sector(0, 512, 30));
    let mut sloper = thing_at(9_502, 2_128, 128, 100);
    sloper.args = [45_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(sloper);
    add_room(&mut map, (3_000_i32, 0_i32), 256, sector(0, 256, 0));
    let mut copier = thing_at(9_510, 3_128, 128, 0);
    copier.args = [30_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(copier);
    let resolved = resolve_planes(&map);
    let source = resolved.first().expect("the source room");
    let receiver = resolved.get(1).expect("the copying room");
    assert_eq!(
        receiver.floor, source.floor,
        "the equation copies, not moves"
    );
    assert_height(&source.floor, 2_128, 64, 100);
    assert_height(&receiver.floor, 3_000, 64, -772);
}

#[test]
fn the_measured_triangle_vertex_height_slopes_the_floor() {
    let mut map = new_map();
    add_triangle(
        &mut map,
        [(4_000_i32, 0_i32), (4_000_i32, 256_i32), (4_256_i32, 0_i32)],
        sector(0, 256, 0),
    );
    map.vertices
        .first_mut()
        .expect("the first vertex")
        .extra
        .insert("zfloor".to_owned(), "96".to_owned());
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the triangle");
    assert_height(&row.floor, 4_000, 0, 96);
    assert_height(&row.floor, 4_128, 0, 48);
    assert_height(&row.floor, 4_000, 256, 0);
    assert_height(&row.ceiling, 4_000, 0, 256);
}

#[test]
fn the_measured_vavoom_thing_slopes_from_its_tid_line() {
    let mut map = new_map();
    let (_room, west) = add_room(&mut map, (5_000_i32, 0_i32), 256, sector(0, 256, 0));
    map.linedefs.get_mut(west).expect("the west line").args = [9_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    let mut vavoom = thing_at(1_500, 5_128, 128, 40);
    vavoom.tid = 9_i32;
    map.things.push(vavoom);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert_height(&row.floor, 5_000, 64, 0);
    assert_height(&row.floor, 5_128, 64, 40);
    assert!(row.ceiling.is_flat(), "the ceiling keeps its flat height");
}

#[test]
fn the_vavoom_ceiling_twin_slopes_from_its_tid_line() {
    let mut map = new_map();
    let (_room, west) = add_room(&mut map, (6_000_i32, 0_i32), 256, sector(0, 256, 0));
    map.linedefs.get_mut(west).expect("the west line").args = [5_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    let mut vavoom = thing_at(1_501, 6_128, 128, 192);
    vavoom.tid = 5_i32;
    map.things.push(vavoom);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert_height(&row.ceiling, 6_000, 64, 256);
    assert_height(&row.ceiling, 6_128, 64, 192);
    assert!(row.floor.is_flat(), "the floor keeps its flat height");
}

#[test]
fn the_vertex_ceiling_thing_raises_a_triangle_ceiling() {
    let mut map = new_map();
    add_triangle(
        &mut map,
        [(7_000_i32, 0_i32), (7_000_i32, 256_i32), (7_256_i32, 0_i32)],
        sector(0, 256, 0),
    );
    let raiser = thing_at(1_505, 7_000, 0, 128);
    map.things.push(raiser);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the triangle");
    assert_height(&row.ceiling, 7_000, 0, 128);
    assert_height(&row.ceiling, 7_000, 256, 256);
    assert_height(&row.ceiling, 7_256, 0, 256);
    assert!(row.floor.is_flat(), "the floor keeps its flat height");
}

#[test]
fn the_copy_ceiling_twin_carries_a_sloped_ceiling_across() {
    let mut map = new_map();
    add_room(&mut map, (8_000_i32, 0_i32), 256, sector(0, 512, 77));
    let mut sloper = thing_at(9_503, 8_128, 128, 0);
    sloper.args = [45_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(sloper);
    add_room(&mut map, (9_000_i32, 0_i32), 256, sector(0, 256, 0));
    let mut copier = thing_at(9_511, 9_128, 128, 0);
    copier.args = [77_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(copier);
    let resolved = resolve_planes(&map);
    let source = resolved.first().expect("the source room");
    let receiver = resolved.get(1).expect("the copying room");
    assert_eq!(
        receiver.ceiling, source.ceiling,
        "the equation copies, not moves"
    );
    assert_height(&receiver.ceiling, 9_000, 64, -360);
}

#[test]
fn a_vertex_raised_by_a_floor_thing_slopes_the_triangle_floor() {
    let mut map = new_map();
    add_triangle(
        &mut map,
        [
            (10_000_i32, 0_i32),
            (10_000_i32, 256_i32),
            (10_256_i32, 0_i32),
        ],
        sector(0, 256, 0),
    );
    let raiser = thing_at(1_504, 10_000, 0, 96);
    map.things.push(raiser);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the triangle");
    assert_height(&row.floor, 10_000, 0, 96);
    assert_height(&row.floor, 10_128, 0, 48);
    assert_height(&row.floor, 10_000, 256, 0);
}

#[test]
fn a_square_sector_ignores_vertex_heights() {
    let mut map = new_map();
    add_room(&mut map, (11_000_i32, 0_i32), 256, sector(0, 256, 0));
    let corner = map.vertices.first_mut().expect("the first vertex");
    corner.extra.insert("zfloor".to_owned(), "96".to_owned());
    corner.extra.insert("zceiling".to_owned(), "300".to_owned());
    let raiser = thing_at(1_504, 11_000, 0, 64);
    map.things.push(raiser);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert!(row.floor.is_flat(), "the square keeps its flat floor");
    assert_height(&row.floor, 11_128, 128, 0);
    assert!(row.ceiling.is_flat(), "the square keeps its flat ceiling");
    assert_height(&row.ceiling, 11_128, 128, 256);
}

#[test]
fn the_copy_thing_sees_the_vertex_heights() {
    let mut map = new_map();
    add_triangle(
        &mut map,
        [
            (12_000_i32, 0_i32),
            (12_000_i32, 256_i32),
            (12_256_i32, 0_i32),
        ],
        sector(0, 256, 44),
    );
    map.vertices
        .first_mut()
        .expect("the first vertex")
        .extra
        .insert("zfloor".to_owned(), "96".to_owned());
    add_room(&mut map, (13_000_i32, 0_i32), 256, sector(0, 256, 0));
    let mut copier = thing_at(9_510, 13_128, 128, 0);
    copier.args = [44_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(copier);
    let resolved = resolve_planes(&map);
    let source = resolved.first().expect("the triangle");
    let receiver = resolved.get(1).expect("the room");
    assert_eq!(
        receiver.floor, source.floor,
        "the copy takes the sloped plane"
    );
    assert!(
        !receiver.floor.is_flat(),
        "the copied floor is no flat plane"
    );
    assert_height(&receiver.floor, 12_000, 0, 96);
}

#[test]
fn a_ninety_degree_set_slope_stays_flat() {
    let mut map = new_map();
    add_room(&mut map, (14_000_i32, 0_i32), 256, sector(0, 256, 0));
    let mut flat_thing = thing_at(9_502, 14_128, 128, 64);
    flat_thing.args = [90_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(flat_thing);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert!(row.floor.is_flat(), "t = 90 leaves the floor flat");
    assert_height(&row.floor, 14_000, 0, 64);
    assert_height(&row.floor, 15_000, 900, 64);
}

#[test]
fn a_thing_outside_every_sector_does_nothing() {
    let mut map = new_map();
    let (_room, west) = add_room(&mut map, (15_000_i32, 0_i32), 256, sector(0, 256, 0));
    map.linedefs.get_mut(west).expect("the west line").tag = 7_i32;
    for kind in [9_500_i32, 9_502_i32, 1_500_i32, 9_510_i32] {
        let mut stray = thing_at(kind, 16_000, 16_000, 64);
        stray.args = [7_i32, 0_i32, 0_i32, 0_i32, 0_i32];
        stray.tid = 7_i32;
        map.things.push(stray);
    }
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert!(row.floor.is_flat(), "the stray things slope nothing");
    assert!(row.ceiling.is_flat(), "neither surface moves");
}

#[test]
fn a_point_line_thing_without_its_line_does_nothing() {
    let mut map = new_map();
    add_room(&mut map, (17_000_i32, 0_i32), 256, sector(0, 256, 0));
    let mut stray = thing_at(9_500, 17_128, 128, 64);
    stray.args = [999_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(stray);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert!(
        row.floor.is_flat(),
        "no line carries id 999, the floor stays flat"
    );
}

#[test]
fn a_thing_lying_on_its_own_line_is_skipped() {
    let mut map = new_map();
    let (_room, west) = add_room(&mut map, (18_000_i32, 0_i32), 256, sector(0, 256, 0));
    map.linedefs.get_mut(west).expect("the west line").tag = 7_i32;
    let mut on_line = thing_at(9_500, 18_000, 128, 64);
    on_line.args = [7_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(on_line);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert!(
        row.floor.is_flat(),
        "the three points are collinear, the floor stays flat"
    );
}

#[test]
fn a_point_line_thing_reads_the_line_id_from_moreids() {
    let mut map = new_map();
    let (_room, west) = add_room(&mut map, (19_000_i32, 0_i32), 256, sector(0, 256, 0));
    let west_line = map.linedefs.get_mut(west).expect("the west line");
    west_line
        .extra
        .insert("moreids".to_owned(), "\"7 8\"".to_owned());
    let mut marked = thing_at(9_500, 19_128, 128, 64);
    marked.args = [8_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(marked);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert_height(&row.floor, 19_000, 64, 0);
    assert_height(&row.floor, 19_128, 64, 64);
}

#[test]
fn a_vavoom_thing_uses_the_first_line_carrying_its_tid() {
    let mut map = new_map();
    let (_room, west) = add_room(&mut map, (20_000_i32, 0_i32), 256, sector(0, 256, 0));
    map.linedefs.get_mut(west).expect("the west line").args = [3_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.linedefs
        .get_mut(west.saturating_add(1))
        .expect("the north line")
        .args = [3_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    let mut vavoom = thing_at(1_500, 20_128, 128, 40);
    vavoom.tid = 3_i32;
    map.things.push(vavoom);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    assert_height(&row.floor, 20_000, 64, 0);
    assert_height(&row.floor, 20_128, 64, 40);
}

#[test]
fn a_point_line_thing_slopes_every_line_carrying_its_id() {
    let mut map = new_map();
    let (_room, west) = add_room(&mut map, (21_000_i32, 0_i32), 256, sector(0, 256, 0));
    map.linedefs.get_mut(west).expect("the west line").tag = 7_i32;
    map.linedefs
        .get_mut(west.saturating_add(3))
        .expect("the south line")
        .tag = 7_i32;
    let mut marked = thing_at(9_500, 21_128, 128, 64);
    marked.args = [7_i32, 0_i32, 0_i32, 0_i32, 0_i32];
    map.things.push(marked);
    let resolved = resolve_planes(&map);
    let row = resolved.first().expect("the room");
    // The south line's plane coincides with the west line's - its
    // endpoints sit on the first plane and it passes through the
    // thing's point - so the floor keeps rising along +x from the
    // west line: 0 at it, 64 at the thing and 128 at the east line.
    assert_height(&row.floor, 21_000, 64, 0);
    assert_height(&row.floor, 21_128, 64, 64);
    assert_height(&row.floor, 21_256, 64, 128);
}
