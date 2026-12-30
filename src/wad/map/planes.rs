//! The `UZDoom` sloped surfaces: the one integer plane type every
//! slope-aware reader goes through, and the reading and writing of the
//! plane equations the UDMF sector fields carry.
//!
//! A [`Plane`] is the set of points where `a*x + b*y + c*z + d = 0`:
//! `x`, `y` and `z` are map units, `a`, `b`, `c` and `d` share any
//! common scale and `c` is never zero, so every `(x, y)` has exactly
//! one height on the plane - [`z16_at`](Plane::z16_at) and
//! [`z_at`](Plane::z_at) answer it. [`Plane::flat`] is the horizontal
//! plane at a height, [`Plane::is_flat`] says whether a plane is one,
//! and [`Plane::from_points`] derives the plane through three points
//! that are not collinear in x/y; [`Plane::from_points_16`] does the
//! same for points whose heights are already 16.16 fixed-point.
//!
//! The UDMF side keeps the equations as text in [`Sector::extra`]: the
//! floor uses `floorplane_a`, `floorplane_b`, `floorplane_c` and
//! `floorplane_d`, the ceiling the same four with `ceilingplane_`.
//! [`read_plane`] parses them the way the engine does - a plane counts
//! only when all four keys are present, the decimal text parses at the
//! 10^9 scale, `(a, b, c)` is divided by its length but `d` is used as
//! written - which is why an unnormalised equation reads back at the
//! engine's wrong height. [`write_plane`] avoids that trap: it always
//! emits a unit normal with the surface's sign (the floor's pointing
//! up, the ceiling's down), nine decimals and an always-present `.`.
//! [`clear_plane`] removes a surface's four keys and [`sector_plane`]
//! answers the sector's stored equation when it is valid, else its flat
//! height.
//!
//! The decimal text in and out lives in the private `equation` module;
//! the per-sector plane resolution - [`resolve_planes`] and its
//! [`SectorPlanes`] rows - lives in the private `resolve` module, the
//! slope-things step its third stage runs lives in the private `things`
//! module, and the unit tests are in `tests`.

mod equation;
mod resolve;
mod things;

#[cfg(test)]
mod tests;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;

use super::model::Sector;
use crate::error::CyberError;
use crate::fixed::{FRACUNIT, div_round, isqrt, narrow_i32, narrow_i64};

pub use resolve::{SectorPlanes, resolve_planes};

/// The `floorplane_a` key: the floor equation's x coefficient.
const FLOOR_A: &str = "floorplane_a";
/// The `floorplane_b` key: the floor equation's y coefficient.
const FLOOR_B: &str = "floorplane_b";
/// The `floorplane_c` key: the floor equation's z coefficient.
const FLOOR_C: &str = "floorplane_c";
/// The `floorplane_d` key: the floor equation's constant term.
const FLOOR_D: &str = "floorplane_d";
/// The `ceilingplane_a` key: the ceiling equation's x coefficient.
const CEILING_A: &str = "ceilingplane_a";
/// The `ceilingplane_b` key: the ceiling equation's y coefficient.
const CEILING_B: &str = "ceilingplane_b";
/// The `ceilingplane_c` key: the ceiling equation's z coefficient.
const CEILING_C: &str = "ceilingplane_c";
/// The `ceilingplane_d` key: the ceiling equation's constant term.
const CEILING_D: &str = "ceilingplane_d";

/// The refusal for three points whose x/y projections lie on one line:
/// the plane through them would be vertical and answer no height.
const COLLILINEAR: &str = "the three points are collinear in x/y (their x/y cross product is zero), so the plane through them is vertical and has no height over (x, y); give three points whose x/y projections are not on one line";

/// A plane in map space: the set of points where `a*x + b*y + c*z + d = 0`.
///
/// `x`, `y` and `z` are map units and `a`, `b`, `c` and `d` share any
/// common scale - multiplying all four by the same nonzero number
/// leaves the plane unchanged - and `c` is never zero, so the plane
/// always answers a height for every `(x, y)`. The fields are private:
/// build a plane with [`Plane::flat`] or [`Plane::from_points`], read
/// it with [`Plane::z16_at`] and [`Plane::z_at`], and move it to and
/// from UDMF text with [`read_plane`] and [`write_plane`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plane {
    /// The x coefficient.
    a: i64,
    /// The y coefficient.
    b: i64,
    /// The z coefficient; never zero.
    c: i64,
    /// The constant term, at the same scale as `a`, `b` and `c`.
    d: i128,
}

impl Plane {
    /// The flat (horizontal) plane at height `z`.
    #[must_use]
    #[inline]
    pub fn flat(z: i32) -> Self {
        Self {
            a: 0,
            b: 0,
            c: 1,
            d: i128::from(z).saturating_neg(),
        }
    }

    /// Whether the plane is flat: both `a` and `b` are zero.
    #[must_use]
    #[inline]
    pub const fn is_flat(&self) -> bool {
        self.a == 0 && self.b == 0
    }

    /// The height over `(x, y)` in 16.16 fixed point:
    /// `-(a*x + b*y + d) * 65536 / c`, computed in `i128`, rounded to
    /// nearest (halves away from zero) and saturated into `i64`.
    #[must_use]
    #[inline]
    pub fn z16_at(&self, x: i64, y: i64) -> i64 {
        let shifted = self.numerator_at(x, y).saturating_mul(i128::from(FRACUNIT));
        narrow_i64(divide_rounded(shifted, i128::from(self.c)))
    }

    /// The height over `(x, y)` in whole map units, rounded to nearest
    /// (halves away from zero) and saturated into `i32`.
    #[must_use]
    #[inline]
    pub fn z_at(&self, x: i64, y: i64) -> i32 {
        narrow_i32(divide_rounded(self.numerator_at(x, y), i128::from(self.c)))
    }

    /// The plane through the three `(x, y, z)` points, from their cross
    /// product: the normal is `(p2 - p1) x (p3 - p1)` and the constant
    /// term pins the plane to the first point.
    ///
    /// # Errors
    ///
    /// [`CyberError::InvalidArgument`] when the three points are
    /// collinear in x/y - the plane through them would be vertical and
    /// answer no height over `(x, y)`;
    /// [`CyberError::LimitExceeded`] when a cross-product term or a
    /// coefficient leaves its range, past any real map's spread.
    #[inline]
    pub fn from_points(points: &[(i64, i64, i64); 3]) -> Result<Self, CyberError> {
        let [(x1, y1, z1), (x2, y2, z2), (x3, y3, z3)] = *points;
        let (dx1, dy1, dz1) = (delta(x2, x1), delta(y2, y1), delta(z2, z1));
        let (dx2, dy2, dz2) = (delta(x3, x1), delta(y3, y1), delta(z3, z1));
        let c_wide = cross_term(dx1, dy2, dy1, dx2)?;
        if c_wide == 0 {
            return Err(CyberError::InvalidArgument(COLLILINEAR.to_owned()));
        }
        let a = coefficient(cross_term(dy1, dz2, dz1, dy2)?)?;
        let b = coefficient(cross_term(dz1, dx2, dx1, dz2)?)?;
        let c = coefficient(c_wide)?;
        let constant = i128::from(a)
            .saturating_mul(i128::from(x1))
            .saturating_add(i128::from(b).saturating_mul(i128::from(y1)))
            .saturating_add(i128::from(c).saturating_mul(i128::from(z1)));
        Ok(Self {
            a,
            b,
            c,
            d: constant.saturating_neg(),
        })
    }

    /// The plane through the three `(x, y, z)` points whose heights
    /// `z` are 16.16 fixed-point, `x` and `y` whole map units: the
    /// constructor for readers (the slope-things step reading the
    /// current planes) that already hold the heights at 16.16 and must
    /// not round them back to whole units first. The stored
    /// coefficients keep the whole-unit convention, so
    /// [`z16_at`](Plane::z16_at) answers the points' heights directly:
    /// the z coefficient carries the extra [`FRACUNIT`] scaling the
    /// 16.16 heights imply.
    ///
    /// # Errors
    ///
    /// As [`Plane::from_points`]: [`CyberError::InvalidArgument`] when
    /// the three points are collinear in x/y - the plane through them
    /// would be vertical and answer no height over `(x, y)` - and
    /// [`CyberError::LimitExceeded`] when a cross-product term or a
    /// coefficient leaves its range, past any real map's spread.
    #[inline]
    pub fn from_points_16(points: &[(i64, i64, i64); 3]) -> Result<Self, CyberError> {
        let [(x1, y1, z1), (x2, y2, z2), (x3, y3, z3)] = *points;
        let (dx1, dy1, dz1) = (delta(x2, x1), delta(y2, y1), delta(z2, z1));
        let (dx2, dy2, dz2) = (delta(x3, x1), delta(y3, y1), delta(z3, z1));
        let c_wide = cross_term(dx1, dy2, dy1, dx2)?;
        if c_wide == 0 {
            return Err(CyberError::InvalidArgument(COLLILINEAR.to_owned()));
        }
        let a = coefficient(cross_term(dy1, dz2, dz1, dy2)?)?;
        let b = coefficient(cross_term(dz1, dx2, dx1, dz2)?)?;
        let scaled = c_wide
            .checked_mul(i128::from(FRACUNIT))
            .ok_or_else(cross_overflow)?;
        let c = coefficient(scaled)?;
        let constant = i128::from(a)
            .saturating_mul(i128::from(x1))
            .saturating_add(i128::from(b).saturating_mul(i128::from(y1)))
            .saturating_add(c_wide.saturating_mul(i128::from(z1)));
        Ok(Self {
            a,
            b,
            c,
            d: constant.saturating_neg(),
        })
    }

    /// `-(a*x + b*y + d)` in `i128`, the height numerator over `(x, y)`,
    /// saturating at the range extremes.
    fn numerator_at(&self, x: i64, y: i64) -> i128 {
        let terms = i128::from(self.a)
            .saturating_mul(i128::from(x))
            .saturating_add(i128::from(self.b).saturating_mul(i128::from(y)))
            .saturating_add(self.d);
        terms.saturating_neg()
    }
}

/// Which sector surface a plane equation describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The sector's floor: the `floorplane_*` keys, its normal pointing
    /// up (`c > 0`).
    Floor,
    /// The sector's ceiling: the `ceilingplane_*` keys, its normal
    /// pointing down (`c < 0`).
    Ceiling,
}

impl Surface {
    /// The four UDMF keys carrying this surface's equation, in `a`, `b`,
    /// `c`, `d` order.
    const fn keys(self) -> [&'static str; 4] {
        match self {
            Self::Floor => [FLOOR_A, FLOOR_B, FLOOR_C, FLOOR_D],
            Self::Ceiling => [CEILING_A, CEILING_B, CEILING_C, CEILING_D],
        }
    }

    /// The `c` key, the one a zero value refuses on.
    const fn c_key(self) -> &'static str {
        match self {
            Self::Floor => FLOOR_C,
            Self::Ceiling => CEILING_C,
        }
    }

    /// The word naming this surface in messages.
    const fn word(self) -> &'static str {
        match self {
            Self::Floor => "floor",
            Self::Ceiling => "ceiling",
        }
    }

    /// The sector's flat height for this surface: `floor_height` for
    /// floors, `ceiling_height` for ceilings.
    const fn flat_height(self, sector: &Sector) -> i32 {
        match self {
            Self::Floor => sector.floor_height,
            Self::Ceiling => sector.ceiling_height,
        }
    }
}

/// Reads the surface's plane equation out of `extra`, mirroring the engine.
///
/// A plane counts only when all four keys are present (`None` otherwise -
/// the engine then ignores them and keeps the flat height), the decimal
/// text parses at the 10^9 scale, `(a, b, c)` is divided by its length
/// and `d` is kept as written. The last two are why an unnormalised
/// equation reads back at the engine's wrong height: `d` must already
/// belong to the unit normal.
///
/// # Errors
///
/// [`CyberError::Format`] naming the offending key when a present value
/// is not a decimal number, or when `c` is zero - an equation with no z
/// coefficient gives no height over `(x, y)`.
#[inline]
pub fn read_plane(
    extra: &BTreeMap<String, String>,
    surface: Surface,
) -> Result<Option<Plane>, CyberError> {
    let Some([sa, sb, sc, sd]) = read_scaled(extra, surface)? else {
        return Ok(None);
    };
    if sc == 0 {
        return Err(CyberError::Format(format!(
            "'{}' is 0: a plane equation with no z coefficient gives no height over (x, y); write a valid equation or remove the four {} keys",
            surface.c_key(),
            surface.word()
        )));
    }
    let length = normal_length(sa, sb, sc);
    Ok(Some(Plane {
        a: unit_component(sa, length),
        b: unit_component(sb, length),
        c: unit_component(sc, length),
        d: sd,
    }))
}

/// Writes the plane's equation into `extra` the way the engine reads it back.
///
/// A unit normal with the surface's sign - the floor's pointing up
/// (`c > 0`), the ceiling's down (`c < 0`) - and `d` scaled to belong to
/// that unit normal, each at nine decimal places with an always-present
/// `.`. A plane written here reads back at the same height; an
/// unnormalised equation would not, the engine keeping `d` as written.
#[inline]
pub fn write_plane(extra: &mut BTreeMap<String, String>, surface: Surface, plane: &Plane) {
    let (oa, ob, oc, od) = oriented(plane, surface);
    let length = normal_length(i128::from(oa), i128::from(ob), i128::from(oc));
    let [ka, kb, kc, kd] = surface.keys();
    extra.insert(
        (*ka).to_owned(),
        equation::format_scaled(i128::from(unit_component(i128::from(oa), length))),
    );
    extra.insert(
        (*kb).to_owned(),
        equation::format_scaled(i128::from(unit_component(i128::from(ob), length))),
    );
    extra.insert(
        (*kc).to_owned(),
        equation::format_scaled(i128::from(unit_component(i128::from(oc), length))),
    );
    extra.insert(
        (*kd).to_owned(),
        equation::format_scaled(d_term(od, length)),
    );
}

/// Removes the surface's four equation keys from `extra`, answering
/// whether any of them was present.
#[inline]
pub fn clear_plane(extra: &mut BTreeMap<String, String>, surface: Surface) -> bool {
    let mut removed = false;
    for key in surface.keys() {
        if extra.remove(key).is_some() {
            removed = true;
        }
    }
    removed
}

/// The plane the sector's surface actually has: its stored equation
/// when valid, else the flat plane at the sector's height.
///
/// A missing or unreadable equation is never an error here - the engine
/// keeps the flat height too.
#[must_use]
#[inline]
pub fn sector_plane(sector: &Sector, surface: Surface) -> Plane {
    let stored = read_plane(&sector.extra, surface).ok().flatten();
    stored.unwrap_or_else(|| Plane::flat(surface.flat_height(sector)))
}

/// The surface's four equation texts parsed at the 10^9 scale, or
/// `None` when any of the four keys is missing.
///
/// # Errors
///
/// [`CyberError::Format`] naming the offending key (see
/// [`equation::parse_scaled`](equation::parse_scaled)).
fn read_scaled(
    extra: &BTreeMap<String, String>,
    surface: Surface,
) -> Result<Option<[i128; 4]>, CyberError> {
    let [ka, kb, kc, kd] = surface.keys();
    let Some(ta) = extra.get(ka) else {
        return Ok(None);
    };
    let Some(tb) = extra.get(kb) else {
        return Ok(None);
    };
    let Some(tc) = extra.get(kc) else {
        return Ok(None);
    };
    let Some(td) = extra.get(kd) else {
        return Ok(None);
    };
    Ok(Some([
        equation::parse_scaled(ta, ka)?,
        equation::parse_scaled(tb, kb)?,
        equation::parse_scaled(tc, kc)?,
        equation::parse_scaled(td, kd)?,
    ]))
}

/// The plane's coefficients turned to the surface's normal direction:
/// floors keep `c > 0` and ceilings take `c < 0`, flipping all four
/// terms when the sign is wrong - the equation's zero set is unchanged
/// by the flip.
const fn oriented(plane: &Plane, surface: Surface) -> (i64, i64, i64, i128) {
    let flip = match surface {
        Surface::Floor => plane.c < 0,
        Surface::Ceiling => plane.c > 0,
    };
    if flip {
        (
            plane.a.saturating_neg(),
            plane.b.saturating_neg(),
            plane.c.saturating_neg(),
            plane.d.saturating_neg(),
        )
    } else {
        (plane.a, plane.b, plane.c, plane.d)
    }
}

/// One component of the unit normal at the 10^9 scale: `x` scaled by
/// [`equation::SCALE`](equation::SCALE) and divided by the length,
/// rounded to nearest. A unit normal's component is at most one, so the
/// result's magnitude is at most the scale and always fits `i64`.
fn unit_component(x: i128, length: u64) -> i64 {
    let scaled = x.saturating_mul(equation::SCALE);
    narrow_i64(divide_rounded(scaled, i128::from(length)))
}

/// The constant term at the unit normal's 10^9 scale: `d` scaled by
/// [`equation::SCALE`](equation::SCALE) and divided by the length,
/// rounded to nearest - the term belongs to the unit normal the way the
/// engine reads `d`.
fn d_term(d: i128, length: u64) -> i128 {
    let scaled = d.saturating_mul(equation::SCALE);
    divide_rounded(scaled, i128::from(length))
}

/// `numerator / denominator` rounded to nearest (halves away from
/// zero), saturated into the `i128` extremes when the quotient leaves
/// the range. The callers' denominators are plane lengths, never zero.
fn divide_rounded(numerator: i128, denominator: i128) -> i128 {
    match div_round(numerator, denominator) {
        Some(quotient) => quotient,
        None if (numerator >= 0_i128) == (denominator >= 0_i128) => i128::MAX,
        None => i128::MIN,
    }
}

/// The floor length of the `(a, b, c)` direction: [`isqrt`] when the
/// squared length fits `u64`, the wide Newton square root beyond it.
/// Never zero for a triple with a nonzero component; the callers only
/// ask it of triples whose `c` is nonzero.
fn normal_length(a: i128, b: i128, c: i128) -> u64 {
    let squared = square(a)
        .saturating_add(square(b))
        .saturating_add(square(c));
    match u64::try_from(squared) {
        Ok(magnitude) => isqrt(magnitude),
        Err(_too_wide) => wide_sqrt(squared),
    }
}

/// `x` squared, saturating at the `i128` extremes.
const fn square(x: i128) -> i128 {
    x.saturating_mul(x)
}

/// The floor square root of `n` beyond [`isqrt`]'s `u64` range: a Newton
/// iteration started at `n` itself, which stays above the root and
/// decreases until its next iterate is no smaller. The root of
/// `i128::MAX` fits `u64`, so the answer always does.
fn wide_sqrt(n: i128) -> u64 {
    if n < 1_i128 {
        return 0_u64;
    }
    let mut root = n;
    loop {
        let quotient = n.checked_div(root).unwrap_or(0_i128);
        let next = root
            .saturating_add(quotient)
            .checked_div(2_i128)
            .unwrap_or(root);
        if next >= root {
            return u64::try_from(root).unwrap_or(u64::MAX);
        }
        root = next;
    }
}

/// The `i128` difference `high - low` of two coordinates: widening both
/// to `i128` first makes the subtraction exact for every `i64` pair, so
/// the saturating form never actually saturates.
fn delta(high: i64, low: i64) -> i128 {
    i128::from(high).saturating_sub(i128::from(low))
}

/// One cross-product term `first * second - third * fourth` in `i128`.
///
/// # Errors
///
/// [`CyberError::LimitExceeded`] when a product or the difference
/// leaves the `i128` range - a coordinate spread past any real map.
fn cross_term(first: i128, second: i128, third: i128, fourth: i128) -> Result<i128, CyberError> {
    let left = first.checked_mul(second).ok_or_else(cross_overflow)?;
    let right = third.checked_mul(fourth).ok_or_else(cross_overflow)?;
    left.checked_sub(right).ok_or_else(cross_overflow)
}

/// The `LimitExceeded` an overflowing cross product answers with.
fn cross_overflow() -> CyberError {
    CyberError::LimitExceeded(
        "the plane through the points does not fit: their coordinate spread is past the i128 product range; use points within map-scale coordinates"
            .to_owned(),
    )
}

/// The `i64` coefficient a cross-product term narrows to.
///
/// # Errors
///
/// [`CyberError::LimitExceeded`] when the term leaves the `i64` range.
fn coefficient(wide: i128) -> Result<i64, CyberError> {
    i64::try_from(wide).map_err(|_out_of_range| cross_overflow())
}
