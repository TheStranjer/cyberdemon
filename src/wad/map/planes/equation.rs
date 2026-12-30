//! Decimal text in and out for the plane equations: the one parser that
//! takes `[+-]digits[.digits][e[+-]digits]` to an integer scaled by
//! [`SCALE`], and the one formatter that renders an integer at that
//! scale back with exactly nine decimal places.
//!
//! The plane fields are written as decimal text (`-0.447214`), so
//! moving them through the model never touches binary floating point:
//! [`parse_scaled`] folds the point and the exponent into one power-of-
//! ten shift of the digit run, rounding half away from zero, and
//! [`format_scaled`] splits a scaled integer back into its whole part
//! and nine fraction digits. Text that is not a decimal number, and a
//! scaled value that leaves the `i128` range, are refused with the
//! field's name in the error.

use alloc::format;
use alloc::string::String;

use crate::error::CyberError;

/// The scale every parsed plane coefficient carries: `10^9`, the nine
/// decimal places [`format_scaled`] writes and [`parse_scaled`] reads
/// back.
pub(super) const SCALE: i128 = 1_000_000_000;

/// The decimal places the equation text carries: [`SCALE`]'s nine.
const PLACES: i128 = 9;

/// Parses the decimal `text` of a plane-equation field into an integer
/// scaled by [`SCALE`], rounded half away from zero. The grammar is a
/// sign, digits, an optional fraction and an optional exponent,
/// `[+-]digits[.digits][eE[+-]digits]`, with at least one digit before
/// the point; `1.` and `0.5` parse, `.5` and `1e` do not.
///
/// # Errors
///
/// [`CyberError::Format`] naming `key` and the offending `text` when it
/// is not shaped like a decimal number or its scaled value leaves the
/// `i128` range.
pub(super) fn parse_scaled(text: &str, key: &str) -> Result<i128, CyberError> {
    let parts = split(text).ok_or_else(|| bad_number(text, key))?;
    let shift = parts
        .exponent
        .checked_sub(i128::try_from(parts.fraction.len()).unwrap_or(i128::MAX))
        .and_then(|value| value.checked_add(PLACES))
        .ok_or_else(|| bad_number(text, key))?;
    let magnitude = digits_value(parts.whole, parts.fraction)
        .and_then(|value| scale_magnitude(value, shift))
        .ok_or_else(|| bad_number(text, key))?;
    Ok(if parts.negative {
        magnitude.saturating_neg()
    } else {
        magnitude
    })
}

/// Renders `value`, an integer scaled by [`SCALE`], with exactly nine
/// decimal places and always a `.`: the whole part, the point and the
/// nine fraction digits, with a leading `'-'` when the value is
/// negative.
#[must_use]
pub(super) fn format_scaled(value: i128) -> String {
    let sign = if value < 0_i128 { "-" } else { "" };
    let magnitude = value.unsigned_abs();
    let divisor = u128::try_from(SCALE).unwrap_or(u128::MAX);
    let whole = magnitude.checked_div(divisor).unwrap_or(u128::MAX);
    let fraction = magnitude.checked_rem(divisor).unwrap_or(u128::MAX);
    format!("{sign}{whole}.{fraction:09}")
}

/// The `Format` a field whose text is no usable number answers with.
fn bad_number(text: &str, key: &str) -> CyberError {
    CyberError::Format(format!(
        "'{key}' holds '{text}': not a decimal number shaped like \
         [sign]digits[.digits][e[sign]digits]; the plane fields take \
         decimal text such as '-0.447214'"
    ))
}

/// A decimal literal taken apart: its sign, the digits before and after
/// the point and its exponent.
struct Parts<'text> {
    /// Whether a `'-'` introduced the value.
    negative: bool,
    /// The digits before the point.
    whole: &'text str,
    /// The digits after the point.
    fraction: &'text str,
    /// The power of ten the exponent stands for.
    exponent: i128,
}

/// Splits `[+-]digits[.digits][eE[+-]digits]` into its parts. `None`
/// when the text is not shaped like that: at least one digit must stand
/// before the point and the exponent must be a signed digit run.
fn split(text: &str) -> Option<Parts<'_>> {
    let (negative, body) = split_sign(text);
    let (mantissa, exponent) = split_exponent(body);
    let (whole, fraction) = split_point(mantissa);
    if whole.is_empty() || !is_digits(whole) || !is_digits(fraction) {
        return None;
    }
    let power = parse_exponent(exponent)?;
    Some(Parts {
        negative,
        whole,
        fraction,
        exponent: power,
    })
}

/// `text` without a leading `'+'` or `'-'`, reporting `'-'` first.
fn split_sign(text: &str) -> (bool, &str) {
    if let Some(body) = text.strip_prefix('-') {
        return (true, body);
    }
    (false, text.strip_prefix('+').unwrap_or(text))
}

/// `text` split at its first `'e'` or `'E'`, the exponent tail `None`
/// without one.
fn split_exponent(text: &str) -> (&str, Option<&str>) {
    match text.split_once(['e', 'E']) {
        Some((head, tail)) => (head, Some(tail)),
        None => (text, None),
    }
}

/// `text` split at its first `'.'`, the fraction empty without one.
fn split_point(text: &str) -> (&str, &str) {
    text.split_once('.').unwrap_or((text, ""))
}

/// The signed exponent of an exponent tail, or `None` when the tail is
/// no signed digit run; `0` when there was no tail.
fn parse_exponent(tail: Option<&str>) -> Option<i128> {
    let Some(body) = tail else {
        return Some(0_i128);
    };
    let (negative, digits) = split_sign(body);
    if digits.is_empty() || !is_digits(digits) {
        return None;
    }
    let magnitude = accumulate(digits)?;
    Some(if negative {
        magnitude.saturating_neg()
    } else {
        magnitude
    })
}

/// Whether `text` is a run of decimal digits, vacuously true when empty.
fn is_digits(text: &str) -> bool {
    text.chars().all(|ch| ch.is_ascii_digit())
}

/// The value of the digit runs before and after the point read as one
/// number; `None` when the digits leave the `i128` range.
fn digits_value(whole: &str, fraction: &str) -> Option<i128> {
    whole
        .chars()
        .chain(fraction.chars())
        .try_fold(0_i128, |value, ch| {
            let unit = i128::from(ch.to_digit(10_u32)?);
            value
                .checked_mul(10_i128)
                .and_then(|step| step.checked_add(unit))
        })
}

/// The digit value scaled by ten to the `shift`, or `None` when the
/// result leaves the `i128` range. A negative `shift` divides with
/// [`div_round`](crate::fixed::div_round)'s rounding, half away from
/// zero; a divisor past the range divides every value to zero.
fn scale_magnitude(value: i128, shift: i128) -> Option<i128> {
    if shift >= 0_i128 {
        let factor = power_of_ten(shift)?;
        return value.checked_mul(factor);
    }
    let Some(divisor) = power_of_ten(shift.checked_neg()?) else {
        return Some(0_i128);
    };
    crate::fixed::div_round(value, divisor)
}

/// Ten to the `exponent`, or `None` when it leaves the `i128` range or
/// is negative.
fn power_of_ten(exponent: i128) -> Option<i128> {
    if exponent < 0_i128 {
        return None;
    }
    let places = u32::try_from(exponent).ok()?;
    10_i128.checked_pow(places)
}

/// The value of an ASCII digit run; `None` past the `i128` range.
fn accumulate(digits: &str) -> Option<i128> {
    digits.chars().try_fold(0_i128, |value, ch| {
        let unit = i128::from(ch.to_digit(10_u32)?);
        value
            .checked_mul(10_i128)
            .and_then(|step| step.checked_add(unit))
    })
}
