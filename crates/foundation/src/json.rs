//! JSON that matches Go's `encoding/json` byte for byte.
//!
//! Field order, omitted fields and `null` against `[]` come from the types; this module owns the
//! text: string escapes, number formatting, embedded documents and times.
//!
//! One difference is left: Go refuses to encode a NaN or an infinite number, `serde_json` writes
//! `null`. A price must be checked where it is computed.

use std::collections::BTreeMap;
use std::io;

use jiff::Timestamp;
use jiff::tz::Offset;
use serde::{Deserialize, Serialize};
use serde_json::ser::{CompactFormatter, Formatter, Serializer};
use serde_json::value::RawValue;

/// The bytes of `json.Marshal`.
pub fn to_vec(value: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(256);
    value.serialize(&mut Serializer::with_formatter(&mut out, GoFormatter))?;
    Ok(out)
}

/// The bytes of `json.NewEncoder(w).Encode`: an answer body, which ends with a newline.
pub fn to_body(value: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut out = to_vec(value)?;
    out.push(b'\n');
    Ok(out)
}

/// `value` as a finished document, to hold values of different types in one collection.
pub fn to_raw(value: &impl Serialize) -> serde_json::Result<Box<RawValue>> {
    let text = String::from_utf8(to_vec(value)?).expect("JSON text is UTF-8");
    RawValue::from_string(text)
}

/// A free-form value the way Go's `any` holds a decoded document: every number is a float and
/// object keys are sorted. `serde_json::Value` keeps integers apart, and any crate of the build
/// can switch its key order through a feature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Any {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Any>),
    Object(BTreeMap<String, Any>),
}

/// RFC 3339 in UTC with whole seconds, the time format of every v1 answer.
pub fn rfc3339(at: Timestamp) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Writes a time like [`rfc3339`], or nothing for `None`. For `serialize_with`.
pub fn whole_seconds<'a, S: serde::Serializer>(
    at: impl Into<Option<&'a Timestamp>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    at.into().map(|at| rfc3339(*at)).serialize(serializer)
}

/// The text of a Go `time.Time`: nanoseconds without trailing zeros, `Z` for UTC.
pub fn rfc3339_nano(at: Timestamp, offset: Offset) -> String {
    if offset.is_zero() {
        at.to_string()
    } else {
        at.display_with_offset(offset).to_string()
    }
}

/// Reads a time the way Go's `time.RFC3339` layout does, and nothing looser: a capital `T`, whole
/// seconds with an optional fraction, and `Z` or `+hh:mm`. `None` for everything else.
///
/// jiff alone also takes a space for the `T`, a time without seconds and a named zone. A supplier's
/// cancellation window in such a spelling would count here and be passed over by Go.
#[must_use]
pub fn parse_rfc3339(text: &str) -> Option<Timestamp> {
    let (seconds, rest) = text.split_at_checked(19)?;
    let is_spelled_like = |text: &str, pattern: &[u8]| {
        text.len() == pattern.len()
            && text.bytes().zip(pattern).all(|(byte, wanted)| match wanted {
                b'0' => byte.is_ascii_digit(),
                _ => byte == *wanted,
            })
    };
    let zone_at = rest.find(['Z', '+', '-'])?;
    let (fraction, zone) = rest.split_at(zone_at);
    let is_fraction = |text: &str| {
        text.strip_prefix(['.', ','])
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
    };
    let is_known = is_spelled_like(seconds, b"0000-00-00T00:00:00")
        // jiff reads a leap second as the one before it, Go refuses it.
        && !seconds.ends_with("60")
        && (fraction.is_empty() || is_fraction(fraction))
        && (zone == "Z" || is_spelled_like(zone, b"+00:00") || is_spelled_like(zone, b"-00:00"));
    // Go passes over the decimals after the ninth, and jiff takes no more than nine.
    let fraction = &fraction[..fraction.len().min(10)];
    is_known
        .then(|| format!("{seconds}{fraction}{zone}").parse().ok())
        .flatten()
}

struct GoFormatter;

impl Formatter for GoFormatter {
    /// Go's layout around the digits `serde_json` finds. Rust's own `Display` is no source for the
    /// digits: of two equally short and equally near texts it takes the upper one, Go the even one.
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        let mut text = Vec::with_capacity(24);
        CompactFormatter.write_f64(&mut text, value.abs())?;
        let text = str::from_utf8(&text).map_err(io::Error::other)?;

        if value.is_sign_negative() {
            writer.write_all(b"-")?;
        }
        let Some((digits, exponent)) = text.split_once('e') else {
            return writer.write_all(text.strip_suffix(".0").unwrap_or(text).as_bytes());
        };
        let exponent: i32 = exponent.parse().map_err(io::Error::other)?;
        match exponent {
            21.. => write!(writer, "{digits}e+{exponent}"),
            0..=20 => {
                let width = exponent as usize + 1;
                write!(writer, "{:0<width$}", digits.replace('.', ""))
            }
            -6..=-1 => {
                let digits = digits.replace('.', "");
                let width = digits.len() + exponent.unsigned_abs() as usize - 1;
                write!(writer, "0.{digits:0>width$}")
            }
            _ => write!(writer, "{digits}e{exponent}"),
        }
    }

    fn write_string_fragment<W: ?Sized + io::Write>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()> {
        write_escaped(writer, fragment.as_bytes())
    }

    /// An embedded document loses the space between its tokens and keeps the text of each.
    fn write_raw_fragment<W: ?Sized + io::Write>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()> {
        let bytes = fragment.as_bytes();
        let (mut start, mut in_string, mut escaped) = (0, false, false);
        for (at, &byte) in bytes.iter().enumerate() {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = !in_string,
                b' ' | b'\t' | b'\n' | b'\r' if !in_string => {
                    write_escaped(writer, &bytes[start..at])?;
                    start = at + 1;
                }
                _ => {}
            }
        }
        write_escaped(writer, &bytes[start..])
    }
}

/// Writes `text` with the characters escaped that are unsafe inside HTML or JavaScript, as `json.Marshal` does.
fn write_escaped<W: ?Sized + io::Write>(writer: &mut W, text: &[u8]) -> io::Result<()> {
    let mut start = 0;
    for (at, &byte) in text.iter().enumerate() {
        let (escape, length): (&[u8], usize) = match byte {
            b'<' => (br"\u003c", 1),
            b'>' => (br"\u003e", 1),
            b'&' => (br"\u0026", 1),
            0xE2 if text[at..].starts_with("\u{2028}".as_bytes()) => (br"\u2028", 3),
            0xE2 if text[at..].starts_with("\u{2029}".as_bytes()) => (br"\u2029", 3),
            _ => continue,
        };
        writer.write_all(&text[start..at])?;
        writer.write_all(escape)?;
        start = at + length;
    }
    writer.write_all(&text[start..])
}
