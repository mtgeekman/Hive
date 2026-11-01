//! Reading one JSON line the way the CLI writes it.
//!
//! The CLI is JavaScript, and `JSON.stringify` writes a string cut between the two halves of a
//! surrogate pair (a truncated tool output ending mid-emoji) as a lone escape such as `\ud83d`.
//! `serde_json` refuses such a line outright, losing all of it. [`from_str`] parses strictly
//! first; only when that fails does it replace each lone surrogate escape with `\ufffd` and try
//! again, and it reports how many it replaced so callers can count the repair.

use std::collections::BTreeMap;
use std::sync::Mutex;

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
/// as none, and the line around it still reads; it is counted (see [`changed_shapes`]).
pub fn or_none<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Ok(lenient(serde_json::Value::deserialize(d)?))
}

/// For `#[serde(default, deserialize_with = "or_default")]` on a list or a group of counts: one
/// that does not read as `T` reads as the default, and the reply around it still reads; it is
/// counted (see [`changed_shapes`]).
pub fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    d: D,
) -> Result<T, D::Error> {
    Ok(lenient(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// The fields read as absent because their shape changed, this run: each one's type, and how many
/// (7b.13, item 115). `cargo xtask smoke` and `no-write` report them.
pub fn changed_shapes() -> Vec<(&'static str, u64)> {
    let changed = CHANGED.lock().unwrap_or_else(|e| e.into_inner());
    changed
        .iter()
        .map(|(name, count)| (*name, *count))
        .collect()
}

static CHANGED: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

/// `value` as `T`; of another shape it reads as nothing, and leaves a trace, with a line on stderr
/// the first time for its type. `null` is no change of shape: JavaScript writes it for a missing
/// value. What the value held stays out of the line.
fn lenient<T: DeserializeOwned>(value: serde_json::Value) -> Option<T> {
    if value.is_null() {
        return None;
    }
    let read = T::deserialize(value).ok();
    if read.is_none() {
        changed_shape(std::any::type_name::<T>());
    }
    read
}

/// Counts a field of what `name` says that no longer reads as that, with a line on stderr the first
/// time for each; for a reader that does not go through [`or_none`], as a transcript line's do.
pub fn changed_shape(name: &'static str) {
    let mut changed = CHANGED.lock().unwrap_or_else(|e| e.into_inner());
    let count = changed.entry(name).or_default();
    *count += 1;
    if *count == 1 {
        eprintln!("hive: a CLI field no longer reads as {name}: its shape has changed");
    }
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

    /// 7b.13, item 115: a field of a changed shape leaves a trace. Each test has a type of its own,
    /// as the count is the whole process's and the tests run at once.
    mod a_changed_shape {
        use super::*;
        use serde::Deserialize;

        fn count_of<T>() -> u64 {
            let name = std::any::type_name::<T>();
            changed_shapes()
                .into_iter()
                .find(|(field, _)| *field == name)
                .map_or(0, |(_, count)| count)
        }

        #[derive(Deserialize, Debug, PartialEq)]
        struct Counted(u32);
        #[derive(Deserialize, Debug, Default)]
        struct Listed(Vec<u32>);
        #[derive(Deserialize, Debug, PartialEq)]
        struct Fine(u32);
        #[derive(Deserialize, Debug, PartialEq)]
        struct Nulled(u32);
        #[derive(Deserialize, Debug, Default)]
        struct NulledList(Vec<u32>);

        #[derive(Deserialize)]
        struct Reply<T: serde::de::DeserializeOwned> {
            #[serde(default = "none", deserialize_with = "or_none")]
            field: Option<T>,
        }
        fn none<T>() -> Option<T> {
            None
        }
        #[derive(Deserialize)]
        struct Replies<T: serde::de::DeserializeOwned + Default> {
            #[serde(default, deserialize_with = "or_default")]
            field: T,
        }

        #[test]
        fn is_counted_by_or_none_and_the_reply_around_it_still_reads() {
            let reply: Reply<Counted> = serde_json::from_str(r#"{"field":"text"}"#).unwrap();
            assert_eq!(reply.field, None);
            assert_eq!(count_of::<Counted>(), 1);
            let _: Reply<Counted> = serde_json::from_str(r#"{"field":[]}"#).unwrap();
            assert_eq!(count_of::<Counted>(), 2);
        }

        #[test]
        fn is_counted_by_or_default() {
            let reply: Replies<Listed> = serde_json::from_str(r#"{"field":{"a":1}}"#).unwrap();
            assert!(reply.field.0.is_empty());
            assert_eq!(count_of::<Listed>(), 1);
        }

        #[test]
        fn a_field_that_reads_leaves_none() {
            let reply: Reply<Fine> = serde_json::from_str(r#"{"field":7}"#).unwrap();
            assert_eq!(reply.field, Some(Fine(7)));
            let _: Reply<Fine> = serde_json::from_str("{}").unwrap();
            assert_eq!(count_of::<Fine>(), 0);
        }

        #[test]
        fn null_is_no_change_of_shape_javascript_writes_it_for_missing() {
            let reply: Reply<Nulled> = serde_json::from_str(r#"{"field":null}"#).unwrap();
            assert_eq!(reply.field, None);
            assert_eq!(count_of::<Nulled>(), 0);
            let reply: Replies<NulledList> = serde_json::from_str(r#"{"field":null}"#).unwrap();
            assert!(reply.field.0.is_empty());
            assert_eq!(count_of::<NulledList>(), 0);
        }
    }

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
