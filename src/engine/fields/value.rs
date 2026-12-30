//! The JSON <-> `UDMF` text converters for field values.
//!
//! [`to_udmf`] renders one [`serde_json::Value`] as the `UDMF` source
//! text of the field its [`FieldDef`] describes: integers decimal, floats
//! and angles always with a `.` (the JSON number's own text, no float
//! arithmetic), booleans `true`/`false`, strings and textures quoted and
//! escaped, colors decimal from `"#RRGGBB"`, an integer or the glow
//! color's `-1` off value, enums their word quoted. A value of the wrong
//! shape is a [`CyberError::InvalidArgument`] naming the field, its type
//! and an example of the right shape. `None` for the definition is a
//! `user_` field: its type comes from the JSON value itself.
//!
//! [`to_json`] is the reverse: the `UDMF` text of an element's `extra`
//! map back to a JSON value, colors as `"#rrggbb"` (the glow `-1` off
//! value as the integer `-1`), and a field the schema does not know
//! returned in its literal shape.

use alloc::format;
use alloc::string::{String, ToString as _};
use alloc::vec::Vec;

use serde_json::Value;

use super::{FieldDef, FieldType};
use crate::error::CyberError;

/// The largest `0xRRGGBB` color value.
const COLOR_MAX: i64 = 0xFF_FFFF;

/// The glow color's "off" value: `-1` turns off the glow a flat or
/// texture would give (`floorglowcolor`, `ceilingglowcolor`), so the
/// color type also accepts it and renders it as `-1`.
const GLOW_OFF: i64 = -1;

/// Renders `value` as the `UDMF` source text of the field `def`
/// describes.
///
/// `None` for `def` is a [`user_`](super::USER_PREFIX) field with no
/// schema row: its type is taken from the JSON value itself — an integer
/// renders decimal, other numbers with a `.`, booleans `true`/`false`,
/// strings quoted and escaped.
///
/// # Errors
///
/// [`CyberError::InvalidArgument`] when the value's shape is wrong for
/// the field's type: the message names the field, its type and an
/// example of the right shape.
#[inline]
pub fn to_udmf(def: Option<&FieldDef>, value: &Value) -> Result<String, CyberError> {
    def.map_or_else(|| user_text(value), |row| typed_text(row, value))
}

/// The JSON value of the `UDMF` source `text` of the field `def`
/// describes — the reverse of [`to_udmf`].
///
/// Colors become `"#rrggbb"`, and the glow `-1` off value comes back as
/// the integer `-1`. `None` for `def` is a field the schema does not
/// know: its text comes back in its literal shape, parsed as a JSON
/// value when it is one and as a string when it is not.
#[must_use]
#[inline]
pub fn to_json(def: Option<&FieldDef>, text: &str) -> Value {
    def.map_or_else(|| literal_json(text), |row| typed_json(row, text))
}

/// The `UDMF` text of `value` under its schema row `def`.
fn typed_text(def: &FieldDef, value: &Value) -> Result<String, CyberError> {
    let ty = def.ty.clone();
    match ty {
        FieldType::Int => int_text(def, value),
        FieldType::Float => number_text(def, value, "1.5"),
        FieldType::Angle => number_text(def, value, "90.0"),
        FieldType::Bool => bool_text(def, value),
        FieldType::String => quoted_text(def, value, "a quoted string", "\"hello\""),
        FieldType::Texture => quoted_text(def, value, "a texture name", "\"FLAT17\""),
        FieldType::Color => color_text(def, value),
        FieldType::Enum(words) => enum_text(def, value, &words),
    }
}

/// The decimal text of an int field: a JSON integer only.
fn int_text(def: &FieldDef, value: &Value) -> Result<String, CyberError> {
    integer_of(value).map_or_else(
        || Err(wrong_shape(def, "pass an integer, e.g. 5")),
        |number| Ok(number.to_string()),
    )
}

/// The decimal text of a float or angle field: a JSON number or a
/// decimal string, always rendered with a `.`.
fn number_text(def: &FieldDef, value: &Value, example: &str) -> Result<String, CyberError> {
    let rendered = value
        .as_str()
        .map_or_else(|| number_string(value), decimal_string);
    match rendered {
        Some(text) if is_plain_decimal(&text) => Ok(text),
        None | Some(_) => Err(wrong_shape(
            def,
            &format!("a number or decimal string, e.g. {example}"),
        )),
    }
}

/// The `true`/`false` text of a bool field.
fn bool_text(def: &FieldDef, value: &Value) -> Result<String, CyberError> {
    value.as_bool().map_or_else(
        || Err(wrong_shape(def, "pass true or false")),
        |yes| Ok(bool_word(yes)),
    )
}

/// The quoted text of a string or texture field: a JSON string, quoted
/// and escaped the way `UDMF` writes strings.
fn quoted_text(
    def: &FieldDef,
    value: &Value,
    what: &str,
    example: &str,
) -> Result<String, CyberError> {
    value.as_str().map_or_else(
        || Err(wrong_shape(def, &format!("pass {what}, e.g. {example}"))),
        |text| Ok(quote_udmf(text)),
    )
}

/// The decimal text of a color field: `"#RRGGBB"`, an integer in the
/// `0xRRGGBB` range or the glow color's `-1` off value, rendered
/// decimal.
fn color_text(def: &FieldDef, value: &Value) -> Result<String, CyberError> {
    if let Some(text) = value.as_str() {
        return hex_color(def, text);
    }
    match integer_of(value) {
        Some(number) if (0..=COLOR_MAX).contains(&number) || number == GLOW_OFF => {
            Ok(number.to_string())
        }
        None | Some(_) => Err(color_wrong(def)),
    }
}

/// The decimal text of a `"#RRGGBB"` color string, or the color refusal.
fn hex_color(def: &FieldDef, text: &str) -> Result<String, CyberError> {
    text.strip_prefix('#')
        .and_then(hex_rgb)
        .map_or_else(|| Err(color_wrong(def)), |number| Ok(number.to_string()))
}

/// The quoted text of an enum field: one of its words, matched
/// ASCII-case-insensitively and rendered as the table spells it.
fn enum_text(def: &FieldDef, value: &Value, words: &[String]) -> Result<String, CyberError> {
    let chosen = value
        .as_str()
        .and_then(|text| words.iter().find(|word| word.eq_ignore_ascii_case(text)));
    chosen.map_or_else(
        || Err(wrong_shape(def, &enum_words(words))),
        |word| Ok(quote_udmf(word)),
    )
}

/// The `UDMF` text of a user field's value: the JSON value's own shape
/// decides the type — an integer renders decimal, other numbers with a
/// `.`, booleans `true`/`false`, strings quoted and escaped.
fn user_text(value: &Value) -> Result<String, CyberError> {
    value
        .as_bool()
        .map_or_else(|| user_non_bool(value), |yes| Ok(bool_word(yes)))
}

/// The `UDMF` text of a user field value that is no boolean: a string is
/// quoted and escaped, a number takes its decimal text.
fn user_non_bool(value: &Value) -> Result<String, CyberError> {
    value
        .as_str()
        .map_or_else(|| user_number(value), |text| Ok(quote_udmf(text)))
}

/// The `true`/`false` word a boolean renders as.
fn bool_word(yes: bool) -> String {
    if yes {
        "true".to_owned()
    } else {
        "false".to_owned()
    }
}

/// The decimal text of a user field's number, or the scalar refusal.
fn user_number(value: &Value) -> Result<String, CyberError> {
    if let Some(number) = integer_of(value) {
        return Ok(number.to_string());
    }
    match number_string(value) {
        Some(text) if is_plain_decimal(&text) => Ok(text),
        None | Some(_) => Err(no_scalar()),
    }
}

/// The JSON value of `text` under its schema row `def`.
fn typed_json(def: &FieldDef, text: &str) -> Value {
    match def.ty {
        FieldType::Int => integer_json(text),
        FieldType::Float | FieldType::Angle => number_json(text),
        FieldType::Bool => bool_json(text),
        FieldType::String | FieldType::Texture | FieldType::Enum(_) => unquote_json(text),
        FieldType::Color => color_json(text),
    }
}

/// The literal shape of an unknown field's text: parsed as a JSON value
/// when it is one, and as a string when it is not.
fn literal_json(text: &str) -> Value {
    serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::String(text.to_owned()))
}

/// The JSON number of an int field's decimal `text`, or its literal
/// shape when the text is no integer.
fn integer_json(text: &str) -> Value {
    text.parse::<i64>().map_or_else(
        |_| Value::String(text.to_owned()),
        |number| Value::Number(number.into()),
    )
}

/// The JSON number of a float or angle field's decimal `text`, or its
/// literal shape when the text is no number.
fn number_json(text: &str) -> Value {
    match serde_json::from_str::<Value>(text) {
        Ok(parsed) if parsed.is_number() => parsed,
        Ok(_) | Err(_) => Value::String(text.to_owned()),
    }
}

/// The JSON boolean of a bool field's `true`/`false` text, or its
/// literal shape.
fn bool_json(text: &str) -> Value {
    match text {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        other => Value::String(other.to_owned()),
    }
}

/// The JSON string of a string, texture or enum field's text: the
/// quoted contents unescaped, or the text as written when it is not
/// quoted.
fn unquote_json(text: &str) -> Value {
    Value::String(unquote_udmf(text).unwrap_or_else(|| text.to_owned()))
}

/// The `"#rrggbb"` JSON string of a color field's decimal, hexadecimal
/// or `#RRGGBB` text, the glow `-1` off value as the integer `-1`, or
/// its literal shape when the text names no color in the `0xRRGGBB`
/// range.
fn color_json(text: &str) -> Value {
    match color_of(text) {
        Some(number) if (0..=COLOR_MAX).contains(&number) => {
            Value::String(format!("#{number:06x}"))
        }
        Some(number) if number == GLOW_OFF => Value::Number(number.into()),
        None | Some(_) => Value::String(text.to_owned()),
    }
}

/// The `i64` a JSON integer value holds, `None` for any other shape.
fn integer_of(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|number| i64::try_from(number).ok()))
}

/// The `i64` the color `text` names: a decimal integer, a `0x` hex
/// integer or a `"#RRGGBB"` string, `None` for any other shape.
fn color_of(text: &str) -> Option<i64> {
    if let Some(stripped) = text.strip_prefix('#') {
        return hex_rgb(stripped);
    }
    if let Some(stripped) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return i64::from_str_radix(stripped, 16).ok();
    }
    text.parse::<i64>().ok()
}

/// The `i64` the six hexadecimal digits `digits` name, `None` for any
/// other length or digit.
fn hex_rgb(digits: &str) -> Option<i64> {
    if digits.len() != 6 || !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    i64::from_str_radix(digits, 16).ok()
}

/// The decimal text of a JSON number: integers gain a `.0`, floats keep
/// the text `serde_json` renders for them.
fn number_string(value: &Value) -> Option<String> {
    if let Some(number) = value.as_i64() {
        return Some(format!("{number}.0"));
    }
    if let Some(number) = value.as_u64() {
        return Some(format!("{number}.0"));
    }
    if value.is_number() {
        return serde_json::to_string(value).ok();
    }
    None
}

/// The decimal text of a decimal `text`: validated plain, with a `.0`
/// appended when it names a whole number. `None` when the text is no
/// plain decimal.
fn decimal_string(text: &str) -> Option<String> {
    if !is_plain_decimal(text) {
        return None;
    }
    let mut out = text.to_owned();
    if !out.contains('.') {
        out.push_str(".0");
    }
    Some(out)
}

/// Whether `text` is a plain decimal literal: an optional `-`, at least
/// one digit, and optionally a fractional part after a `.`. Exponent
/// forms such as `1e3` are not plain decimals.
fn is_plain_decimal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    match body.split_once('.') {
        Some((whole, rest)) => {
            !whole.is_empty()
                && whole.chars().all(|digit| digit.is_ascii_digit())
                && !rest.is_empty()
                && rest.chars().all(|digit| digit.is_ascii_digit())
        }
        None => !body.is_empty() && body.chars().all(|digit| digit.is_ascii_digit()),
    }
}

/// `text` quoted as `UDMF` writes strings: `"` wrapped, `"` `\` and
/// newline escaped.
fn quote_udmf(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The contents of a `UDMF` quoted string, unescaped; `None` when
/// `text` is not a quoted string or holds an escape this reader does
/// not know.
fn unquote_udmf(text: &str) -> Option<String> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some(_) | None => return None,
        }
    }
    Some(out)
}

/// The "pass one of ..." instruction listing every word of an enum.
fn enum_words(words: &[String]) -> String {
    let listed = words
        .iter()
        .map(|word| format!("\"{word}\""))
        .collect::<Vec<String>>()
        .join(", ");
    format!("pass one of {listed}")
}

/// The `InvalidArgument` refusing a value of the wrong shape for the
/// field `def`: the message names the field, its type and the
/// `expectation` instruction with an example.
fn wrong_shape(def: &FieldDef, expectation: &str) -> CyberError {
    let article = if matches!(
        def.ty,
        FieldType::Int | FieldType::Angle | FieldType::Enum(_)
    ) {
        "an"
    } else {
        "a"
    };
    let name = def.name.as_str();
    let word = def.ty.word();
    CyberError::InvalidArgument(format!("field '{name}' is {article} {word}: {expectation}"))
}

/// The `InvalidArgument` refusing a value of the wrong shape for a
/// color field.
fn color_wrong(def: &FieldDef) -> CyberError {
    wrong_shape(def, "pass \"#RRGGBB\" or an integer, e.g. \"#FF00AA\"")
}

/// The `InvalidArgument` refusing a value with no `UDMF` scalar shape.
fn no_scalar() -> CyberError {
    CyberError::InvalidArgument(
        "the value has no UDMF text: a user field takes a plain number, \
         a string or a boolean"
            .to_owned(),
    )
}
