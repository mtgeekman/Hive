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
    /// The id Hive gives the message. The CLI writes it as the prompt line's `uuid` (and as a
    /// `queued_command`'s `source_uuid`; checked on 2.1.296, 2026-10-20), so the row Hive shows
    /// while the message is on its way finds its line in the transcript.
    pub uuid: Option<String>,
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
    /// A PDF, sent as a `document` block of base64 data (probe p25, 2026-10-20).
    PdfDocument {
        title: Option<String>,
        data_base64: String,
    },
}

impl UserInput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            attachments: Vec::new(),
            uuid: None,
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
            Self::TextDocument { title, text } => document(
                json!({"type": "text", "media_type": "text/plain", "data": text}),
                title.as_deref(),
            ),
            Self::PdfDocument { title, data_base64 } => document(
                json!({"type": "base64", "media_type": "application/pdf", "data": data_base64}),
                title.as_deref(),
            ),
        }
    }
}

fn document(source: Value, title: Option<&str>) -> Value {
    let mut block = json!({"type": "document", "source": source});
    if let Some(title) = title {
        block["title"] = json!(title);
    }
    block
}

impl Outbound {
    pub fn to_value(&self) -> Value {
        match self {
            Self::User(input) => {
                let mut line = json!({
                    "type": "user",
                    "message": {"role": "user", "content": input.content()},
                    "parent_tool_use_id": null,
                });
                if let Some(uuid) = &input.uuid {
                    line["uuid"] = json!(uuid);
                }
                line
            }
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
                Attachment::PdfDocument {
                    title: Some("note.pdf".into()),
                    data_base64: "JVBE".into(),
                },
            ],
            uuid: None,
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
                {"type": "document",
                 "source": {"type": "base64", "media_type": "application/pdf", "data": "JVBE"},
                 "title": "note.pdf"},
                {"type": "text", "text": "What is the secret word?"}
            ])
        );
    }

    #[test]
    fn a_message_carries_the_uuid_hive_gave_it() {
        let mut input = UserInput::text("hi");
        assert!(
            Outbound::User(input.clone())
                .to_value()
                .get("uuid")
                .is_none()
        );
        input.uuid = Some("6f0c2a4e-1111-4222-8333-944455556666".into());
        assert_eq!(
            Outbound::User(input).to_value()["uuid"],
            "6f0c2a4e-1111-4222-8333-944455556666"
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
        // Item 256, as p49 and p50 sent them (2.1.322).
        assert_eq!(
            line(Request::CancelQueued {
                message: "u1".into()
            }),
            json!({"subtype": "cancel_async_message", "message_uuid": "u1"})
        );
        assert_eq!(
            line(Request::SendNow {
                message: "u1".into()
            }),
            json!({"subtype": "interrupt", "send_now": true, "message_uuid": "u1"})
        );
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
