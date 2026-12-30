//! The engine's per-sector plane resolution: [`resolve_planes`] folds a
//! map into the effective floor and ceiling planes of every sector, the
//! way `UZDoom` computes them at map load.
//!
//! Only the `Hexen` flag family's maps read the two line specials; a
//! `Doom` family map keeps its stored planes. The pass never fails: a
//! line whose side, sector or vertex reference dangles is skipped. The
//! engine's order, later steps overwriting earlier ones:
//!
//! 1. every sector's stored plane - the flat height, or the `UDMF`
//!    equation ([`sector_plane`]);
//! 2. every `Plane_Align` (special 181) line, in index order: the floor
//!    value is `args[0] & 3` and the ceiling value `args[1] & 3`, or
//!    when that is zero `(args[0] >> 2) & 3`; value `1` slopes the
//!    front sector's plane to meet the back sector's stored height at
//!    the line, value `2` slopes the back sector's to meet the front
//!    one. The plane passes through the line's two vertices at the
//!    reference sector's stored height and through the vertex of the
//!    target sector's lines furthest from the line - the largest
//!    `|(v.y - y) * dx - (v.x - x) * dy|` offset, the first one on a
//!    tie - at the target's own stored height;
//! 3. the slope things - a later ticket, the empty `slope_things`;
//! 4. every `Plane_Copy` (special 118) line, in index order: each
//!    nonzero tag argument names the first sector carrying that tag
//!    ([`has_tag`]), whose current plane is the source; on a two-sided
//!    line `args[4]` then turns the copies across the line - `& 3`:
//!    `1` front floor to back, `2` back floor to front; `& 12`: `4`
//!    front ceiling to back, `8` back ceiling to front.
//!
//! The sector-tag lookup the copy step reads ([`has_tag`]) lives in
//! [`crate::wad::map::tags`].

use alloc::vec::Vec;

use super::{Plane, Surface, sector_plane};
use crate::wad::map::flags::FlagFamily;
use crate::wad::map::model::{Linedef, Map};
use crate::wad::map::tags::has_tag;

/// The `Plane_Align` linedef special: a two-sided line sloping one of
/// its sectors' planes to meet the other's stored height.
const PLANE_ALIGN: i32 = 181;
/// The `Plane_Copy` linedef special: a line copying tagged sectors'
/// planes across itself.
const PLANE_COPY: i32 = 118;
/// The two-bit mask of one `Plane_Align` surface's align value inside
/// `args[0]` (the floor) and `args[1]` (the ceiling).
const ALIGN_VALUE_BITS: i32 = 3;
/// The shift of the packed ceiling align value inside `args[0]`, read
/// when `args[1]` carries none.
const ALIGN_PACK_SHIFT: u32 = 2;
/// The align value `1`: the line's front sector's plane meets the back
/// sector's stored height at the line.
const ALIGN_FRONT: i32 = 1;
/// The align value `2`: the line's back sector's plane meets the front
/// sector's stored height at the line.
const ALIGN_BACK: i32 = 2;
/// The mask of `Plane_Copy`'s `args[4]` floor direction bits.
const COPY_FLOOR_BITS: i32 = 3;
/// The mask of `Plane_Copy`'s `args[4]` ceiling direction bits.
const COPY_CEILING_BITS: i32 = 12;
/// The `args[4]` floor direction `1`: the front floor plane copies to
/// the back sector.
const COPY_FRONT_TO_BACK: i32 = 1;
/// The `args[4]` floor direction `2`: the back floor plane copies to
/// the front sector.
const COPY_BACK_TO_FRONT: i32 = 2;
/// The `args[4]` ceiling direction `4`: the front ceiling plane copies
/// to the back sector.
const COPY_CEILING_FRONT_TO_BACK: i32 = 4;
/// The `args[4]` ceiling direction `8`: the back ceiling plane copies
/// to the front sector.
const COPY_CEILING_BACK_TO_FRONT: i32 = 8;

/// The effective floor and ceiling planes of one sector: what
/// [`resolve_planes`] answers for each sector of the map, in sector
/// order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectorPlanes {
    /// The sector's effective floor plane.
    pub floor: Plane,
    /// The sector's effective ceiling plane.
    pub ceiling: Plane,
}

/// The effective planes of every sector of `map`, in sector order.
///
/// Every sector starts at its stored plane ([`sector_plane`]: the flat
/// height, or the `UDMF` equation), then the `Hexen` family's
/// `Plane_Align` lines run in index order, then the slope-things step
/// (a later ticket, empty), then the `Plane_Copy` lines in index order,
/// each step overwriting the earlier ones. A `Doom` family map keeps
/// its stored planes. Nothing fails: a line with a dangling side,
/// sector or vertex reference is skipped, and an align line whose three
/// points turn out collinear leaves its plane alone.
#[must_use]
#[inline]
pub fn resolve_planes(map: &Map) -> Vec<SectorPlanes> {
    let mut planes: Vec<SectorPlanes> = map
        .sectors
        .iter()
        .map(|sector| SectorPlanes {
            floor: sector_plane(sector, Surface::Floor),
            ceiling: sector_plane(sector, Surface::Ceiling),
        })
        .collect();
    if matches!(map.flag_family(), FlagFamily::Hexen) {
        run_align_lines(map, &mut planes);
        slope_things(map, &mut planes);
        run_copy_lines(map, &mut planes);
    }
    planes
}

/// Every `Plane_Align` line of the map, in index order.
fn run_align_lines(map: &Map, planes: &mut [SectorPlanes]) {
    for line in &map.linedefs {
        if line.special == PLANE_ALIGN {
            align_line(map, planes, line);
        }
    }
}

/// Every `Plane_Copy` line of the map, in index order.
fn run_copy_lines(map: &Map, planes: &mut [SectorPlanes]) {
    for line in &map.linedefs {
        if line.special == PLANE_COPY {
            copy_line(map, planes, line);
        }
    }
}

/// The engine's slope-things step: the thing-driven slopes the engine
/// reads from the map's slope-carrying things land here, between the
/// `Plane_Align` lines and the `Plane_Copy` lines. A later ticket fills
/// this in; until then the step is empty and changes nothing.
const fn slope_things(_map: &Map, _planes: &mut [SectorPlanes]) {
    // A later ticket: the engine's slope things arrive after the align
    // lines and before the copy lines. Nothing to do yet.
}

/// One surface alignment of one `Plane_Align` line: the sector whose
/// plane is sloped, the reference sector whose stored height the plane
/// meets at the line and the surface being sloped.
#[derive(Clone, Copy)]
struct Slope {
    /// The sector whose plane is sloped: align value `1` names the
    /// line's front sector, `2` its back sector.
    target: usize,
    /// The reference sector, the line's other side: the plane meets it
    /// at the reference sector's stored height.
    reference: usize,
    /// The surface being sloped.
    surface: Surface,
}

/// One `Plane_Align` line: the floor and ceiling align values each
/// slope their sector's plane when the value is `1` or `2`. A
/// one-sided line (or one whose sides dangle) does nothing.
fn align_line(map: &Map, planes: &mut [SectorPlanes], line: &Linedef) {
    let (Some(front), Some(back)) = map.line_sectors(line) else {
        return;
    };
    let [arg0, arg1, ..] = line.args;
    let floor_align = arg0 & ALIGN_VALUE_BITS;
    let ceiling_packed = arg1 & ALIGN_VALUE_BITS;
    let ceiling_align = if ceiling_packed == 0_i32 {
        arg0.checked_shr(ALIGN_PACK_SHIFT).unwrap_or(0_i32) & ALIGN_VALUE_BITS
    } else {
        ceiling_packed
    };
    for (value, surface) in [
        (floor_align, Surface::Floor),
        (ceiling_align, Surface::Ceiling),
    ] {
        match value {
            ALIGN_FRONT => slope_sector(
                map,
                planes,
                Slope {
                    target: front,
                    reference: back,
                    surface,
                },
                line,
            ),
            ALIGN_BACK => slope_sector(
                map,
                planes,
                Slope {
                    target: back,
                    reference: front,
                    surface,
                },
                line,
            ),
            _ => {}
        }
    }
}

/// Slopes the target sector's plane to meet the reference sector's
/// stored height at the line: the plane passes through the line's two
/// vertices at the reference height and through the vertex of the
/// target sector's lines furthest from the line at the target's own
/// stored height. A dangling reference or a collinear triple leaves the
/// plane alone.
fn slope_sector(map: &Map, planes: &mut [SectorPlanes], slope: Slope, line: &Linedef) {
    let Slope {
        target,
        reference,
        surface,
    } = slope;
    let Some(((x1, y1), (x2, y2))) = map.line_endpoints(line) else {
        return;
    };
    let (Some(reference_sector), Some(target_sector)) =
        (map.sectors.get(reference), map.sectors.get(target))
    else {
        return;
    };
    let Some(slot) = planes.get_mut(target) else {
        return;
    };
    let reference_height = surface.flat_height(reference_sector);
    let target_height = surface.flat_height(target_sector);
    let Some((vertex_x, vertex_y)) = farthest_vertex(map, target, line) else {
        return;
    };
    let points = [
        (i64::from(x1), i64::from(y1), i64::from(reference_height)),
        (i64::from(x2), i64::from(y2), i64::from(reference_height)),
        (
            i64::from(vertex_x),
            i64::from(vertex_y),
            i64::from(target_height),
        ),
    ];
    if let Ok(plane) = Plane::from_points(&points) {
        match surface {
            Surface::Floor => slot.floor = plane,
            Surface::Ceiling => slot.ceiling = plane,
        }
    }
}

/// The vertex of the target sector's lines furthest from `line`: the
/// largest `|(v.y - y) * dx - (v.x - x) * dy|` offset over the sector's
/// lines in index order and `v1` before `v2`, the first one on a tie.
/// `None` when the line's endpoints dangle or the sector holds no line.
fn farthest_vertex(map: &Map, target: usize, line: &Linedef) -> Option<(i32, i32)> {
    let ((x1, y1), (x2, y2)) = map.line_endpoints(line)?;
    let candidates = map
        .linedefs
        .iter()
        .filter(|candidate| touches_sector(map, candidate, target))
        .flat_map(|candidate| {
            [candidate.v1, candidate.v2]
                .into_iter()
                .filter_map(move |index| map.vertices.get(index))
        });
    let mut best: Option<(u128, i32, i32)> = None;
    for vertex in candidates {
        let offset = perpendicular_offset(vertex.x, vertex.y, (x1, y1), (x2, y2));
        if best.is_none_or(|(found, _, _)| offset > found) {
            best = Some((offset, vertex.x, vertex.y));
        }
    }
    best.map(|(_, vertex_x, vertex_y)| (vertex_x, vertex_y))
}

/// Whether `line` bounds the target sector on either side.
fn touches_sector(map: &Map, line: &Linedef, target: usize) -> bool {
    let (front, back) = map.line_sectors(line);
    front == Some(target) || back == Some(target)
}

/// The offset `|(v.y - y) * dx - (v.x - x) * dy|` of the vertex
/// `(vx, vy)` from the line through `(from.x, from.y)` toward
/// `(to.x, to.y)`, computed in `i128` so no coordinate spread overflows
/// and answered as the non-negative `u128` it is. Ranking by this offset
/// ranks by distance to the line, the line's length being a constant
/// factor.
fn perpendicular_offset(vx: i32, vy: i32, from: (i32, i32), to: (i32, i32)) -> u128 {
    let delta_x = i128::from(i64::from(to.0).saturating_sub(i64::from(from.0)));
    let delta_y = i128::from(i64::from(to.1).saturating_sub(i64::from(from.1)));
    let across_y = i128::from(vy).saturating_sub(i128::from(from.1));
    let across_x = i128::from(vx).saturating_sub(i128::from(from.0));
    let first = across_y.saturating_mul(delta_x);
    let second = across_x.saturating_mul(delta_y);
    first.saturating_sub(second).unsigned_abs()
}

/// One `Plane_Copy` line: each nonzero tag argument names the first
/// sector carrying that tag and its current plane is the source; on a
/// two-sided line `args[4]` turns the copies across the line, otherwise
/// each side keeps the planes of its own tags. A side or sector that
/// dangles skips the line.
fn copy_line(map: &Map, planes: &mut [SectorPlanes], line: &Linedef) {
    let Some(front) = map.side_sector(line.front) else {
        return;
    };
    let two_sided = line.back.is_some();
    let back_side = map.side_sector(line.back);
    if two_sided && back_side.is_none() {
        return;
    }
    let [arg0, arg1, arg2, arg3, arg4] = line.args;
    let front_floor = source_plane(map, planes, arg0, Surface::Floor);
    let front_ceiling = source_plane(map, planes, arg1, Surface::Ceiling);
    let Some(back) = back_side else {
        put_plane(planes, front, Surface::Floor, front_floor);
        put_plane(planes, front, Surface::Ceiling, front_ceiling);
        return;
    };
    let back_floor = source_plane(map, planes, arg2, Surface::Floor);
    let back_ceiling = source_plane(map, planes, arg3, Surface::Ceiling);
    apply_copy(
        planes,
        &CopyPlan {
            front,
            back,
            direction: arg4,
            front_floor,
            front_ceiling,
            back_floor,
            back_ceiling,
        },
    );
}

/// A two-sided `Plane_Copy` line's copy request: the two sectors the
/// planes move between, the `args[4]` direction bits and the four
/// source planes the tag arguments named.
#[derive(Clone, Copy)]
struct CopyPlan {
    /// The line's front sector.
    front: usize,
    /// The line's back sector.
    back: usize,
    /// `args[4]`: the direction bits.
    direction: i32,
    /// The front floor source plane, from `args[0]`.
    front_floor: Option<Plane>,
    /// The front ceiling source plane, from `args[1]`.
    front_ceiling: Option<Plane>,
    /// The back floor source plane, from `args[2]`.
    back_floor: Option<Plane>,
    /// The back ceiling source plane, from `args[3]`.
    back_ceiling: Option<Plane>,
}

/// Writes the four copies a two-sided `Plane_Copy` line allows: each
/// direction bit turns its surface's planes across the line - the floor
/// bits `1` front to back and `2` back to front, the ceiling bits `4`
/// front to back and `8` back to front - and no bit leaves each side
/// keeping the planes of its own tags.
fn apply_copy(planes: &mut [SectorPlanes], copies: &CopyPlan) {
    let CopyPlan {
        front,
        back,
        direction,
        front_floor,
        front_ceiling,
        back_floor,
        back_ceiling,
    } = *copies;
    match direction & COPY_FLOOR_BITS {
        COPY_FRONT_TO_BACK => put_plane(planes, back, Surface::Floor, front_floor),
        COPY_BACK_TO_FRONT => put_plane(planes, front, Surface::Floor, back_floor),
        _ => {
            put_plane(planes, front, Surface::Floor, front_floor);
            put_plane(planes, back, Surface::Floor, back_floor);
        }
    }
    match direction & COPY_CEILING_BITS {
        COPY_CEILING_FRONT_TO_BACK => put_plane(planes, back, Surface::Ceiling, front_ceiling),
        COPY_CEILING_BACK_TO_FRONT => put_plane(planes, front, Surface::Ceiling, back_ceiling),
        _ => {
            put_plane(planes, front, Surface::Ceiling, front_ceiling);
            put_plane(planes, back, Surface::Ceiling, back_ceiling);
        }
    }
}

/// The current plane of the first sector carrying `tag` on `surface`:
/// the plane resolved so far, which a later `Plane_Copy` line reads as
/// its source. `None` when the tag is `0` (no source) or no sector
/// carries it.
fn source_plane(map: &Map, planes: &[SectorPlanes], tag: i32, surface: Surface) -> Option<Plane> {
    if tag == 0_i32 {
        return None;
    }
    let source = map.sectors.iter().position(|sector| has_tag(sector, tag))?;
    let resolved = planes.get(source)?;
    let plane = match surface {
        Surface::Floor => resolved.floor,
        Surface::Ceiling => resolved.ceiling,
    };
    Some(plane)
}

/// Copies `copied` into the target sector's `surface` slot when a plane
/// was found and the sector exists.
fn put_plane(planes: &mut [SectorPlanes], target: usize, surface: Surface, copied: Option<Plane>) {
    let (Some(plane), Some(slot)) = (copied, planes.get_mut(target)) else {
        return;
    };
    match surface {
        Surface::Floor => slot.floor = plane,
        Surface::Ceiling => slot.ceiling = plane,
    }
}
