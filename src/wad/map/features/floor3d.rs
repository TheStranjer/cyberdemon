//! The `UZDoom` 3D-floor builder: the pure core behind `add_3d_floor`.
//!
//! `UZDoom` puts a floor above a floor - a bridge, a platform, water -
//! with the `Sector_Set3DFloor` special ([`SET_3D_FLOOR`], 160) on a
//! line of a separate control sector drawn outside the map: its ceiling
//! is the slab's top, its floor the bottom, its two flats dress the
//! slab's faces and its light level is the slab's. The line's arguments
//! name the target sectors by tag, and the room's own lines and things
//! are never touched.
//!
//! [`build_floor3d`] does the whole job as one map edit: it settles the
//! one tag the targets share (reusing it when every target already
//! carries the same one no other sector holds, minting a fresh
//! [`next_free_tag`] otherwise - stamped into `tag` when it is free and
//! into the `moreids` text when it is not), draws the control square
//! into the first free cell of the column `CONTROL_MARGIN` right of the
//! map's right edge through [`apply_overlay`] (`Paint::Sector`,
//! `Outside::Solid`), dresses the square's first line with the special
//! and its arguments, and verifies through [`floors3d::slabs`] that
//! every target gained exactly one slab at the requested heights. The
//! warnings it gathers - a headroom gap under
//! [`PLAYER_HEIGHT`](crate::wad::map::consts::PLAYER_HEIGHT), an overlap
//! with an existing solid slab, a sloped target - ride along in
//! [`Floor3DBuild::warnings`].
//!
//! Like the rest of [`crate::wad`] this is pure model arithmetic and
//! table lookup: no sessions, no archives, no `MCP`.

#[cfg(test)]
mod tests;

use alloc::collections::BTreeMap;
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use crate::error::CyberError;
use crate::geom::Pt;
use crate::named::Named;
use crate::wad::map::consts::PLAYER_HEIGHT;
use crate::wad::map::features::doors::next_free_tag;
use crate::wad::map::floors3d;
use crate::wad::map::floors3d::SET_3D_FLOOR;
use crate::wad::map::floors3d::Slab;
use crate::wad::map::geometry::SectorIndex;
use crate::wad::map::model::Map;
use crate::wad::map::model::Sector;
use crate::wad::map::overlay::Outside;
use crate::wad::map::overlay::OverlayRequest;
use crate::wad::map::overlay::Paint;
use crate::wad::map::overlay::WallTextures;
use crate::wad::map::overlay::apply_overlay;
use crate::wad::map::planes::Surface;
use crate::wad::map::planes::sector_plane;
use crate::wad::map::tags::MORE_IDS;
use crate::wad::map::tags::has_tag;

/// The side of a control sector's square, in map units.
pub const CONTROL_SIZE: i32 = 32;
/// The pitch of the cells climbing a control column, in map units.
pub const CONTROL_STEP: i32 = 64;
/// The highest `y` a control cell starts at: a column whose next cell
/// would pass it starts another one [`CONTROL_STEP`] to the right.
pub const CONTROL_COLUMN_LIMIT: i32 = 32_000;
/// The clear gap between the map's right edge and the first control
/// column, in map units.
pub const CONTROL_MARGIN: i32 = 128;
/// The round-up step of the first column's left edge, in map units.
pub const COLUMN_ROUND: i32 = 64;
/// The walk's iteration cap: a cell walk that outlasts it means the
/// occupied boxes cover every cell of every column, which no real map
/// holds - the refusal keeps the walk finite whatever it is handed.
const CELL_WALK_CAP: usize = 600;
/// The `args[1]` bit `draw_inside` adds to the style word.
pub const DRAW_INSIDE_BIT: i32 = 4;
/// The default alpha of a solid or non-solid slab: fully opaque.
pub const ALPHA_OPAQUE: i32 = 255;
/// The default alpha of water: see-through enough to read as liquid.
pub const ALPHA_WATER: i32 = 128;

/// How a slab blocks and draws: the `kind` parameter of `add_3d_floor`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FloorKind {
    /// A solid slab: a bridge, a platform, a floor above a floor.
    #[default]
    Solid,
    /// Swimmable water: the player swims through it.
    Water,
    /// A non-solid layer: nothing is blocked by it.
    NonSolid,
}

impl Named for FloorKind {
    /// Every kind, in report order.
    const ALL: &'static [Self] = &[Self::Solid, Self::Water, Self::NonSolid];

    /// The canonical lowercase wire name of this kind.
    #[inline]
    fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Water => "water",
            Self::NonSolid => "nonsolid",
        }
    }
}

impl FloorKind {
    /// The `args[1]` style word the kind writes: `1` solid, `2`
    /// swimmable, `3` non-solid (the `Sector_Set3DFloor` table).
    #[must_use]
    #[inline]
    pub const fn style_word(self) -> i32 {
        match self {
            Self::Solid => 1_i32,
            Self::Water => 2_i32,
            Self::NonSolid => 3_i32,
        }
    }

    /// The kind's default alpha: water reads as liquid at
    /// [`ALPHA_WATER`], every other kind is [`ALPHA_OPAQUE`].
    #[must_use]
    #[inline]
    pub const fn default_alpha(self) -> i32 {
        match self {
            Self::Water => ALPHA_WATER,
            Self::Solid | Self::NonSolid => ALPHA_OPAQUE,
        }
    }

    /// The kind's default `draw_inside`: water draws its inside too,
    /// every other kind does not.
    #[must_use]
    #[inline]
    pub const fn default_draw_inside(self) -> bool {
        matches!(self, Self::Water)
    }
}

/// One `args[2]` rendering bit the `flags` parameter names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloorFlag {
    /// Bit `1`: no shadow below the slab.
    NoShadow,
    /// Bit `4`: the slab fogs the view through it.
    Fog,
    /// Bit `8`: the slab is thin (zero thickness).
    Thin,
    /// Bit `64`: the slab blends additively.
    Additive,
    /// Bit `512`: walls fade where the slab meets them.
    FadeWalls,
    /// Bit `2048`: the slab deals no damage.
    NoDamage,
}

impl Named for FloorFlag {
    /// Every flag, in report order.
    const ALL: &'static [Self] = &[
        Self::NoShadow,
        Self::Fog,
        Self::Thin,
        Self::Additive,
        Self::FadeWalls,
        Self::NoDamage,
    ];

    /// The canonical lowercase wire name of this flag.
    #[inline]
    fn name(self) -> &'static str {
        match self {
            Self::NoShadow => "no_shadow",
            Self::Fog => "fog",
            Self::Thin => "thin",
            Self::Additive => "additive",
            Self::FadeWalls => "fade_walls",
            Self::NoDamage => "no_damage",
        }
    }
}

impl FloorFlag {
    /// The bit the flag sets in the `args[2]` word.
    #[must_use]
    #[inline]
    pub const fn bit(self) -> i32 {
        match self {
            Self::NoShadow => 1_i32,
            Self::Fog => 4_i32,
            Self::Thin => 8_i32,
            Self::Additive => 64_i32,
            Self::FadeWalls => 512_i32,
            Self::NoDamage => 2048_i32,
        }
    }
}

/// The `args[2]` word `flags` sets: every named bit on.
#[must_use]
#[inline]
pub const fn flag_word(flags: &[FloorFlag]) -> i32 {
    let mut word = 0_i32;
    let mut index = 0_usize;
    while index < flags.len() {
        if let Some(flag) = flags.get(index) {
            word |= flag.bit();
        }
        index = index.saturating_add(1);
    }
    word
}

/// Everything one `add_3d_floor` call resolved, as the tool layer hands
/// it to [`build_floor3d`]. Every row borrows from the call's own
/// resolved values, so the struct stays small on the stack.
#[derive(Clone, Copy, Debug)]
pub struct Floor3DSpec<'spec> {
    /// The target sectors, ascending, every index inside the map.
    pub sectors: &'spec [usize],
    /// The slab's bottom height, in whole map units.
    pub bottom: i32,
    /// The slab's top height, in whole map units.
    pub top: i32,
    /// How the slab blocks and draws.
    pub kind: FloorKind,
    /// The slab's top face flat (the control sector's ceiling).
    pub top_flat: &'spec str,
    /// The slab's bottom face flat (the control sector's floor).
    pub bottom_flat: &'spec str,
    /// The slab's side texture (the special line's front middle).
    pub side: &'spec str,
    /// The slab's alpha, `0..=255`.
    pub alpha: i32,
    /// The control sector's light level, `0..=255`.
    pub light: i32,
    /// The `args[2]` rendering word ([`flag_word`]).
    pub flags: i32,
    /// Whether the slab's inside is drawn (`args[1]` bit
    /// [`DRAW_INSIDE_BIT`]).
    pub draw_inside: bool,
}

/// What one [`build_floor3d`] call did.
#[derive(Clone, Debug)]
pub struct Floor3DBuild {
    /// Index in [`Map::sectors`] of the drawn control sector.
    pub control_sector: usize,
    /// Index in [`Map::linedefs`] of the special-160 line.
    pub control_line: usize,
    /// The one tag the targets share: reused or freshly minted.
    pub tag: i32,
    /// The target sectors, ascending.
    pub sectors: Vec<usize>,
    /// Per target sector, the open vertical gaps its slabs leave,
    /// bottom to top, as `(low, high)` pairs.
    pub openings: BTreeMap<usize, Vec<(i32, i32)>>,
    /// The warnings the call gathered, in sector order: headroom under
    /// the player height, an overlap with an existing solid slab, a
    /// sloped target, and whatever the paint remarked.
    pub warnings: Vec<String>,
}

/// Build one 3D floor as a pure map edit.
///
/// The steps, in order: the heights and the targets are checked (a
/// `top` that is not above `bottom` without the [`FloorFlag::Thin`]
/// flag is refused; so is a target that is itself a control sector or
/// that the slab does not touch); the warnings are gathered on the
/// original map; the shared tag is settled and stamped onto every
/// target; the control square is drawn into the first free cell of the
/// column `CONTROL_MARGIN` right of the map (its cells climb from the
/// map's min `y` in [`CONTROL_STEP`] steps, and a column whose next
/// cell would pass [`CONTROL_COLUMN_LIMIT`] starts another one
/// [`CONTROL_STEP`] to the right); the square's first line wears
/// [`SET_3D_FLOOR`] with `[tag, style, flags, alpha, 0]` - the full tag
/// in `args[0]`, which `UDMF` carries whole - and its front middle
/// texture; and the result is verified through [`floors3d::slabs`]:
/// every target must hold exactly one more slab at the requested
/// heights.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] for a `top` that is not above
/// `bottom` without the thin flag, a map with no vertices or a sector
/// index the map does not hold; [`CyberError::Conflict`] for a target
/// that is itself a control sector or that the slab does not touch;
/// [`apply_overlay`]'s errors for a paint the arrangement refuses;
/// [`CyberError::Internal`] when a paint reports no sector, the square
/// fronts no line or the slabs did not land as built. Every refusal
/// leaves `map` untouched (the caller's edit step rolls the whole edit
/// back).
#[inline]
pub fn build_floor3d(map: &mut Map, spec: &Floor3DSpec<'_>) -> Result<Floor3DBuild, CyberError> {
    check_heights(spec)?;
    let controls = floors3d::control_sectors(map);
    check_targets(map, spec, &controls)?;
    let warnings = gather_warnings(map, spec);
    let tag = resolve_tag(map, spec.sectors);
    stamp_tags(map, spec.sectors, tag);
    let before = slab_counts(map, spec.sectors);
    let bounds = map.bounds().ok_or_else(|| {
        CyberError::InvalidArgument(
            "the map holds no vertices, so no control column can be placed outside \
             it; draw the rooms first (create_sector_from_loop, build_map_from_plan)",
        )
    })?;
    let (control_sector, notes) = draw_control(map, spec, bounds)?;
    let control_line = dress_special_line(map, control_sector, spec, tag)?;
    verify_slabs(map, &before, spec, control_sector)?;
    Ok(Floor3DBuild {
        control_sector,
        control_line,
        tag,
        sectors: spec.sectors.to_vec(),
        openings: gather_openings(map, spec.sectors),
        warnings: warnings_with_notes(warnings, notes),
    })
}

/// Refuses a `top` that is not above `bottom` unless the slab is thin:
/// a zero-thickness layer ([`FloorFlag::Thin`]) may sit at one height.
fn check_heights(spec: &Floor3DSpec<'_>) -> Result<(), CyberError> {
    let thin = spec.flags & FloorFlag::Thin.bit() != 0;
    if !thin && spec.top <= spec.bottom {
        return Err(CyberError::InvalidArgument(format!(
            "top {} is not above bottom {}: a slab needs thickness, or pass the \
             thin flag for a zero-thickness layer",
            spec.top, spec.bottom
        )));
    }
    Ok(())
}

/// Refuses a target the map does not hold, a target that is itself a
/// control sector (a slab cannot land in the sector shaping another
/// slab) and a slab that does not touch the target's `floor..ceiling`
/// range at all.
fn check_targets(
    map: &Map,
    spec: &Floor3DSpec<'_>,
    controls: &BTreeSet<usize>,
) -> Result<(), CyberError> {
    for &index in spec.sectors {
        let Some(sector) = map.sectors.get(index) else {
            return Err(CyberError::InvalidArgument(format!(
                "sector {index} is outside the map's {} sectors: list_maps and \
                 get_map_summary show the sectors a call can target",
                map.sectors.len()
            )));
        };
        if controls.contains(&index) {
            return Err(CyberError::Conflict(format!(
                "sector {index} is itself a 3D-floor control sector: a slab cannot \
                 land in the sector that shapes another slab"
            )));
        }
        if spec.bottom >= sector.ceiling_height || spec.top <= sector.floor_height {
            return Err(CyberError::Conflict(format!(
                "the slab {}..{} does not touch sector {index}'s {}..{} range: move \
                 the slab into the room or change its heights (the sector's floor is \
                 {} and its ceiling {})",
                spec.bottom,
                spec.top,
                sector.floor_height,
                sector.ceiling_height,
                sector.floor_height,
                sector.ceiling_height
            )));
        }
    }
    Ok(())
}

/// The one tag the targets share: the tag every target already carries
/// when it is the same non-zero number no other sector holds (else
/// those sectors would get the slab too), else a fresh
/// [`next_free_tag`].
fn resolve_tag(map: &Map, sectors: &[usize]) -> i32 {
    shared_tag(map, sectors).unwrap_or_else(|| next_free_tag(map))
}

/// The tag every target carries and no other sector holds, when there
/// is one: the targets' common non-zero [`Sector::tag`], checked
/// against every sector through [`has_tag`] (a `moreids` holder counts
/// as a holder).
fn shared_tag(map: &Map, sectors: &[usize]) -> Option<i32> {
    let first = map.sectors.get(*sectors.first()?)?;
    let tag = first.tag;
    if tag == 0 {
        return None;
    }
    let all_share = sectors.iter().all(|&index| {
        map.sectors
            .get(index)
            .is_some_and(|sector| sector.tag == tag)
    });
    if !all_share {
        return None;
    }
    let held_elsewhere = map
        .sectors
        .iter()
        .enumerate()
        .any(|(index, sector)| !sectors.contains(&index) && has_tag(sector, tag));
    (!held_elsewhere).then_some(tag)
}

/// Gives `tag` to every target: into [`Sector::tag`] when it is free,
/// else appended to the sector's `moreids` text (quoted, space
/// separated, in `extra`) unless it already lists it.
fn stamp_tags(map: &mut Map, sectors: &[usize], tag: i32) {
    for &index in sectors {
        let Some(sector) = map.sectors.get_mut(index) else {
            continue;
        };
        if sector.tag == 0 {
            sector.tag = tag;
        } else if !has_tag(sector, tag) {
            append_moreids(sector, tag);
        }
    }
}

/// Appends `tag` to one sector's `moreids` text, rewriting the field
/// quoted and space separated whatever shape it held before.
fn append_moreids(sector: &mut Sector, tag: i32) {
    let existing = sector
        .extra
        .get(MORE_IDS)
        .map_or("", String::as_str)
        .trim_matches('"');
    let mut ids: Vec<String> = existing
        .split_whitespace()
        .map(ToString::to_owned)
        .collect();
    ids.push(tag.to_string());
    sector
        .extra
        .insert(MORE_IDS.to_owned(), format!("\"{}\"", ids.join(" ")));
}

/// The slab counts every target holds before the draw, as the
/// `before` reading `verify_slabs` compares the result against.
fn slab_counts(map: &Map, sectors: &[usize]) -> BTreeMap<usize, usize> {
    let per_sector = floors3d::slabs(map);
    sectors
        .iter()
        .filter_map(|&index| per_sector.get(index).map(|list| (index, list.len())))
        .collect()
}

/// The open vertical gaps every target's slabs leave after the build,
/// bottom to top, read through [`floors3d::openings`].
fn gather_openings(map: &Map, sectors: &[usize]) -> BTreeMap<usize, Vec<(i32, i32)>> {
    let per_sector = floors3d::slabs(map);
    sectors
        .iter()
        .filter_map(|&index| {
            let sector = map.sectors.get(index)?;
            let list = per_sector.get(index)?;
            Some((
                index,
                floors3d::openings(sector.floor_height, sector.ceiling_height, list),
            ))
        })
        .collect()
}

/// The warnings the original map earns: per target sector, the sloped
/// surfaces, the two headroom gaps and the overlaps with existing
/// solid slabs, in sector order.
fn gather_warnings(map: &Map, spec: &Floor3DSpec<'_>) -> Vec<String> {
    let before = floors3d::slabs(map);
    let mut warnings = Vec::new();
    for &index in spec.sectors {
        let Some(sector) = map.sectors.get(index) else {
            continue;
        };
        let existing = before.get(index).map_or(&[], Vec::as_slice);
        warnings.extend(warnings_for_sector(index, sector, spec, existing));
    }
    warnings
}

/// One target sector's warnings: a sloped floor or ceiling, a headroom
/// gap under [`PLAYER_HEIGHT`] below the slab or above it, and every
/// existing solid slab the new one overlaps.
fn warnings_for_sector(
    index: usize,
    sector: &Sector,
    spec: &Floor3DSpec<'_>,
    existing: &[Slab],
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (surface, what) in [(Surface::Floor, "floor"), (Surface::Ceiling, "ceiling")] {
        if !sector_plane(sector, surface).is_flat() {
            warnings.push(format!(
                "sector {index}: the {what} is sloped; the flat slab meets the \
                 slope at its edges and the engine reads the control sector flat"
            ));
        }
    }
    let floor_gap = spec.bottom.saturating_sub(sector.floor_height);
    if floor_gap < PLAYER_HEIGHT {
        warnings.push(format!(
            "sector {index}: only {floor_gap} units between the floor ({}) and the \
             slab bottom ({}), under the {PLAYER_HEIGHT}-unit player height",
            sector.floor_height, spec.bottom
        ));
    }
    let ceiling_gap = sector.ceiling_height.saturating_sub(spec.top);
    if ceiling_gap < PLAYER_HEIGHT {
        warnings.push(format!(
            "sector {index}: only {ceiling_gap} units between the slab top ({}) and \
             the ceiling ({}), under the {PLAYER_HEIGHT}-unit player height",
            spec.top, sector.ceiling_height
        ));
    }
    for slab in existing {
        if floors3d::is_solid(slab) && slab.bottom < spec.top && slab.top > spec.bottom {
            warnings.push(format!(
                "sector {index}: the slab {}..{} overlaps the existing solid slab \
                 {}..{} (control sector {})",
                spec.bottom, spec.top, slab.bottom, slab.top, slab.control_sector
            ));
        }
    }
    warnings
}

/// The paint's remarks appended to the gathered warnings: drawing the
/// control square outside the map normally remarks nothing, and a
/// remark that appears is a diagnosis worth carrying.
fn warnings_with_notes(mut warnings: Vec<String>, notes: Vec<String>) -> Vec<String> {
    warnings.extend(notes);
    warnings
}

/// Draws the control square into the first free cell of the column and
/// reports the new sector's index with the paint's remarks.
fn draw_control(
    map: &mut Map,
    spec: &Floor3DSpec<'_>,
    bounds: (i32, i32, i32, i32),
) -> Result<(usize, Vec<String>), CyberError> {
    let (_min_x, min_y, max_x, _max_y) = bounds;
    let occupied = occupied_boxes(map);
    let (column, row) = free_cell(max_x, min_y, &occupied)?;
    let record = Sector {
        floor_height: spec.bottom,
        ceiling_height: spec.top,
        floor_flat: spec.bottom_flat.to_owned(),
        ceiling_flat: spec.top_flat.to_owned(),
        light: spec.light,
        ..Sector::default()
    };
    let request = OverlayRequest {
        polygon: square(column, row),
        paint: Paint::Sector(record),
        keep_interior: false,
        textures: WallTextures {
            wall: spec.side.to_owned(),
            upper: spec.side.to_owned(),
            lower: spec.side.to_owned(),
        },
        outside: Outside::Solid,
    };
    let drawn = apply_overlay(map, &request)?;
    let sector = drawn.sector.ok_or_else(|| {
        CyberError::Internal("the control sector paint reported no sector (server bug)".to_owned())
    })?;
    Ok((sector, drawn.notes))
}

/// The bounding boxes of the map's existing control sectors: the cells
/// the column walk must keep clear.
fn occupied_boxes(map: &Map) -> Vec<(i32, i32, i32, i32)> {
    let index = SectorIndex::new(map);
    floors3d::control_sectors(map)
        .iter()
        .filter_map(|&sector| index.bbox(sector))
        .collect()
}

/// The lower-left corner `(x, y)` of the first free control cell: the
/// column starts [`CONTROL_MARGIN`] right of `max_x` rounded up to a
/// multiple of [`COLUMN_ROUND`], the cells climb from `min_y` in
/// [`CONTROL_STEP`] steps taking the first one no occupied box touches,
/// and a column whose next cell would pass [`CONTROL_COLUMN_LIMIT`]
/// starts another one [`CONTROL_STEP`] to the right.
///
/// # Errors
///
/// [`CyberError::Internal`] when the walk outlasts the `CELL_WALK_CAP`
/// iterations: the occupied boxes would have to cover every cell of
/// every column, which no real map holds.
fn free_cell(
    max_x: i32,
    min_y: i32,
    occupied: &[(i32, i32, i32, i32)],
) -> Result<(i64, i32), CyberError> {
    let mut column = round_up_column(max_x.saturating_add(CONTROL_MARGIN));
    let mut row = min_y;
    let mut steps = 0_usize;
    loop {
        steps = steps.saturating_add(1);
        if steps > CELL_WALK_CAP {
            return Err(CyberError::Internal(
                "no free control cell found: the map's control sectors cover every \
                 cell of every column (server bug or a corrupted map)"
                    .to_owned(),
            ));
        }
        if row > CONTROL_COLUMN_LIMIT {
            column = column.saturating_add(i64::from(CONTROL_STEP));
            row = min_y;
            continue;
        }
        if !cell_taken(column, row, occupied) {
            return Ok((column, row));
        }
        row = row.saturating_add(CONTROL_STEP);
    }
}

/// `value` rounded up to the next multiple of [`COLUMN_ROUND`], as the
/// wide coordinate the column walk carries.
fn round_up_column(value: i32) -> i64 {
    let wide = i64::from(value);
    let step = i64::from(COLUMN_ROUND);
    let floored = wide.div_euclid(step).saturating_mul(step);
    if floored < wide {
        floored.saturating_add(step)
    } else {
        floored
    }
}

/// Whether the [`CONTROL_SIZE`] square at `(column, row)` touches any
/// occupied bounding box.
fn cell_taken(column: i64, row: i32, occupied: &[(i32, i32, i32, i32)]) -> bool {
    let side = i64::from(CONTROL_SIZE);
    let (cell_x, cell_y) = (column, i64::from(row));
    let (cell_x_end, cell_y_end) = (cell_x.saturating_add(side), cell_y.saturating_add(side));
    occupied.iter().any(|&(min_x, min_y, max_x, max_y)| {
        cell_x <= i64::from(max_x)
            && cell_x_end >= i64::from(min_x)
            && cell_y <= i64::from(max_y)
            && cell_y_end >= i64::from(min_y)
    })
}

/// The control square's corners: a [`CONTROL_SIZE`] side,
/// counterclockwise from the lower-left `(column, row)`.
fn square(column: i64, row: i32) -> Vec<Pt> {
    let side = i64::from(CONTROL_SIZE);
    let bottom = i64::from(row);
    vec![
        (column, bottom),
        (column.saturating_add(side), bottom),
        (column.saturating_add(side), bottom.saturating_add(side)),
        (column, bottom.saturating_add(side)),
    ]
}

/// Dresses the control sector's first line - the first linedef whose
/// front side opens into it - with [`SET_3D_FLOOR`], the five arguments
/// `[tag, style, flags, alpha, 0]` (the full tag in `args[0]`, which
/// `UDMF` carries whole, so `args[4]` stays the zero high byte) and the
/// side texture as the front middle, and reports the line's index.
fn dress_special_line(
    map: &mut Map,
    control: usize,
    spec: &Floor3DSpec<'_>,
    tag: i32,
) -> Result<usize, CyberError> {
    let line = map
        .linedefs
        .iter()
        .position(|def| map.side_sector(def.front) == Some(control))
        .ok_or_else(|| {
            CyberError::Internal(format!(
                "the control sector {control} fronts no linedef after the paint \
                 (server bug)"
            ))
        })?;
    let Some(def) = map.linedefs.get_mut(line) else {
        return Err(CyberError::Internal(format!(
            "linedef {line} vanished while dressing the control line (server bug)"
        )));
    };
    def.special = SET_3D_FLOOR;
    let style = spec
        .kind
        .style_word()
        .saturating_add(DRAW_INSIDE_BIT.saturating_mul(i32::from(spec.draw_inside)));
    def.args = [tag, style, spec.flags, spec.alpha, 0_i32];
    let front = def.front.ok_or_else(|| {
        CyberError::Internal(format!(
            "the control line {line} carries no front side (server bug)"
        ))
    })?;
    let Some(side) = map.sidedefs.get_mut(front) else {
        return Err(CyberError::Internal(format!(
            "the control line's front sidedef {front} dangles (server bug)"
        )));
    };
    side.middle = spec.side.to_owned();
    Ok(line)
}

/// Verifies the build landed: every target holds exactly one more slab
/// than before, and one of its slabs is the drawn control's at the
/// requested heights.
///
/// # Errors
///
/// [`CyberError::Internal`] when a target's slab count did not grow by
/// one or the drawn slab is not among its slabs: the special line did
/// not take, which no client input can cause.
fn verify_slabs(
    map: &Map,
    before: &BTreeMap<usize, usize>,
    spec: &Floor3DSpec<'_>,
    control: usize,
) -> Result<(), CyberError> {
    let per_sector = floors3d::slabs(map);
    for &index in spec.sectors {
        let Some(list) = per_sector.get(index) else {
            return Err(CyberError::Internal(format!(
                "sector {index} vanished while verifying the slab (server bug)"
            )));
        };
        let grew = before.get(&index).is_some_and(|count| {
            count
                .checked_add(1)
                .is_some_and(|wanted| list.len() == wanted)
        });
        let landed = list.iter().any(|slab| {
            slab.control_sector == control && slab.top == spec.top && slab.bottom == spec.bottom
        });
        if !grew || !landed {
            return Err(CyberError::Internal(format!(
                "the slab {}..{} did not land in sector {index} as built (server bug)",
                spec.bottom, spec.top
            )));
        }
    }
    Ok(())
}
