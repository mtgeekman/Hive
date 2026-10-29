//! The messages the user typed and sent in a session (Phase 7b.7, item 45, decided 2026-10-29):
//! what the composer's Up, List and Down step through. Each is a prompt on the active branch,
//! queued or not. Slash commands are left out (the user's choice), and so are question answers
//! and permission answers (tool results in a reply), a subagent's report and the CLI's own
//! notes, none of which is a prompt item.

use serde::Serialize;
use ts_rs::TS;

use super::{Item, ItemBody};

/// Characters of a message's first line kept for the list.
pub const MESSAGE_LINE_CHARS: usize = 120;

/// One message the user sent, slim: where it is and how it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UserMessage {
    pub item: String,
    /// The item's file offset, for loading the page that holds it.
    pub pos: u64,
    /// Its first line with text, cut to [`MESSAGE_LINE_CHARS`] (ending in an ellipsis when cut);
    /// for a message of attachments only, how many it carried.
    pub line: String,
    /// When it was written.
    pub time: Option<String>,
}

/// The message an item is, when it is one the user typed and sent.
pub(super) fn of(item: &Item) -> Option<UserMessage> {
    let ItemBody::Prompt(prompt) = &item.body else {
        return None;
    };
    if item.abandoned {
        return None;
    }
    let first = prompt.text.lines().map(str::trim).find(|l| !l.is_empty());
    let line = match first {
        Some(line) if line.chars().count() > MESSAGE_LINE_CHARS => {
            let cut: String = line.chars().take(MESSAGE_LINE_CHARS - 1).collect();
            format!("{}\u{2026}", cut.trim_end())
        }
        Some(line) => line.to_owned(),
        None => match prompt.attachments.len() {
            1 => "1 attachment".to_owned(),
            n => format!("{n} attachments"),
        },
    };
    Some(UserMessage {
        item: item.id.clone(),
        pos: item.pos,
        line,
        time: item.time.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{Notice, Prompt};

    fn prompt(text: &str, attachments: usize, abandoned: bool) -> Item {
        let attachment = crate::render::AttachmentRef {
            kind: "image".into(),
            media_type: Some("image/png".into()),
            title: None,
            source: crate::render::PayloadRef {
                offset: 0,
                len: 0,
                block: 1,
                part: None,
            },
        };
        Item {
            id: "p1".into(),
            pos: 40,
            time: Some("2026-10-29T10:00:00.000Z".into()),
            abandoned,
            body: ItemBody::Prompt(Prompt {
                text: text.into(),
                attachments: vec![attachment; attachments],
                queued: false,
                source: None,
            }),
        }
    }

    #[test]
    fn a_message_is_its_first_line_with_text_cut_to_length() {
        let m = of(&prompt("\n  \n  Fix the rail.\nThen the notes.", 0, false)).unwrap();
        assert_eq!(
            (m.item.as_str(), m.pos, m.line.as_str()),
            ("p1", 40, "Fix the rail.")
        );
        assert_eq!(m.time.as_deref(), Some("2026-10-29T10:00:00.000Z"));
        let long = "x".repeat(MESSAGE_LINE_CHARS + 5);
        let cut = of(&prompt(&long, 0, false)).unwrap().line;
        assert_eq!(cut.chars().count(), MESSAGE_LINE_CHARS);
        assert!(cut.ends_with('\u{2026}'));
        let exact = "y".repeat(MESSAGE_LINE_CHARS);
        assert_eq!(of(&prompt(&exact, 0, false)).unwrap().line, exact);
    }

    #[test]
    fn attachments_alone_say_how_many_and_an_abandoned_prompt_or_a_notice_is_none() {
        assert_eq!(of(&prompt("", 1, false)).unwrap().line, "1 attachment");
        assert_eq!(of(&prompt(" ", 3, false)).unwrap().line, "3 attachments");
        assert_eq!(of(&prompt("Redo it", 0, true)), None);
        let mut notice = prompt("x", 0, false);
        notice.body = ItemBody::Notice(Notice {
            subtype: "api_error".into(),
            level: None,
            text: "x".into(),
            count: 1,
        });
        assert_eq!(of(&notice), None);
    }
}
