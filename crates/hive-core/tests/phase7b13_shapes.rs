//! Phase 7b.13, review finding 4. A test binary of its own: the counts are the whole process's, and
//! no other test here reads a line of a changed shape.

use hive_core::transcript::line;

fn count(name: &str) -> u64 {
    hive_protocol::json::changed_shapes()
        .into_iter()
        .find(|(field, _)| *field == name)
        .map_or(0, |(_, n)| n)
}

/// What `no-write` reads goes through the line's own readers, so they count too, or its report would
/// say nothing of the transcripts it read.
#[test]
fn a_transcript_field_of_a_changed_shape_is_counted_and_null_is_not() {
    let text = "a transcript line's text";
    line::parse(br#"{"type":"user","uuid":"u"}"#);
    let before = count(text);
    line::parse(br#"{"type":null}"#);
    assert_eq!(count(text), before, "null is no change");
    line::parse(br#"{"type":5}"#);
    assert_eq!(count(text), before + 1);

    let number = "a transcript line's count";
    let boundary = |tokens: &str| {
        format!(
            r#"{{"type":"system","subtype":"compact_boundary","uuid":"u","compactMetadata":{{"trigger":"auto","postTokens":{tokens}}}}}"#
        )
    };
    let before = count(number);
    line::parse(boundary("12").as_bytes());
    line::parse(boundary("null").as_bytes());
    assert_eq!(count(number), before, "a count, and null, are no change");
    line::parse(boundary("\"many\"").as_bytes());
    assert_eq!(count(number), before + 1);
}
