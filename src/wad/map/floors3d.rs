//! The `UZDoom` 3D-floor core: the pure reader that resolves the
//! `Sector_Set3DFloor` linedef special (160, `Hexen` family maps only)
//! into the slabs landing in the map's sectors.
//!
//! `UZDoom` puts a floor above a floor - a bridge, a platform, water -
//! with a special 160 line whose front sector is the slab's control:
//! its ceiling is the top of the slab and its floor the bottom, its
//! ceiling and floor flats dress the slab's two faces and its light
//! level is the slab's. The line's arguments name the target sectors
//! by tag - `args[0]` plus `256 * args[4]` as the tag's high byte, or
//! `args[0]` alone in the legacy form `args[1] & 8`, where `args[4]`
//! is a line id instead - the slab's style (`args[1] & 3`: `0` the
//! solid, opaque `Vavoom` style with the control sector inverted - its
//! floor is the top and its ceiling the bottom - `1` solid, `2`
//! swimmable, `3` non-solid), its rendering flags (`args[2]`, whose
//! bits `16` and `32` turn the side into the target's upper or lower
//! texture), its alpha (`args[3]`, clamped to `0..=255`) and its side
//! texture: the special line's front sidedef middle texture by default.
//!
//! [`slabs`] answers one list per sector - the slabs landing in it,
//! highest top first and ties by line index - and [`control_sectors`]
//! the sectors controlling any slab. [`openings`] sweeps one sector's
//! solid slabs into the vertical gaps a player can occupy: the slabs
//! clamp to the sector, overlapping ones merge and empty gaps drop.
//! [`is_solid`] answers whether a slab blocks. Nothing here fails: a
//! line whose control side dangles is skipped, and a `Doom` family map
//! holds no slabs at all. The heights read are the sectors' flat
//! heights; a sloped control sector is out of scope.

#[cfg(test)]
mod tests;

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use super::flags::FlagFamily;
use super::model::{Linedef, Map, Sector, Sidedef};
use super::tags::has_tag;

/// The `Sector_Set3DFloor` linedef special: a line whose front sector
/// controls a slab that lands in the tagged target sectors. The builder
/// ([`crate::wad::map::features::floor3d`]) writes this special; the
/// reader below is the one place its number lives.
pub const SET_3D_FLOOR: i32 = 160;
/// The `args[1]` legacy bit: `args[4]` is a line id instead of the
/// target tag's high byte, and the target tag is `args[0]` alone.
const LEGACY_LINE_ID: i32 = 8;
/// The mask of the slab style inside `args[1]`.
const STYLE_MASK: i32 = 3;
/// The `args[1]` style `0`: the `Vavoom` style - solid and opaque, and
/// the control sector inverted: its floor is the top and its ceiling
/// the bottom.
const STYLE_VAVOOM: i32 = 0;
/// The `args[1]` style `2`: a swimmable slab.
const STYLE_SWIMMABLE: i32 = 2;
/// The `args[1]` style `3`: a non-solid slab.
const STYLE_NON_SOLID: i32 = 3;
/// The `args[2]` bit `16`: the slab's side uses the target sector's
/// upper texture.
const SIDE_UPPER_TEXTURE: i32 = 16;
/// The `args[2]` bit `32`: the slab's side uses the target sector's
/// lower texture.
const SIDE_LOWER_TEXTURE: i32 = 32;
/// The multiplier turning `args[4]` into the target tag's high byte.
const HIGH_BYTE_SCALE: i32 = 256;
/// The smallest alpha a slab can carry: `0` draws nothing.
const ALPHA_MIN: i32 = 0;
/// The largest alpha a slab can carry: `255` is opaque.
const ALPHA_MAX: i32 = 255;

/// How a slab blocks: what the player and monsters meet at its volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlabKind {
    /// A solid slab: it blocks movement, sight and shots.
    Solid,
    /// A swimmable slab: the player swims through it.
    Swimmable,
    /// A non-solid slab: nothing is blocked by it.
    NonSolid,
}

/// Where a slab's side texture comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SideTexture {
    /// The special line's front sidedef middle texture, as written.
    Named(String),
    /// The target sector's upper texture (`args[2]` bit `16`).
    TargetUpper,
    /// The target sector's lower texture (`args[2]` bit `32`).
    TargetLower,
}

/// One 3D slab landing in a target sector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slab {
    /// The control sector's index: the line's front sector that shapes
    /// the slab.
    pub control_sector: usize,
    /// The `Sector_Set3DFloor` line's index in [`Map::linedefs`].
    pub line: usize,
    /// The slab's top height: the control sector's ceiling, or its
    /// floor for the inverted `Vavoom` style.
    pub top: i32,
    /// The slab's bottom height: the control sector's floor, or its
    /// ceiling for the inverted `Vavoom` style.
    pub bottom: i32,
    /// The flat dressing the slab's top face.
    pub top_flat: String,
    /// The flat dressing the slab's bottom face.
    pub bottom_flat: String,
    /// Where the slab's side texture comes from.
    pub side: SideTexture,
    /// How the slab blocks.
    pub kind: SlabKind,
    /// The raw `args[2]` rendering flags.
    pub flags: i32,
    /// The slab's alpha in `0..=255`: `255` opaque, `0` draws nothing.
    pub alpha: i32,
    /// The control sector's light level.
    pub light: i32,
}

/// The slabs landing in every sector of `map`, one list per sector in
/// sector order, each highest top first and ties by line index.
///
/// Every `Sector_Set3DFloor` (special 160) line of a `Hexen` family
/// map places one slab per sector carrying its target tag; a `Doom`
/// family map holds no slabs. A line whose control side dangles is
/// skipped.
#[must_use]
#[inline]
pub fn slabs(map: &Map) -> Vec<Vec<Slab>> {
    let mut per_sector: Vec<Vec<Slab>> = alloc::vec![Vec::new(); map.sectors.len()];
    if matches!(map.flag_family(), FlagFamily::Hexen) {
        gather_slabs(map, &mut per_sector);
    }
    for list in &mut per_sector {
        list.sort_by(|left, right| {
            right
                .top
                .cmp(&left.top)
                .then_with(|| left.line.cmp(&right.line))
        });
    }
    per_sector
}

/// The indices of the sectors controlling a slab: the front sector of
/// every `Sector_Set3DFloor` line whose control side resolves. Empty
/// for a `Doom` family map.
#[must_use]
#[inline]
pub fn control_sectors(map: &Map) -> BTreeSet<usize> {
    let mut controls = BTreeSet::new();
    if !matches!(map.flag_family(), FlagFamily::Hexen) {
        return controls;
    }
    for line in &map.linedefs {
        if line.special != SET_3D_FLOOR {
            continue;
        }
        if let Some(control) = map.side_sector(line.front) {
            controls.insert(control);
        }
    }
    controls
}

/// Whether `slab` blocks: only [`SlabKind::Solid`] does; swimmable and
/// non-solid slabs let the player through.
#[must_use]
#[inline]
pub const fn is_solid(slab: &Slab) -> bool {
    matches!(slab.kind, SlabKind::Solid)
}

/// The open vertical gaps `slabs` leave in the `floor..ceiling` room,
/// bottom to top.
///
/// Every solid slab clamps to the room, the clamped spans are swept
/// bottom to top and the room the sweep leaves between and around them
/// answers as `(bottom, top)` pairs. Empty gaps drop, overlapping slabs
/// merge, a slab outside the room clamps away, and a swimmable or
/// non-solid slab blocks nothing.
#[must_use]
#[inline]
pub fn openings(floor: i32, ceiling: i32, slabs: &[Slab]) -> Vec<(i32, i32)> {
    let mut spans = Vec::new();
    for slab in slabs {
        if !is_solid(slab) {
            continue;
        }
        let bottom = slab.bottom.max(floor);
        let top = slab.top.min(ceiling);
        if bottom < top {
            spans.push((bottom, top));
        }
    }
    spans.sort_unstable();
    let mut gaps = Vec::new();
    let mut cursor = floor;
    for (bottom, top) in spans {
        if cursor < bottom {
            gaps.push((cursor, bottom));
        }
        cursor = cursor.max(top);
    }
    if cursor < ceiling {
        gaps.push((cursor, ceiling));
    }
    gaps
}

/// One slab per target sector of every special line, pushed into the
/// per-sector lists.
fn gather_slabs(map: &Map, per_sector: &mut [Vec<Slab>]) {
    for (line_index, line) in map.linedefs.iter().enumerate() {
        if line.special == SET_3D_FLOOR {
            place_slab(map, per_sector, line, line_index);
        }
    }
}

/// The slabs one special line places: one per sector carrying the
/// line's target tag. A dangling control side places nothing.
fn place_slab(map: &Map, per_sector: &mut [Vec<Slab>], line: &Linedef, line_index: usize) {
    let Some(control) = control_side(map, line) else {
        return;
    };
    let slab = build_slab(line, line_index, control);
    let tag = target_tag(line);
    for (sector_index, sector) in map.sectors.iter().enumerate() {
        if !has_tag(sector, tag) {
            continue;
        }
        if let Some(list) = per_sector.get_mut(sector_index) {
            list.push(slab.clone());
        }
    }
}

/// One special line's control side: the control sector's index and row
/// together with the line's front sidedef whose middle texture dresses
/// the slab's side. `None` when the line has no front side or either
/// reference dangles.
fn control_side<'map>(
    map: &'map Map,
    line: &Linedef,
) -> Option<(usize, &'map Sector, &'map Sidedef)> {
    let side = map.sidedefs.get(line.front?)?;
    let control = map.sectors.get(side.sector)?;
    Some((side.sector, control, side))
}

/// The tag the special line targets: `args[0]` plus `256 * args[4]`
/// as the tag's high byte, or `args[0]` alone in the legacy form
/// (`args[1] & 8`), where `args[4]` is a line id instead.
const fn target_tag(line: &Linedef) -> i32 {
    let [tag, style_word, .., high_byte] = line.args;
    if style_word & LEGACY_LINE_ID != 0 {
        tag
    } else {
        tag.saturating_add(high_byte.saturating_mul(HIGH_BYTE_SCALE))
    }
}

/// Assembles one slab from the special line and its control side.
fn build_slab(line: &Linedef, line_index: usize, control: (usize, &Sector, &Sidedef)) -> Slab {
    let (control_index, control_sector, front_side) = control;
    let [_, style_word, misc_word, alpha_word, ..] = line.args;
    let style = style_word & STYLE_MASK;
    let vavoom = style == STYLE_VAVOOM;
    let (top, bottom, top_flat, bottom_flat) = if vavoom {
        (
            control_sector.floor_height,
            control_sector.ceiling_height,
            control_sector.floor_flat.clone(),
            control_sector.ceiling_flat.clone(),
        )
    } else {
        (
            control_sector.ceiling_height,
            control_sector.floor_height,
            control_sector.ceiling_flat.clone(),
            control_sector.floor_flat.clone(),
        )
    };
    Slab {
        control_sector: control_index,
        line: line_index,
        top,
        bottom,
        top_flat,
        bottom_flat,
        side: side_texture(misc_word, front_side),
        kind: slab_kind(style),
        flags: misc_word,
        alpha: slab_alpha(style, alpha_word),
        light: control_sector.light,
    }
}

/// The slab's blocking kind from the style word: the `Vavoom` style
/// (`0`) and style `1` are solid, `2` swimmable, `3` non-solid; a
/// style word the mask cannot produce also reads as solid.
const fn slab_kind(style: i32) -> SlabKind {
    match style {
        STYLE_SWIMMABLE => SlabKind::Swimmable,
        STYLE_NON_SOLID => SlabKind::NonSolid,
        _ => SlabKind::Solid,
    }
}

/// The slab's alpha: the `Vavoom` style is opaque, every other style
/// takes `args[3]` clamped to `0..=255`.
fn slab_alpha(style: i32, alpha_word: i32) -> i32 {
    if style == STYLE_VAVOOM {
        ALPHA_MAX
    } else {
        alpha_word.clamp(ALPHA_MIN, ALPHA_MAX)
    }
}

/// The slab's side texture: the `args[2]` upper or lower bit turns it
/// into the target sector's upper or lower texture (the upper bit
/// wins when both are set), else the front sidedef's middle texture
/// as written.
fn side_texture(misc_word: i32, front_side: &Sidedef) -> SideTexture {
    if misc_word & SIDE_UPPER_TEXTURE != 0 {
        SideTexture::TargetUpper
    } else if misc_word & SIDE_LOWER_TEXTURE != 0 {
        SideTexture::TargetLower
    } else {
        SideTexture::Named(front_side.middle.clone())
    }
}
