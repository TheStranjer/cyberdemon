//! The engine's slope-things step: the thing-driven slopes `UZDoom`
//! reads from a map's slope-carrying things, the third stage of
//! [`resolve_planes`](super::resolve_planes) between the `Plane_Align`
//! lines and the `Plane_Copy` lines.
//!
//! Only the `Hexen` flag family's maps read these specials; the step
//! itself never fails: a thing whose x/y lies outside every sector, a
//! line whose side or vertex reference dangles and a plane that cannot
//! be built (collinear points) all leave the planes they touched
//! alone. One [`SectorIndex`] serves the whole pass, and each thing
//! belongs to the sector containing its x/y. The engine's order, later
//! steps overwriting earlier ones:
//!
//! 1. the point-line (9500/9501), set-slope (9502/9503) and Vavoom
//!    (1500/1501) things, in thing order. Unless said otherwise a
//!    thing's absolute height is its `z` added to the current plane of
//!    its own sector at its x/y - the floor plane for floor things, the
//!    ceiling plane for ceiling things, so a ceiling thing below the
//!    ceiling carries a negative `z`.
//! 2. the vertex heights, for all sectors: things 1504 (floor) and
//!    1505 (ceiling) standing exactly on a vertex, whose raw `z` is the
//!    absolute height, and the `UDMF` vertex fields `zfloor` and
//!    `zceiling`, which win over the things. Only sectors with exactly
//!    three lines take part; a surface whose three vertices carry no
//!    height is left alone, the others read the sector's stored flat
//!    height where a vertex carries none, and the plane passes through
//!    the three points.
//! 3. the copy-plane things 9510 and 9511, in thing order: `args[0]`
//!    is a sector tag ([`has_tag`], first match) whose current plane -
//!    after the vertex heights - the thing's sector takes over,
//!    equation and all. No match: skip.

use alloc::vec;
use alloc::vec::Vec;

use super::resolve::SectorPlanes;
use super::{Plane, Surface, equation};
use crate::fixed::{Angle, FRACUNIT, Fixed, div_round};
use crate::wad::map::geometry::SectorIndex;
use crate::wad::map::model::{Linedef, Map, Sector, Thing, Vertex};
use crate::wad::map::tags::has_tag;

/// The `9500` floor point-line thing: `args[0]` is a line id and every
/// line carrying it slopes the sector on the thing's side of it.
const POINT_LINE_FLOOR: i32 = 9_500;
/// The `9501` ceiling point-line thing: the floor twin on the ceiling.
const POINT_LINE_CEILING: i32 = 9_501;
/// The `9502` floor set-slope thing: the thing's sector's floor takes
/// the thing's point with the thing's angle and `args[0]` tilt.
const SET_SLOPE_FLOOR: i32 = 9_502;
/// The `9503` ceiling set-slope thing: the ceiling twin of 9502, its
/// tilt carrying 180 extra degrees.
const SET_SLOPE_CEILING: i32 = 9_503;
/// The `1500` floor Vavoom thing: the thing's `z` is the absolute
/// height and the sector's first line with a matching `args[0]` anchors
/// the plane.
const VAVOOM_FLOOR: i32 = 1_500;
/// The `1501` ceiling Vavoom thing: the ceiling twin of 1500.
const VAVOOM_CEILING: i32 = 1_501;
/// The `1504` floor vertex-height thing: standing exactly on a vertex,
/// its raw `z` is that vertex's floor height.
const VERTEX_FLOOR_Z: i32 = 1_504;
/// The `1505` ceiling vertex-height thing: the ceiling twin of 1504.
const VERTEX_CEILING_Z: i32 = 1_505;
/// The `9510` floor copy-plane thing: `args[0]` is a sector tag whose
/// current floor plane the thing's sector takes over.
const COPY_FLOOR_PLANE: i32 = 9_510;
/// The `9511` ceiling copy-plane thing: the ceiling twin of 9510.
const COPY_CEILING_PLANE: i32 = 9_511;
/// The `UDMF` vertex field carrying a vertex's floor height as decimal
/// text; it wins over a 1504 thing standing on the vertex.
const VERTEX_FLOOR_FIELD: &str = "zfloor";
/// The `UDMF` vertex field carrying a vertex's ceiling height as
/// decimal text; it wins over a 1505 thing standing on the vertex.
const VERTEX_CEILING_FIELD: &str = "zceiling";
/// The `UDMF` line field carrying a line's extra id numbers, read the
/// way [`has_tag`] reads a sector's `moreids`.
const MORE_IDS: &str = "moreids";

/// Three `(x, y, z16)` points: a plane's defining triple at 16.16
/// heights, the shape [`Plane::from_points_16`] takes.
type Points16 = [(i64, i64, i64); 3];

/// The engine rule a slope thing's kind runs.
#[derive(Clone, Copy)]
enum Step {
    /// 9500/9501: the plane through a line's vertices and the thing.
    PointLine,
    /// 9502/9503: the plane through the thing with a tilt normal.
    SetSlope,
    /// 1500/1501: the plane through a same-TID line's vertices.
    Vavoom,
}

/// One slope thing's request: the thing, the sector holding its x/y
/// and the surface it slopes.
#[derive(Clone, Copy)]
struct Request<'thing> {
    /// The slope thing itself.
    slope_thing: &'thing Thing,
    /// The sector containing the thing's x/y.
    sector: usize,
    /// The surface the thing slopes.
    surface: Surface,
}

/// The pass's shared reads: the map under edit and its one sector
/// index, built once for the whole pass.
struct Pass<'map> {
    /// The map being sloped.
    map: &'map Map,
    /// The sector index of `map`.
    index: SectorIndex,
}

/// The point a slope thing works from: its x/y in map units and its
/// absolute height in 16.16.
#[derive(Clone, Copy)]
struct SlopePoint {
    /// The thing's x in map units.
    x: i64,
    /// The thing's y in map units.
    y: i64,
    /// The thing's absolute height in 16.16.
    z16: i64,
}

/// A direction in 16.16 fixed point: the set-slope thing's plane
/// normal.
#[derive(Clone, Copy)]
struct Normal {
    /// The x component.
    x: Fixed,
    /// The y component.
    y: Fixed,
    /// The z component.
    z: Fixed,
}

/// One vertex's two surface heights in 16.16, `None` where a surface
/// carries no height for it.
#[derive(Clone, Copy, Default)]
struct VertexHeights {
    /// The floor height, from thing 1504 or the `zfloor` field.
    floor: Option<i64>,
    /// The ceiling height, from thing 1505 or the `zceiling` field.
    ceiling: Option<i64>,
}

/// A sector's triangle ready for plane-building: its three vertices
/// resolved, in the engine's read order, the sector's stored flat
/// heights per surface in 16.16, and each vertex's height per surface
/// from the pass.
#[derive(Clone, Copy)]
struct Triangle<'map> {
    /// The three vertices, in the engine's read order.
    vertices: [&'map Vertex; 3],
    /// The sector's stored floor height in 16.16.
    floor: i64,
    /// The sector's stored ceiling height in 16.16.
    ceiling: i64,
    /// Each vertex's floor height, `None` where it carries none.
    floor_heights: [Option<i64>; 3],
    /// Each vertex's ceiling height, `None` where it carries none.
    ceiling_heights: [Option<i64>; 3],
}

/// The engine's slope-things step over `map`, writing every plane it
/// changes into `planes`: the point-line, set-slope and Vavoom things
/// in thing order, then the vertex heights for all sectors, then the
/// copy-plane things in thing order - the engine's order, later steps
/// overwriting earlier ones. Nothing fails: a thing outside every
/// sector, a line with a dangling reference and a plane that cannot be
/// built all leave the planes they touched alone.
#[inline]
pub(super) fn run(map: &Map, planes: &mut [SectorPlanes]) {
    let pass = Pass {
        map,
        index: SectorIndex::new(map),
    };
    run_thing_slopes(&pass, planes);
    run_vertex_heights(&pass, planes);
    run_copy_things(&pass, planes);
}

/// The engine rule and surface a thing kind names, or `None` when the
/// kind is no slope thing: the even kinds slope floors, the odd ones
/// ceilings.
const fn slope_step(kind: i32) -> Option<(Surface, Step)> {
    let step = match kind {
        POINT_LINE_FLOOR | POINT_LINE_CEILING => Step::PointLine,
        SET_SLOPE_FLOOR | SET_SLOPE_CEILING => Step::SetSlope,
        VAVOOM_FLOOR | VAVOOM_CEILING => Step::Vavoom,
        _ => return None,
    };
    let surface = match kind {
        POINT_LINE_FLOOR | SET_SLOPE_FLOOR | VAVOOM_FLOOR => Surface::Floor,
        _ => Surface::Ceiling,
    };
    Some((surface, step))
}

/// Step one: the point-line, set-slope and Vavoom things, in thing
/// order, each working from the sector that holds its x/y. A thing
/// outside every sector slopes nothing.
fn run_thing_slopes(pass: &Pass<'_>, planes: &mut [SectorPlanes]) {
    for slope_thing in &pass.map.things {
        let Some((surface, step)) = slope_step(slope_thing.kind) else {
            continue;
        };
        let Some(sector) = pass
            .index
            .point_in_sector(i64::from(slope_thing.x), i64::from(slope_thing.y))
        else {
            continue;
        };
        let request = Request {
            slope_thing,
            sector,
            surface,
        };
        match step {
            Step::PointLine => point_line_thing(pass, planes, request),
            Step::SetSlope => set_slope_thing(planes, request),
            Step::Vavoom => vavoom_thing(pass, planes, request),
        }
    }
}

/// The 9500/9501 point-line thing: `args[0]` is a line id
/// ([`Linedef::tag`] or any number in its `moreids`). Every line
/// carrying that id slopes the sector on the thing's side of it - the
/// front sector when the thing sits on the line's left, the back one
/// otherwise - through the line's two vertices at that sector's
/// current plane height and through the thing's point at its absolute
/// height. A line with no sector on the thing's side, or whose three
/// points are collinear (the thing lying on the line), leaves its
/// plane alone.
fn point_line_thing(pass: &Pass<'_>, planes: &mut [SectorPlanes], request: Request<'_>) {
    let Some(current) = current_plane(planes, request.sector, request.surface) else {
        return;
    };
    let point = slope_point(&current, request.slope_thing);
    let [line_id, ..] = request.slope_thing.args;
    for line in &pass.map.linedefs {
        if !carries_line_id(line, line_id) {
            continue;
        }
        let Some(target) = line_side(pass.map, line, point) else {
            continue;
        };
        let Some(target_plane) = current_plane(planes, target, request.surface) else {
            continue;
        };
        let Some(((x1, y1), (x2, y2))) = pass.map.line_endpoints(line) else {
            continue;
        };
        let points = [
            (
                i64::from(x1),
                i64::from(y1),
                target_plane.z16_at(i64::from(x1), i64::from(y1)),
            ),
            (
                i64::from(x2),
                i64::from(y2),
                target_plane.z16_at(i64::from(x2), i64::from(y2)),
            ),
            (point.x, point.y, point.z16),
        ];
        if let Ok(plane) = Plane::from_points_16(&points) {
            put_plane(planes, target, request.surface, plane);
        }
    }
}

/// The 9502/9503 set-slope thing: the plane of the thing's own sector
/// goes through the thing's point, its normal
/// `(cos(t) * cos(a), cos(t) * sin(a), sin(t))` from the thing's angle
/// `a` in degrees and its `args[0]` tilt `t` - 90 is flat, `t <= 0`
/// reads as 1 and `t >= 180` as 179, and the ceiling adds 180 degrees
/// to `t`.
fn set_slope_thing(planes: &mut [SectorPlanes], request: Request<'_>) {
    let Some(current) = current_plane(planes, request.sector, request.surface) else {
        return;
    };
    let point = slope_point(&current, request.slope_thing);
    let normal = slope_normal(request.slope_thing, request.surface);
    let points = slope_points(point, normal);
    if let Ok(plane) = Plane::from_points_16(&points) {
        put_plane(planes, request.sector, request.surface, plane);
    }
}

/// The 1500/1501 Vavoom thing: the thing's `z` is the absolute height
/// here. In the thing's own sector, the first line whose `args[0]`
/// equals the thing's TID anchors the plane: it passes through that
/// line's two vertices at the sector's stored flat height and through
/// the thing's point at its raw `z`. The engine stops at that first
/// line whatever it built; no such line leaves the plane alone.
fn vavoom_thing(pass: &Pass<'_>, planes: &mut [SectorPlanes], request: Request<'_>) {
    let Some(sector_row) = pass.map.sectors.get(request.sector) else {
        return;
    };
    let flat =
        i64::from(request.surface.flat_height(sector_row)).saturating_mul(i64::from(FRACUNIT));
    for &(line_index, _is_front) in pass.index.boundary(request.sector) {
        let Some(line) = pass.map.linedefs.get(line_index) else {
            continue;
        };
        let [arg0, ..] = line.args;
        if arg0 != request.slope_thing.tid {
            continue;
        }
        let Some(((x1, y1), (x2, y2))) = pass.map.line_endpoints(line) else {
            continue;
        };
        let points = [
            (i64::from(x1), i64::from(y1), flat),
            (i64::from(x2), i64::from(y2), flat),
            (
                i64::from(request.slope_thing.x),
                i64::from(request.slope_thing.y),
                i64::from(request.slope_thing.z).saturating_mul(i64::from(FRACUNIT)),
            ),
        ];
        if let Ok(plane) = Plane::from_points_16(&points) {
            put_plane(planes, request.sector, request.surface, plane);
        }
        return;
    }
}

/// Step two: the vertex heights, for all sectors. The 1504 and 1505
/// things and the `zfloor`/`zceiling` fields (which win over the
/// things) give each vertex a height per surface; only sectors with
/// exactly three lines take part, each surface whose three vertices
/// carry no height is left alone, and the plane passes through the
/// three points.
fn run_vertex_heights(pass: &Pass<'_>, planes: &mut [SectorPlanes]) {
    let heights = vertex_heights(pass.map);
    for sector in 0..pass.map.sectors.len() {
        let Some(triangle) = triangle_vertices(pass.map, &pass.index, sector, &heights) else {
            continue;
        };
        slope_triangle(planes, sector, &triangle);
    }
}

/// Writes the triangle's floor and ceiling planes: each surface whose
/// three vertices carry no height is left alone, a vertex without a
/// height reads the sector's stored flat height, and a plane that
/// cannot be built - collinear points - leaves the sector's plane
/// alone.
fn slope_triangle(planes: &mut [SectorPlanes], sector: usize, triangle: &Triangle<'_>) {
    for surface in [Surface::Floor, Surface::Ceiling] {
        let Some(points) = triangle_points(triangle, surface) else {
            continue;
        };
        if let Ok(plane) = Plane::from_points_16(&points) {
            put_plane(planes, sector, surface, plane);
        }
    }
}

/// Every vertex's heights for the pass: the 1504 and 1505 things in
/// thing order, then the `UDMF` vertex fields, which overwrite the
/// things'.
fn vertex_heights(map: &Map) -> Vec<VertexHeights> {
    let mut heights: Vec<VertexHeights> = vec![VertexHeights::default(); map.vertices.len()];
    mark_thing_heights(map, &mut heights);
    mark_field_heights(map, &mut heights);
    heights
}

/// The 1504 and 1505 things' heights: a thing standing exactly on a
/// vertex gives that vertex the surface's height - its raw `z` in
/// 16.16 - and a later thing overwrites an earlier one.
fn mark_thing_heights(map: &Map, heights: &mut [VertexHeights]) {
    for slope_thing in &map.things {
        let Some(is_floor) = vertex_height_surface(slope_thing.kind) else {
            continue;
        };
        let height = i64::from(slope_thing.z).saturating_mul(i64::from(FRACUNIT));
        let at = (slope_thing.x, slope_thing.y);
        for (vertex_index, _) in map
            .vertices
            .iter()
            .enumerate()
            .filter(|&(_, vertex)| (vertex.x, vertex.y) == at)
        {
            set_vertex_height(heights, vertex_index, is_floor, height);
        }
    }
}

/// The surface a vertex-height thing kind gives, or `None` for any
/// other kind: 1504 floors, 1505 ceilings.
const fn vertex_height_surface(kind: i32) -> Option<bool> {
    match kind {
        VERTEX_FLOOR_Z => Some(true),
        VERTEX_CEILING_Z => Some(false),
        _ => None,
    }
}

/// Sets vertex `vertex_index`'s floor or ceiling height to `height`,
/// skipping a vertex the slice does not hold.
fn set_vertex_height(
    heights: &mut [VertexHeights],
    vertex_index: usize,
    is_floor: bool,
    height: i64,
) {
    let Some(row) = heights.get_mut(vertex_index) else {
        return;
    };
    if is_floor {
        row.floor = Some(height);
    } else {
        row.ceiling = Some(height);
    }
}

/// The `UDMF` vertex fields' heights: `zfloor` and `zceiling` on each
/// vertex, overwriting whatever a thing left there.
fn mark_field_heights(map: &Map, heights: &mut [VertexHeights]) {
    for (vertex_index, vertex) in map.vertices.iter().enumerate() {
        let Some(row) = heights.get_mut(vertex_index) else {
            continue;
        };
        row.floor = vertex_field_height(vertex, VERTEX_FLOOR_FIELD).or(row.floor);
        row.ceiling = vertex_field_height(vertex, VERTEX_CEILING_FIELD).or(row.ceiling);
    }
}

/// One `UDMF` vertex field's height in 16.16: the decimal text of
/// `vertex.extra[key]` read at the equation's 10^9 scale and turned
/// into 16.16. `None` when the field is absent or its text is no
/// number - the pass never fails on bad vertex text.
fn vertex_field_height(vertex: &Vertex, key: &str) -> Option<i64> {
    let text = vertex.extra.get(key)?;
    let scaled = equation::parse_scaled(text, key).ok()?;
    let z16 = div_round(scaled.checked_mul(i128::from(FRACUNIT))?, equation::SCALE)?;
    i64::try_from(z16).ok()
}

/// The triangle of `sector` with its vertices and heights resolved, or
/// `None` when the sector does not hold exactly three lines or a
/// reference dangles. The engine reads the first two vertices off the
/// sector's first line and the third off its second line's end that
/// the first line does not carry. The triangle borrows its vertices
/// from `map`.
fn triangle_vertices<'map>(
    map: &'map Map,
    index: &SectorIndex,
    sector: usize,
    heights: &[VertexHeights],
) -> Option<Triangle<'map>> {
    let boundary = index.boundary(sector);
    if boundary.len() != 3 {
        return None;
    }
    let sector_row = map.sectors.get(sector)?;
    let first = map.linedefs.get(boundary.first()?.0)?;
    let second = map.linedefs.get(boundary.get(1)?.0)?;
    let (i1, i2) = (first.v1, first.v2);
    let i3 = if second.v1 == i1 || second.v1 == i2 {
        second.v2
    } else {
        second.v1
    };
    let [v1, v2, v3] = [
        map.vertices.get(i1)?,
        map.vertices.get(i2)?,
        map.vertices.get(i3)?,
    ];
    let height_at =
        |vertex_index: usize, surface: Surface| height_of_vertex(heights, vertex_index, surface);
    Some(Triangle {
        vertices: [v1, v2, v3],
        floor: flat_height(sector_row, Surface::Floor),
        ceiling: flat_height(sector_row, Surface::Ceiling),
        floor_heights: [
            height_at(i1, Surface::Floor),
            height_at(i2, Surface::Floor),
            height_at(i3, Surface::Floor),
        ],
        ceiling_heights: [
            height_at(i1, Surface::Ceiling),
            height_at(i2, Surface::Ceiling),
            height_at(i3, Surface::Ceiling),
        ],
    })
}

/// The surface's three points over the triangle's vertices: each
/// vertex's height where it carries one, the sector's stored flat
/// height where it does not, or `None` when no vertex of the surface
/// carries a height - the engine leaves that surface alone.
fn triangle_points(triangle: &Triangle<'_>, surface: Surface) -> Option<Points16> {
    let (flat, found) = match surface {
        Surface::Floor => (triangle.floor, triangle.floor_heights),
        Surface::Ceiling => (triangle.ceiling, triangle.ceiling_heights),
    };
    let [h1, h2, h3] = found;
    if h1.is_none() && h2.is_none() && h3.is_none() {
        return None;
    }
    let [v1, v2, v3] = triangle.vertices;
    Some([
        (i64::from(v1.x), i64::from(v1.y), h1.unwrap_or(flat)),
        (i64::from(v2.x), i64::from(v2.y), h2.unwrap_or(flat)),
        (i64::from(v3.x), i64::from(v3.y), h3.unwrap_or(flat)),
    ])
}

/// The height `heights` carries for `vertex_index` on `surface`.
fn height_of_vertex(
    heights: &[VertexHeights],
    vertex_index: usize,
    surface: Surface,
) -> Option<i64> {
    let row = heights.get(vertex_index)?;
    match surface {
        Surface::Floor => row.floor,
        Surface::Ceiling => row.ceiling,
    }
}

/// The sector's stored flat height for `surface` in 16.16.
fn flat_height(sector: &Sector, surface: Surface) -> i64 {
    i64::from(surface.flat_height(sector)).saturating_mul(i64::from(FRACUNIT))
}

/// Step three: the copy-plane things 9510 and 9511, in thing order.
/// `args[0]` is a sector tag; the first sector carrying it
/// ([`has_tag`]) hands its current plane - after the vertex heights -
/// to the thing's sector, equation and all. A thing outside every
/// sector or a tag no sector carries is skipped.
fn run_copy_things(pass: &Pass<'_>, planes: &mut [SectorPlanes]) {
    for slope_thing in &pass.map.things {
        let surface = match slope_thing.kind {
            COPY_FLOOR_PLANE => Surface::Floor,
            COPY_CEILING_PLANE => Surface::Ceiling,
            _ => continue,
        };
        let Some(sector) = pass
            .index
            .point_in_sector(i64::from(slope_thing.x), i64::from(slope_thing.y))
        else {
            continue;
        };
        let [tag, ..] = slope_thing.args;
        let Some(source) = pass
            .map
            .sectors
            .iter()
            .position(|candidate| has_tag(candidate, tag))
        else {
            continue;
        };
        let Some(plane) = current_plane(planes, source, surface) else {
            continue;
        };
        put_plane(planes, sector, surface, plane);
    }
}

/// Whether `line` carries the line `id`: its modelled [`Linedef::tag`]
/// or any number in its `moreids` text field, read the way
/// [`has_tag`] reads a sector's tags.
fn carries_line_id(line: &Linedef, id: i32) -> bool {
    line.tag == id
        || line
            .extra
            .get(MORE_IDS)
            .is_some_and(|text| lists_number(text, id))
}

/// Whether the `moreids` `text` holds the number `id`: the enclosing
/// quotes come off, the rest splits on whitespace and every token that
/// parses as an `i32` is compared; a token that is no number is
/// skipped.
fn lists_number(text: &str, id: i32) -> bool {
    text.trim_matches('"')
        .split_whitespace()
        .filter_map(|token| token.parse::<i32>().ok())
        .any(|found| found == id)
}

/// The sector of `line` on `point`'s side: the front sector when
/// `dx * (p.y - v1.y) - dy * (p.x - v1.x)` is zero or negative - the
/// engine's `P_PointOnLineSidePrecise` rule, which answers front for
/// everything not strictly on the line's back - and the back one
/// otherwise; `None` when that side holds no sector or the line's
/// vertices dangle.
fn line_side(map: &Map, line: &Linedef, point: SlopePoint) -> Option<usize> {
    let ((x1, y1), (x2, y2)) = map.line_endpoints(line)?;
    let delta_x = i64::from(x2).saturating_sub(i64::from(x1));
    let delta_y = i64::from(y2).saturating_sub(i64::from(y1));
    let across = i128::from(delta_x)
        .saturating_mul(i128::from(point.y).saturating_sub(i128::from(y1)))
        .saturating_sub(
            i128::from(delta_y).saturating_mul(i128::from(point.x).saturating_sub(i128::from(x1))),
        );
    if across <= 0_i128 {
        map.side_sector(line.front)
    } else {
        map.side_sector(line.back)
    }
}

/// The set-slope normal in 16.16: `(cos(t) * cos(a), cos(t) * sin(a),
/// sin(t))` from the thing's angle `a` in degrees and its tilt `t` =
/// `args[0]`, clamped as the engine clamps it - at or below zero `t`
/// reads as one degree, at or past 180 as 179 - with 180 degrees added
/// for the ceiling.
fn slope_normal(slope_thing: &Thing, surface: Surface) -> Normal {
    let [requested, ..] = slope_thing.args;
    let tilt = if requested >= 180_i32 {
        179_i32
    } else if requested <= 0_i32 {
        1_i32
    } else {
        requested
    };
    let degrees = match surface {
        Surface::Floor => tilt,
        Surface::Ceiling => tilt.saturating_add(180_i32),
    };
    let z_angle = Angle::from_degrees(i64::from(degrees));
    let xy_angle = Angle::from_degrees(i64::from(slope_thing.angle));
    let cosine = z_angle.cos();
    Normal {
        x: cosine.saturating_mul(xy_angle.cos()),
        y: cosine.saturating_mul(xy_angle.sin()),
        z: z_angle.sin(),
    }
}

/// The three points defining the set-slope plane: the thing's point
/// and two further points offset along vectors perpendicular to the
/// normal - `(nz, 0, -nx * FRACUNIT)` and `(0, nz, -ny * FRACUNIT)` -
/// which the plane through them carries exactly. The tilt clamp keeps
/// `nz` away from zero, so the three points are never collinear.
fn slope_points(point: SlopePoint, normal: Normal) -> Points16 {
    let shift = i64::from(FRACUNIT);
    [
        (point.x, point.y, point.z16),
        (
            point.x.saturating_add(i64::from(normal.z.0)),
            point.y,
            point
                .z16
                .saturating_sub(i64::from(normal.x.0).saturating_mul(shift)),
        ),
        (
            point.x,
            point.y.saturating_add(i64::from(normal.z.0)),
            point
                .z16
                .saturating_sub(i64::from(normal.y.0).saturating_mul(shift)),
        ),
    ]
}

/// The thing's sloping point in its own sector's plane: its x/y and
/// its absolute height in 16.16 - its `z` added to the current plane
/// of its own sector at its x/y, saturating at the range edges.
fn slope_point(plane: &Plane, slope_thing: &Thing) -> SlopePoint {
    SlopePoint {
        x: i64::from(slope_thing.x),
        y: i64::from(slope_thing.y),
        z16: plane
            .z16_at(i64::from(slope_thing.x), i64::from(slope_thing.y))
            .saturating_add(i64::from(slope_thing.z).saturating_mul(i64::from(FRACUNIT))),
    }
}

/// The current plane of `sector`'s `surface` as resolved so far, or
/// `None` when the slice holds no such sector.
fn current_plane(planes: &[SectorPlanes], sector: usize, surface: Surface) -> Option<Plane> {
    let resolved = planes.get(sector)?;
    Some(match surface {
        Surface::Floor => resolved.floor,
        Surface::Ceiling => resolved.ceiling,
    })
}

/// Writes `plane` into the `target` sector's `surface` slot, skipping
/// a sector the slice does not hold.
fn put_plane(planes: &mut [SectorPlanes], target: usize, surface: Surface, plane: Plane) {
    let Some(slot) = planes.get_mut(target) else {
        return;
    };
    match surface {
        Surface::Floor => slot.floor = plane,
        Surface::Ceiling => slot.ceiling = plane,
    }
}
