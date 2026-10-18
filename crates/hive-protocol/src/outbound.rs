//! What Hive writes to the CLI's stdin, one JSON object per line.

use serde_json::{Value, json};

use crate::control::{Answer, Request};

/// One line for the CLI's stdin.
#[derive(Debug, Clone, PartialEq)]
pub enum Outbound {
    /// A user message: starts a turn, or queues behind the running one.
    User(UserInput),
    /// A control request; build it with [`crate::Requests::send`] so the reply can be matched.
    Request {
        request_id: String,
        request: Request,
    },
    /// An answer to a control request from the CLI.
    Answer(Answer),
}

/// A user message as the composer builds it. Slash commands are plain text.
#[derive(Debug, Clone, PartialEq)]
pub struct UserInput {
    pub text: String,
    pub attachments: Vec<Attachment>,
}

/// An attachment, sent as a content block ahead of the text.
#[derive(Debug, Clone, PartialEq)]
pub enum Attachment {
    Image {
        media_type: String,
        data_base64: String,
    },
    /// A text file, sent as a `document` block.
    TextDocument { title: Option<String>, text: String },
}

impl UserInput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            attachments: Vec::new(),
        }
    }

    /// Text alone goes as a string; with attachments, the attachment blocks come first and the
    /// text block last, as recorded.
    fn content(&self) -> Value {
        if self.attachments.is_empty() {
            return json!(self.text);
        }
        let mut blocks: Vec<Value> = self.attachments.iter().map(Attachment::block).collect();
        blocks.push(json!({"type": "text", "text": self.text}));
        Value::Array(blocks)
    }
}

impl Attachment {
    fn block(&self) -> Value {
        match self {
            Self::Image {
                media_type,
                data_base64,
            } => json!({
                "type": "image",
                "source": {"type": "base64", "media_type": media_type, "data": data_base64},
            }),
            Self::TextDocument { title, text } => {
                let mut block = json!({
                    "type": "document",
                    "source": {"type": "text", "media_type": "text/plain", "data": text},
                });
                if let Some(title) = title {
                    block["title"] = json!(title);
                }
                block
            }
        }
    }
}

impl Outbound {
    pub fn to_value(&self) -> Value {
        match self {
            Self::User(input) => json!({
                "type": "user",
                "message": {"role": "user", "content": input.content()},
                "parent_tool_use_id": null,
            }),
            Self::Request {
                request_id,
                request,
            } => json!({
                "type": "control_request",
                "request_id": request_id,
                "request": request.body(),
            }),
            Self::Answer(answer) => answer.to_value(),
        }
    }

    /// The JSON line, without the trailing newline.
    pub fn to_line(&self) -> String {
        self.to_value().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_only_messages_send_a_string() {
        assert_eq!(
            Outbound::User(UserInput::text("Reply with exactly: ok")).to_value(),
            json!({"type": "user",
                   "message": {"role": "user", "content": "Reply with exactly: ok"},
                   "parent_tool_use_id": null})
        );
    }

    #[test]
    fn attachments_go_first_as_recorded() {
        let input = UserInput {
            text: "What is the secret word?".into(),
            attachments: vec![
                Attachment::Image {
                    media_type: "image/png".into(),
                    data_base64: "iVBO".into(),
                },
                Attachment::TextDocument {
                    title: Some("note.txt".into()),
                    text: "The secret word is heliotrope.".into(),
                },
            ],
        };
        assert_eq!(
            Outbound::User(input).to_value()["message"]["content"],
            json!([
                {"type": "image",
                 "source": {"type": "base64", "media_type": "image/png", "data": "iVBO"}},
                {"type": "document",
                 "source": {"type": "text", "media_type": "text/plain",
                            "data": "The secret word is heliotrope."},
                 "title": "note.txt"},
                {"type": "text", "text": "What is the secret word?"}
            ])
        );
    }

    #[test]
    fn requests_carry_their_fields() {
        let line = |request| {
            Outbound::Request {
                request_id: "r".into(),
                request,
            }
            .to_value()["request"]
                .clone()
        };
        assert_eq!(
            line(Request::SetModel {
                model: "sonnet".into()
            }),
            json!({"subtype": "set_model", "model": "sonnet"})
        );
        assert_eq!(
            line(Request::SetPermissionMode {
                mode: "acceptEdits".into()
            }),
            json!({"subtype": "set_permission_mode", "mode": "acceptEdits"})
        );
        assert_eq!(line(Request::Interrupt), json!({"subtype": "interrupt"}));
        assert_eq!(
            line(Request::GetContextUsage),
            json!({"subtype": "get_context_usage"})
        );
        assert!(
            !Outbound::User(UserInput::text("x"))
                .to_line()
                .ends_with('\n')
        );
    }
}
