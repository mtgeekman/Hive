//! Message content as the CLI writes it: content blocks inside `assistant` and `user` lines.
//! The transcript files use the same shapes.
//!
//! Only the fields Hive reads are typed. A block whose `type` is new, or whose fields do not
//! fit, is kept whole as [`ContentBlock::Unknown`] so the rest of the message still parses.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// One content block.
#[derive(Debug, Clone, PartialEq)]
pub enum ContentBlock {
    Text(TextBlock),
    Thinking(ThinkingBlock),
    ToolUse(ToolUseBlock),
    ToolResult(ToolResultBlock),
    Image(ImageBlock),
    Document(DocumentBlock),
    /// Inside a ToolSearch result: a deferred tool the model just loaded.
    ToolReference(ToolReferenceBlock),
    /// The reply went on with another model.
    Fallback(FallbackBlock),
    /// A block type Hive does not model, or a known type whose fields did not fit.
    Unknown(Value),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TextBlock {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ThinkingBlock {
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub thinking: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ToolUseBlock {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ToolResultBlock {
    pub tool_use_id: String,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub content: ToolResultContent,
    #[serde(default, deserialize_with = "crate::json::null_as_default")]
    pub is_error: bool,
}

/// A tool result is a string or a list of blocks (text and images).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum ToolResultContent {
    Text(String),
    Blocks(Vec<ContentBlock>),
}

impl Default for ToolResultContent {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ToolReferenceBlock {
    pub tool_name: String,
}

/// `{"type": "fallback", "from": {"model": ...}, "to": {"model": ...}}`, seen in assistant
/// lines when a model fallback continued a reply (2 sessions in the user's data, 2026-10-19).
/// Either model may be missing; the block still reads.
#[derive(Debug, Clone, PartialEq)]
pub struct FallbackBlock {
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ImageBlock {
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DocumentBlock {
    pub source: Source,
    #[serde(default)]
    pub title: Option<String>,
}

/// The payload of an image or document block: `base64` image data or `text` document data.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Source {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub data: Option<String>,
}

/// A user message's content: plain text, or blocks (tool results, text, attachments).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum UserContent {
    Text(String),
    Blocks(Vec<ContentBlock>),
}

impl<'de> Deserialize<'de> for ContentBlock {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_value(Value::deserialize(deserializer)?))
    }
}

impl ContentBlock {
    fn from_value(value: Value) -> Self {
        let parsed = match value.get("type").and_then(Value::as_str) {
            Some("text") => TextBlock::deserialize(&value).map(Self::Text),
            Some("thinking") => ThinkingBlock::deserialize(&value).map(Self::Thinking),
            Some("tool_use") => ToolUseBlock::deserialize(&value).map(Self::ToolUse),
            Some("tool_result") => ToolResultBlock::deserialize(&value).map(Self::ToolResult),
            Some("image") => ImageBlock::deserialize(&value).map(Self::Image),
            Some("document") => DocumentBlock::deserialize(&value).map(Self::Document),
            Some("tool_reference") => {
                ToolReferenceBlock::deserialize(&value).map(Self::ToolReference)
            }
            Some("fallback") => {
                let model = |side: &str| {
                    value
                        .get(side)
                        .and_then(|s| s.get("model"))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                };
                return Self::Fallback(FallbackBlock {
                    from: model("from"),
                    to: model("to"),
                });
            }
            _ => return Self::Unknown(value),
        };
        parsed.unwrap_or(Self::Unknown(value))
    }

    /// Whether this block, and every block inside it, is a modeled type.
    pub fn is_known(&self) -> bool {
        match self {
            Self::Unknown(_) => false,
            Self::ToolResult(result) => match &result.content {
                ToolResultContent::Text(_) => true,
                ToolResultContent::Blocks(blocks) => blocks.iter().all(Self::is_known),
            },
            _ => true,
        }
    }
}

impl UserContent {
    /// Whether every block is a modeled type.
    pub fn is_known(&self) -> bool {
        match self {
            Self::Text(_) => true,
            Self::Blocks(blocks) => blocks.iter().all(ContentBlock::is_known),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn block(value: Value) -> ContentBlock {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn known_blocks_parse() {
        assert_eq!(
            block(json!({"type": "text", "text": "ok"})),
            ContentBlock::Text(TextBlock { text: "ok".into() })
        );
        let tool = block(json!({
            "type": "tool_use", "id": "toolu_1", "name": "Bash",
            "input": {"command": "ls"}, "caller": {"type": "direct"}
        }));
        let ContentBlock::ToolUse(tool) = tool else {
            panic!("{tool:?}")
        };
        assert_eq!((tool.id.as_str(), tool.name.as_str()), ("toolu_1", "Bash"));
        assert_eq!(tool.input, json!({"command": "ls"}));
        let image = block(json!({
            "type": "image",
            "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}
        }));
        assert!(matches!(image, ContentBlock::Image(ref i) if i.source.kind == "base64"));
    }

    #[test]
    fn tool_results_hold_text_or_blocks() {
        let text = block(json!({
            "type": "tool_result", "tool_use_id": "t", "content": "done", "is_error": false
        }));
        assert!(matches!(
            text,
            ContentBlock::ToolResult(ToolResultBlock { content: ToolResultContent::Text(ref s), .. }) if s == "done"
        ));
        let nested = block(json!({
            "type": "tool_result", "tool_use_id": "t",
            "content": [{"type": "text", "text": "a"}, {"type": "new_kind"}]
        }));
        assert!(
            !nested.is_known(),
            "an unknown block inside a tool result counts"
        );
        let ContentBlock::ToolResult(nested) = nested else {
            panic!()
        };
        assert!(!nested.is_error, "is_error defaults to false");
    }

    #[test]
    fn a_fallback_names_both_models_and_reads_without_them() {
        assert_eq!(
            block(
                json!({"type": "fallback", "from": {"model": "claude-fable-5"}, "to": {"model": "claude-opus-4-8"}})
            ),
            ContentBlock::Fallback(FallbackBlock {
                from: Some("claude-fable-5".into()),
                to: Some("claude-opus-4-8".into())
            })
        );
        let bare = block(json!({"type": "fallback", "to": "not an object"}));
        assert_eq!(
            bare,
            ContentBlock::Fallback(FallbackBlock {
                from: None,
                to: None
            })
        );
        assert!(bare.is_known());
    }

    #[test]
    fn new_types_and_bad_shapes_are_kept_whole() {
        let new = json!({"type": "server_tool_use", "id": "x"});
        assert_eq!(block(new.clone()), ContentBlock::Unknown(new));
        // A text block whose text is not a string.
        let bad = json!({"type": "text", "text": 5});
        assert_eq!(block(bad.clone()), ContentBlock::Unknown(bad));
        let untyped = json!({"text": "no type"});
        assert_eq!(block(untyped.clone()), ContentBlock::Unknown(untyped));
    }

    #[test]
    fn user_content_is_text_or_blocks() {
        let text: UserContent = serde_json::from_value(json!("hi")).unwrap();
        assert_eq!(text, UserContent::Text("hi".into()));
        let blocks: UserContent =
            serde_json::from_value(json!([{"type": "text", "text": "hi"}])).unwrap();
        assert!(blocks.is_known());
    }
}
