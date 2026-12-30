//! The sector-tag lookup.
//!
//! [`has_tag`] answers whether a sector carries a tag, the modelled
//! [`Sector::tag`] or any number in the `UDMF` `moreids` text field. The
//! plane resolution's copy step and the later tickets read tags through
//! this one function.

use super::model::Sector;

/// The `UDMF` sector field carrying the extra tag numbers. The model
/// keeps it as its written text in [`Sector::extra`]: a quoted,
/// space-separated list of numbers such as `"31 42"`. Writers that append
/// a number to a sector's tags (the 3D-floor builder) share this one key.
pub const MORE_IDS: &str = "moreids";

/// Whether `sector` carries `tag`: its modelled [`Sector::tag`], or any
/// number in the `moreids` text field of its `extra`. A `moreids` entry
/// that holds no number at all matches nothing.
#[must_use]
#[inline]
pub fn has_tag(sector: &Sector, tag: i32) -> bool {
    sector.tag == tag
        || sector
            .extra
            .get(MORE_IDS)
            .is_some_and(|text| lists_tag(text, tag))
}

/// Whether the `moreids` `text` holds the number `tag`: the enclosing
/// quotes come off, the rest splits on whitespace and every token that
/// parses as an `i32` is compared; a token that is no number is skipped.
fn lists_tag(text: &str, tag: i32) -> bool {
    text.trim_matches('"')
        .split_whitespace()
        .filter_map(|token| token.parse::<i32>().ok())
        .any(|found| found == tag)
}
