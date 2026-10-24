//! Reading one JSON line the way the CLI writes it.
//!
//! The CLI is JavaScript, and `JSON.stringify` writes a string cut between the two halves of a
//! surrogate pair (a truncated tool output ending mid-emoji) as a lone escape such as `\ud83d`.
//! `serde_json` refuses such a line outright, losing all of it. [`from_str`] parses strictly
//! first; only when that fails does it replace each lone surrogate escape with `\ufffd` and try
//! again, and it reports how many it replaced so callers can count the repair.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

/// For `#[serde(default, deserialize_with = "...")]` on an optional flag or list: `null` reads
/// as the default, as a missing field does. JavaScript writes either.
pub fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// For `#[serde(default, deserialize_with = "or_none")]`: a value that does not read as `T` reads
/// as none, and the line around it still reads.
pub fn or_none<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Ok(T::deserialize(serde_json::Value::deserialize(d)?).ok())
}

/// For `#[serde(default, deserialize_with = "or_default")]` on a list or a group of counts: one
/// that does not read as `T` reads as the default, and the reply around it still reads.
pub fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    d: D,
) -> Result<T, D::Error> {
    Ok(T::deserialize(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// Parses `line` as `T`; on failure, retries with lone surrogate escapes replaced. Returns the
/// value and the number of escapes replaced (0 when the line parsed as written). The error is
/// always the one from the line as written.
pub fn from_str<T: DeserializeOwned>(line: &str) -> Result<(T, usize), serde_json::Error> {
    match serde_json::from_str(line) {
        Ok(value) => Ok((value, 0)),
        Err(error) => match repair_lone_surrogates(line) {
            Some((repaired, count)) => match serde_json::from_str(&repaired) {
                Ok(value) => Ok((value, count)),
                Err(_) => Err(error),
            },
            None => Err(error),
        },
    }
}

/// `line` with every `\uXXXX` escape that is half of a surrogate pair but has no partner
/// replaced by `\ufffd`, and how many were replaced; `None` when there are none. An escaped
/// backslash (`\\ud83d` is the text `\ud83d`) is not an escape and is left alone.
pub fn repair_lone_surrogates(line: &str) -> Option<(String, usize)> {
    let bytes = line.as_bytes();
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut count = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            i += 1;
            continue;
        }
        let Some(unit) = unicode_escape(bytes, i) else {
            // Any other escape is two bytes; skipping both keeps `\\` from pairing with a `u`.
            i += 2;
            continue;
        };
        let len = match unit {
            0xD800..=0xDBFF if unicode_escape(bytes, i + 6).is_some_and(is_low) => {
                i += 12;
                continue;
            }
            0xD800..=0xDFFF => 6,
            _ => {
                i += 6;
                continue;
            }
        };
        let text = out.get_or_insert_with(|| String::with_capacity(line.len()));
        text.push_str(&line[copied..i]);
        text.push_str("\\ufffd");
        count += 1;
        i += len;
        copied = i;
    }
    let mut text = out?;
    text.push_str(&line[copied..]);
    Some((text, count))
}

/// The code unit of a `\uXXXX` escape starting at `at`, if one starts there.
fn unicode_escape(bytes: &[u8], at: usize) -> Option<u16> {
    let escape = bytes.get(at..at + 6)?;
    if escape[0] != b'\\' || escape[1] != b'u' {
        return None;
    }
    let hex = std::str::from_utf8(&escape[2..]).ok()?;
    u16::from_str_radix(hex, 16).ok()
}

fn is_low(unit: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&unit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn repaired(line: &str) -> Option<(String, usize)> {
        repair_lone_surrogates(line)
    }

    #[test]
    fn lone_halves_become_the_replacement_character() {
        assert_eq!(
            repaired(r#""cut \ud83d""#),
            Some((r#""cut \ufffd""#.into(), 1))
        );
        assert_eq!(repaired(r#""\ude00 x""#), Some((r#""\ufffd x""#.into(), 1)));
        // A high half followed by an escape that is not a low half: only the high half goes.
        assert_eq!(
            repaired(r#""\ud83d\u0041""#),
            Some((r#""\ufffd\u0041""#.into(), 1))
        );
        // Two lone highs in a row: the second is not a partner for the first.
        assert_eq!(
            repaired(r#""\uD83D\uD83D""#),
            Some((r#""\ufffd\ufffd""#.into(), 2))
        );
    }

    #[test]
    fn pairs_escaped_backslashes_and_other_escapes_are_left_alone() {
        for line in [
            r#""\ud83d\ude00""#,
            r#""\\ud83d""#,
            r#""\\\\ud83d""#,
            r#""\n\t\"\u00e9""#,
            r#""plain""#,
            r#""ends with \\""#,
        ] {
            assert_eq!(repaired(line), None, "{line}");
        }
        // An escaped backslash before a real lone escape: only the escape is repaired.
        assert_eq!(repaired(r#""\\\ud83d""#), Some((r#""\\\ufffd""#.into(), 1)));
    }

    #[test]
    fn from_str_counts_repairs_and_keeps_the_original_error() {
        let (value, n): (Value, usize) = from_str(r#"{"a":"x\ud83d"}"#).unwrap();
        assert_eq!((value["a"].as_str(), n), (Some("x\u{fffd}"), 1));
        let (value, n): (Value, usize) = from_str(r#"{"a":"\ud83d\ude00"}"#).unwrap();
        assert_eq!((value["a"].as_str(), n), (Some("\u{1f600}"), 0));
        let error = from_str::<Value>(r#"{"a":"\ud83d"#).unwrap_err();
        assert!(error.is_eof(), "{error}");
    }

    #[test]
    fn a_truncated_escape_at_the_end_is_not_an_escape() {
        assert_eq!(repaired(r#""\ud8"#), None);
        assert_eq!(repaired("\\"), None);
    }
}
