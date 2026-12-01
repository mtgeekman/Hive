//! An MCP server's question to the user (MCP elicitation, 7b.35; probe p54 on 2.1.325): one of
//! the user's MCP servers asks the CLI, which hands the question to Hive as an `elicitation`
//! control request. Hive shows it as a card with the form the server asked for, and sends back
//! what the user filled in, or that they declined. Every rule the card asks for runs here: the
//! fields are read from the server's schema, and an answer is checked against them before it is
//! sent, so a UI that slips sends nothing the server did not ask for.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ts_rs::TS;

use hive_protocol::ElicitationRequest;

/// A card asking the user what an MCP server wants to know.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationCard {
    pub request_id: String,
    /// The MCP server that asks, by the name the user gave it.
    pub server: String,
    /// What it says, as it wrote it.
    pub message: String,
    pub fields: Vec<ElicitField>,
    pub since_ms: u64,
}

/// One field of the form, as the server's schema describes it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ElicitField {
    /// The property's name, which keys its value in the answer.
    pub name: String,
    /// What the server calls it; the name when it says nothing.
    pub title: String,
    pub description: Option<String>,
    pub required: bool,
    pub kind: FieldKind,
}

/// What a field takes, and what it starts at.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FieldKind {
    /// Text; `format` is MCP's `email`, `uri`, `date` or `date-time` when it names one.
    Text {
        format: Option<String>,
        #[ts(type = "number | null")]
        min_length: Option<u64>,
        #[ts(type = "number | null")]
        max_length: Option<u64>,
        default: Option<String>,
    },
    Number {
        integer: bool,
        minimum: Option<f64>,
        maximum: Option<f64>,
        default: Option<f64>,
    },
    Boolean {
        default: Option<bool>,
    },
    /// One of a list.
    Choice {
        options: Vec<ChoiceOption>,
        default: Option<String>,
    },
    /// Any of a list.
    Choices {
        options: Vec<ChoiceOption>,
        #[ts(type = "number | null")]
        min_items: Option<u64>,
        #[ts(type = "number | null")]
        max_items: Option<u64>,
        default: Vec<String>,
    },
}

/// One choice: the value sent, and what the user reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceOption {
    pub value: String,
    pub label: String,
}

/// The user's answer from the card.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ElicitReply {
    /// The form, filled: each field's value, by its name.
    Accept {
        values: Vec<FieldValue>,
    },
    Decline,
    Cancel,
}

/// One field's value as the card gives it.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FieldValue {
    pub name: String,
    pub value: Value_,
}

/// A value of one of the kinds a field takes. (Named so beside `serde_json::Value`.)
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[ts(rename = "ElicitValue")]
pub enum Value_ {
    Text(String),
    Number(f64),
    Boolean(bool),
    Choices(Vec<String>),
}

/// The card for `request`; `None` for a mode Hive shows no card for (MCP's `url`, which asks the
/// user to open an address), which the caller declines and says so.
pub fn card(
    request_id: &str,
    request: &ElicitationRequest,
    since_ms: u64,
) -> Option<ElicitationCard> {
    if request.mode.as_deref().is_some_and(|m| m != "form") {
        return None;
    }
    let schema = &request.requested_schema;
    let empty = Map::new();
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    // The server's order first, then any property it left out of it.
    let mut names: Vec<&str> = request
        .property_order
        .iter()
        .map(String::as_str)
        .filter(|n| properties.contains_key(*n))
        .collect();
    for name in properties.keys() {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    let fields = names
        .into_iter()
        .map(|name| field(name, &properties[name], required.contains(&name)))
        .collect();
    Some(ElicitationCard {
        request_id: request_id.to_owned(),
        server: request.server.clone(),
        message: request.message.clone(),
        fields,
        since_ms,
    })
}

fn field(name: &str, property: &Value, required: bool) -> ElicitField {
    let text = |key: &str| property.get(key).and_then(Value::as_str).map(str::to_owned);
    let count = |key: &str| property.get(key).and_then(Value::as_u64);
    let kind = match property.get("type").and_then(Value::as_str) {
        Some("boolean") => FieldKind::Boolean {
            default: property.get("default").and_then(Value::as_bool),
        },
        Some(kind @ ("number" | "integer")) => FieldKind::Number {
            integer: kind == "integer",
            minimum: property.get("minimum").and_then(Value::as_f64),
            maximum: property.get("maximum").and_then(Value::as_f64),
            default: property.get("default").and_then(Value::as_f64),
        },
        Some("array") => FieldKind::Choices {
            options: property.get("items").map(options).unwrap_or_default(),
            min_items: count("minItems"),
            max_items: count("maxItems"),
            default: property
                .get("default")
                .and_then(Value::as_array)
                .map(|d| {
                    d.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        },
        _ => {
            let choices = options(property);
            if choices.is_empty() {
                FieldKind::Text {
                    format: text("format"),
                    min_length: count("minLength"),
                    max_length: count("maxLength"),
                    default: text("default"),
                }
            } else {
                FieldKind::Choice {
                    options: choices,
                    default: text("default"),
                }
            }
        }
    };
    ElicitField {
        name: name.to_owned(),
        title: text("title").unwrap_or_else(|| name.to_owned()),
        description: text("description"),
        required,
        kind,
    }
}

/// A property's choices: `enum` (labelled by `enumNames` where given), or `oneOf` / `anyOf` of
/// `{const, title}`, as MCP's schema has them.
fn options(property: &Value) -> Vec<ChoiceOption> {
    if let Some(values) = property.get("enum").and_then(Value::as_array) {
        let names = property.get("enumNames").and_then(Value::as_array);
        return values
            .iter()
            .enumerate()
            .filter_map(|(at, v)| {
                let value = v.as_str()?.to_owned();
                let label = names
                    .and_then(|n| n.get(at))
                    .and_then(Value::as_str)
                    .map_or_else(|| value.clone(), str::to_owned);
                Some(ChoiceOption { value, label })
            })
            .collect();
    }
    ["oneOf", "anyOf"]
        .iter()
        .filter_map(|key| property.get(*key).and_then(Value::as_array))
        .flatten()
        .filter_map(|o| {
            let value = o.get("const")?.as_str()?.to_owned();
            let label = o
                .get("title")
                .and_then(Value::as_str)
                .map_or_else(|| value.clone(), str::to_owned);
            Some(ChoiceOption { value, label })
        })
        .collect()
}

/// The content an accepted card sends: each value checked against its field, a required field
/// filled, and nothing the form did not ask for. Refused with the first thing wrong.
pub fn content(
    card: &ElicitationCard,
    values: &[FieldValue],
) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for value in values {
        let Some(field) = card.fields.iter().find(|f| f.name == value.name) else {
            return Err(format!("The form has no field {}.", value.name));
        };
        let wrong = || format!("{} takes another kind of value.", field.title);
        let checked = match (&field.kind, &value.value) {
            (
                FieldKind::Text {
                    min_length,
                    max_length,
                    format,
                    ..
                },
                Value_::Text(text),
            ) => {
                if text.trim().is_empty() {
                    continue;
                }
                // A formatted value goes trimmed, and is measured as it goes (third round T1).
                let sent = if format.is_some() {
                    text.trim()
                } else {
                    text.as_str()
                };
                let chars = sent.chars().count() as u64;
                if min_length.is_some_and(|m| chars < m) || max_length.is_some_and(|m| chars > m) {
                    return Err(format!("{} is not the length it asks for.", field.title));
                }
                // The formats MCP names (7b.35 review finding 5); another is taken as text.
                if let Some(format) = format.as_deref()
                    && !in_format(sent, format)
                {
                    return Err(format!("{} is not {}.", field.title, format_word(format)));
                }
                Value::String(sent.to_owned())
            }
            (
                FieldKind::Number {
                    integer,
                    minimum,
                    maximum,
                    ..
                },
                Value_::Number(n),
            ) => {
                if !n.is_finite() || (*integer && n.fract() != 0.0) {
                    return Err(format!(
                        "{} takes a {}.",
                        field.title,
                        if *integer { "whole number" } else { "number" }
                    ));
                }
                if minimum.is_some_and(|m| *n < m) || maximum.is_some_and(|m| *n > m) {
                    return Err(format!("{} is out of its range.", field.title));
                }
                // A whole number is sent as one only while every whole number of its size has
                // a float of its own (below 2^53): from there on a number typed may arrive as
                // its neighbour (2^53 + 1 arrives as 2^53), and the cast below sends the nearest
                // i64 of whatever arrived (7b.43).
                if *integer && n.abs() >= WHOLE_MAX {
                    return Err(format!("{} is out of its range.", field.title));
                }
                if *integer {
                    Value::from(*n as i64)
                } else {
                    serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number)
                }
            }
            (FieldKind::Boolean { .. }, Value_::Boolean(b)) => Value::Bool(*b),
            (FieldKind::Choice { options, .. }, Value_::Text(chosen)) => {
                if chosen.is_empty() {
                    continue;
                }
                if !options.iter().any(|o| &o.value == chosen) {
                    return Err(format!("{} has no choice {chosen}.", field.title));
                }
                Value::String(chosen.clone())
            }
            (
                FieldKind::Choices {
                    options,
                    min_items,
                    max_items,
                    ..
                },
                Value_::Choices(chosen),
            ) => {
                // None ticked is left out, so a required list needs one (review finding 5), and
                // an optional one may stay empty whatever its minimum, which counts what is
                // ticked (7b.42).
                if chosen.is_empty() {
                    continue;
                }
                if let Some(bad) = chosen
                    .iter()
                    .find(|c| !options.iter().any(|o| &o.value == *c))
                {
                    return Err(format!("{} has no choice {bad}.", field.title));
                }
                let n = chosen.len() as u64;
                if min_items.is_some_and(|m| n < m) || max_items.is_some_and(|m| n > m) {
                    return Err(format!("{} takes another number of choices.", field.title));
                }
                Value::Array(chosen.iter().cloned().map(Value::String).collect())
            }
            _ => return Err(wrong()),
        };
        out.insert(field.name.clone(), checked);
    }
    if let Some(missing) = card
        .fields
        .iter()
        .find(|f| f.required && !out.contains_key(&f.name))
    {
        return Err(format!("{} must be filled in.", missing.title));
    }
    Ok(out)
}

/// 2^53, where whole numbers stop each having a float of their own: a form's integer stays
/// below it.
const WHOLE_MAX: f64 = 9_007_199_254_740_992.0;

/// Whether `text` is in MCP's string `format`: `email`, `uri`, `date` (YYYY-MM-DD) or
/// `date-time` (a date, `T`, a time). A format MCP does not name is any text.
fn in_format(text: &str, format: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let date = |s: &str| {
        let parts: Vec<&str> = s.split('-').collect();
        parts.len() == 3
            && parts[0].len() == 4
            && parts[1].len() == 2
            && parts[2].len() == 2
            && parts.iter().all(|p| digits(p))
    };
    if text.contains(char::is_whitespace) {
        return format != "email" && format != "uri" && format != "date" && format != "date-time";
    }
    match format {
        "email" => {
            let mut at = text.split('@');
            let (user, host) = (at.next().unwrap_or(""), at.next().unwrap_or(""));
            at.next().is_none()
                && !user.is_empty()
                && !host.is_empty()
                && !host.starts_with('.')
                && !host.ends_with('.')
        }
        "uri" => text.split_once(':').is_some_and(|(scheme, rest)| {
            scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                && !rest.is_empty()
        }),
        "date" => date(text),
        "date-time" => text.split_once(['T', 't']).is_some_and(|(day, time)| {
            let hm: Vec<&str> = time.splitn(3, ':').collect();
            date(day)
                && hm.len() >= 2
                && hm[0].len() == 2
                && digits(hm[0])
                && hm[1].get(..2).is_some_and(digits)
        }),
        _ => true,
    }
}

/// What a format is called in a refusal.
fn format_word(format: &str) -> &'static str {
    match format {
        "email" => "an email address",
        "uri" => "an address (scheme:...)",
        "date" => "a date (YYYY-MM-DD)",
        "date-time" => "a date and time (YYYY-MM-DDTHH:MM)",
        _ => "in its format",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The form probe p54 asked (2.1.325), with the other kinds MCP's schema allows.
    fn asked(schema: Value, order: &[&str]) -> ElicitationRequest {
        ElicitationRequest {
            server: "hive-ask".into(),
            message: "Which colour should the probe use?".into(),
            mode: Some("form".into()),
            requested_schema: schema,
            property_order: order.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn p54() -> ElicitationCard {
        card(
            "e1",
            &asked(
                json!({"type": "object", "properties": {
                    "colour": {"type": "string", "title": "Colour", "enum": ["red", "green", "blue"]},
                    "note": {"type": "string", "title": "Note", "description": "Anything else."},
                    "loud": {"type": "boolean", "title": "Loud"}},
                    "required": ["colour"]}),
                &["colour", "note", "loud"],
            ),
            5,
        )
        .unwrap()
    }

    fn text(name: &str, v: &str) -> FieldValue {
        FieldValue {
            name: name.into(),
            value: Value_::Text(v.into()),
        }
    }

    #[test]
    fn p54s_form_reads_as_its_fields_in_the_servers_order() {
        let card = p54();
        assert_eq!(card.server, "hive-ask");
        let names: Vec<&str> = card.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["colour", "note", "loud"]);
        assert!(card.fields[0].required && !card.fields[1].required);
        assert!(
            matches!(&card.fields[0].kind, FieldKind::Choice { options, .. } if options.len() == 3)
        );
        assert!(matches!(card.fields[1].kind, FieldKind::Text { .. }));
        assert_eq!(
            card.fields[1].description.as_deref(),
            Some("Anything else.")
        );
        assert!(matches!(
            card.fields[2].kind,
            FieldKind::Boolean { default: None }
        ));
    }

    #[test]
    fn every_kind_mcp_allows_reads_with_its_limits_and_defaults() {
        let card = card(
            "e1",
            &asked(
                json!({"type": "object", "properties": {
                    "mail": {"type": "string", "format": "email", "maxLength": 40, "default": "a@b.c"},
                    "count": {"type": "integer", "minimum": 1, "maximum": 9, "default": 3},
                    "size": {"type": "string", "oneOf": [{"const": "s", "title": "Small"}, {"const": "l", "title": "Large"}]},
                    "old": {"type": "string", "enum": ["x", "y"], "enumNames": ["Ex", "Why"]},
                    "tags": {"type": "array", "items": {"enum": ["a", "b"]}, "maxItems": 1, "default": ["a"]}}}),
                &[],
            ),
            5,
        )
        .unwrap();
        let kind = |name: &str| {
            card.fields
                .iter()
                .find(|f| f.name == name)
                .unwrap()
                .kind
                .clone()
        };
        assert_eq!(
            kind("mail"),
            FieldKind::Text {
                format: Some("email".into()),
                min_length: None,
                max_length: Some(40),
                default: Some("a@b.c".into())
            }
        );
        assert_eq!(
            kind("count"),
            FieldKind::Number {
                integer: true,
                minimum: Some(1.0),
                maximum: Some(9.0),
                default: Some(3.0)
            }
        );
        assert!(
            matches!(kind("size"), FieldKind::Choice { options, .. } if options[1].label == "Large")
        );
        assert!(
            matches!(kind("old"), FieldKind::Choice { options, .. } if options[0].label == "Ex")
        );
        assert!(
            matches!(kind("tags"), FieldKind::Choices { max_items: Some(1), default, .. } if default == ["a"])
        );
    }

    #[test]
    fn a_url_mode_question_gets_no_card() {
        let mut url = asked(json!({}), &[]);
        url.mode = Some("url".into());
        assert_eq!(card("e1", &url, 5), None);
        let mut none = asked(json!({}), &[]);
        none.mode = None;
        assert!(
            card("e1", &none, 5).is_some(),
            "a question with no mode is a form"
        );
    }

    #[test]
    fn an_answer_is_checked_against_the_form() {
        let card = p54();
        let sent = content(
            &card,
            &[
                text("colour", "green"),
                text("note", "from Hive"),
                FieldValue {
                    name: "loud".into(),
                    value: Value_::Boolean(true),
                },
            ],
        )
        .unwrap();
        assert_eq!(
            Value::Object(sent),
            json!({"colour": "green", "note": "from Hive", "loud": true})
        );
        // An empty optional text is left out, not sent empty.
        let sent = content(&card, &[text("colour", "red"), text("note", "  ")]).unwrap();
        assert_eq!(Value::Object(sent), json!({"colour": "red"}));
        for (values, why) in [
            (vec![text("note", "x")], "Colour must be filled in"),
            (vec![text("colour", "")], "Colour must be filled in"),
            (vec![text("colour", "pink")], "no choice pink"),
            (
                vec![text("colour", "red"), text("secret", "x")],
                "no field secret",
            ),
            (
                vec![FieldValue {
                    name: "colour".into(),
                    value: Value_::Number(1.0),
                }],
                "another kind of value",
            ),
        ] {
            let said = content(&card, &values).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn numbers_lengths_and_counts_keep_to_their_limits() {
        let card = card(
            "e1",
            &asked(
                json!({"type": "object", "properties": {
                    "count": {"type": "integer", "minimum": 1, "maximum": 9},
                    "name": {"type": "string", "maxLength": 3},
                    "tags": {"type": "array", "items": {"enum": ["a", "b"]}, "maxItems": 1}}}),
                &[],
            ),
            5,
        )
        .unwrap();
        let number = |n: f64| FieldValue {
            name: "count".into(),
            value: Value_::Number(n),
        };
        assert_eq!(content(&card, &[number(4.0)]).unwrap()["count"], json!(4));
        assert!(
            content(&card, &[number(4.5)])
                .unwrap_err()
                .contains("whole number")
        );
        assert!(
            content(&card, &[number(10.0)])
                .unwrap_err()
                .contains("out of its range")
        );
        assert!(
            content(&card, &[text("name", "long")])
                .unwrap_err()
                .contains("length")
        );
        let tags = |t: &[&str]| FieldValue {
            name: "tags".into(),
            value: Value_::Choices(t.iter().map(|s| (*s).to_owned()).collect()),
        };
        assert_eq!(
            content(&card, &[tags(&["b"])]).unwrap()["tags"],
            json!(["b"])
        );
        assert!(
            content(&card, &[tags(&["a", "b"])])
                .unwrap_err()
                .contains("number of choices")
        );
        assert!(
            content(&card, &[tags(&["c"])])
                .unwrap_err()
                .contains("no choice c")
        );
    }

    /// 7b.35 review finding 5: a text's format is checked, and a required list of choices needs
    /// at least one ticked.
    #[test]
    fn rv5_formats_and_an_empty_required_list_are_refused() {
        let card = card(
            "e1",
            &asked(
                json!({"type": "object", "properties": {
                    "mail": {"type": "string", "format": "email"},
                    "day": {"type": "string", "format": "date"},
                    "when": {"type": "string", "format": "date-time"},
                    "site": {"type": "string", "format": "uri"},
                    "tags": {"type": "array", "items": {"enum": ["a", "b"]}}},
                    "required": ["tags"]}),
                &[],
            ),
            5,
        )
        .unwrap();
        let tags = |t: &[&str]| FieldValue {
            name: "tags".into(),
            value: Value_::Choices(t.iter().map(|s| (*s).to_owned()).collect()),
        };
        assert!(
            content(&card, &[tags(&[])])
                .unwrap_err()
                .contains("must be filled in")
        );
        for (name, bad) in [
            ("mail", "bob"),
            ("day", "tomorrow"),
            ("when", "2026-11-20"),
            ("site", "not a link"),
        ] {
            let said = content(&card, &[tags(&["a"]), text(name, bad)]).unwrap_err();
            assert!(said.contains("is not"), "{name}: {said}");
        }
        let good = content(
            &card,
            &[
                tags(&["a"]),
                text("mail", "bob@example.com"),
                text("day", "2026-11-20"),
                text("when", "2026-11-20T10:30:00Z"),
                text("site", "https://example.com/x"),
            ],
        );
        assert!(good.is_ok(), "{good:?}");
    }

    /// 7b.35 re-review RR1: a time with a character of more than one byte in it is refused,
    /// never a panic on the engine's one task. And a formatted value goes trimmed, an email on a
    /// host with no dot (user@localhost) is one.
    #[test]
    fn rr1_a_wide_character_in_a_time_is_refused_not_a_panic() {
        let card = card(
            "e1",
            &asked(
                json!({"type": "object", "properties": {
                    "when": {"type": "string", "format": "date-time"},
                    "mail": {"type": "string", "format": "email"}}}),
                &[],
            ),
            5,
        )
        .unwrap();
        for wide in [
            "2026-11-20T10:\u{20ac}5",
            "2026-11-20T1\u{ff10}:30",
            "2026-11-20T\u{20ac}",
        ] {
            assert!(content(&card, &[text("when", wide)]).is_err(), "{wide}");
        }
        let sent = content(&card, &[text("mail", " user@localhost ")]).unwrap();
        assert_eq!(sent["mail"], json!("user@localhost"));
    }

    /// 7b.35 third round T1: a formatted value's length is counted as it is sent, trimmed.
    #[test]
    fn t1_a_formatted_value_is_measured_as_sent() {
        let card = card(
            "e1",
            &asked(
                json!({"type": "object", "properties": {
                    "mail": {"type": "string", "format": "email", "minLength": 10}}}),
                &[],
            ),
            5,
        )
        .unwrap();
        assert!(
            content(&card, &[text("mail", "  a@b.co  ")])
                .unwrap_err()
                .contains("length")
        );
    }

    /// 7b.43: an integer past what a float holds exactly is refused, not sent as the nearest
    /// number the cast gives.
    #[test]
    fn a_whole_number_too_large_to_hold_exactly_is_refused() {
        let schema = json!({"type": "object", "properties": {"count": {"type": "integer"}}});
        let card = card("e1", &asked(schema, &[]), 5).unwrap();
        let number = |n: f64| FieldValue {
            name: "count".into(),
            value: Value_::Number(n),
        };
        // 2^53 itself is refused: 2^53 + 1, typed, arrives as it (7b.43 review finding 7).
        for huge in [1e30, -1e30, 9_007_199_254_740_994.0, WHOLE_MAX, -WHOLE_MAX] {
            let refused = content(&card, &[number(huge)]).unwrap_err();
            assert!(refused.contains("out of its range"), "{huge}: {refused}");
        }
        // The largest below it goes as itself, and so does an everyday one.
        assert_eq!(
            content(&card, &[number(WHOLE_MAX - 1.0)]).unwrap()["count"],
            json!(9_007_199_254_740_991_i64)
        );
        assert_eq!(content(&card, &[number(-4.0)]).unwrap()["count"], json!(-4));
    }

    /// 7b.42, item 10: a list's `minItems` counts what is ticked, and a list nobody ticked is left
    /// out, which only a required one may not be. An optional list with a minimum was refused
    /// empty, so its form could not be sent without ticking something.
    #[test]
    fn an_optional_list_with_a_minimum_may_be_left_empty() {
        let schema = |required: &[&str]| {
            json!({"type": "object", "properties": {
                "tags": {"type": "array", "minItems": 2, "items": {"enum": ["a", "b", "c"]}}},
                "required": required})
        };
        let tags = |t: &[&str]| FieldValue {
            name: "tags".into(),
            value: Value_::Choices(t.iter().map(|s| (*s).to_owned()).collect()),
        };
        let optional = card("e1", &asked(schema(&[]), &[]), 5).unwrap();
        assert!(
            !content(&optional, &[tags(&[])])
                .unwrap()
                .contains_key("tags")
        );
        // What is ticked is still counted, and a required list still needs its ticks.
        assert!(
            content(&optional, &[tags(&["a"])])
                .unwrap_err()
                .contains("number of choices")
        );
        assert_eq!(
            content(&optional, &[tags(&["a", "b"])]).unwrap()["tags"],
            json!(["a", "b"])
        );
        let required = card("e1", &asked(schema(&["tags"]), &[]), 5).unwrap();
        assert!(
            content(&required, &[tags(&[])])
                .unwrap_err()
                .contains("must be filled in")
        );
    }
}
