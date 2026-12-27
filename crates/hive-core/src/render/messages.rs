//! The messages the user typed and sent in a session (Phase 7b.7, item 45, decided 2026-10-29):
//! what the composer's Up, List and Down step through. Each is a prompt on the active branch,
//! queued or not. Slash commands are left out (the user's choice), and so are question answers
//! and permission answers (tool results in a reply), a subagent's report and the CLI's own
//! notes, none of which is a prompt item. A message Hive itself sent (an agent's news or request,
//! a usage limit) is listed and marked, so the list can leave it out (7b.51).

use serde::Serialize;
use ts_rs::TS;

use super::{Item, ItemBody};
use crate::agent_runs::FROM_HIVE;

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
    /// Hive sent it, not the user (7b.51); its line is then what it tells, not how it opens.
    pub from_hive: bool,
}

/// What a message of Hive's tells, for its row: each request an agent makes, else its first words
/// after the opening every one shares, an agent named by the start of its id.
fn told(text: &str) -> Option<String> {
    let news = text.split_once("]\n")?.1;
    let mut lines = news.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next()?;
    let (who, rest) = match first.strip_prefix("Agent ") {
        Some(said) => {
            let at = said.find([' ', '\'']).unwrap_or(said.len());
            let id: String = said[..at].chars().take(8).collect();
            (format!("Agent {id}"), &said[at..])
        }
        None => (String::new(), first),
    };
    let mut asked = lines
        .clone()
        .take_while(|l| !l.starts_with("Agent "))
        .filter_map(|l| l.strip_prefix("It asks (request ")?.split_once("): "))
        .map(|(_, what)| what);
    if let Some(what) = asked.next() {
        let more = match asked.count() {
            0 => String::new(),
            n => format!(" (and {n} more)"),
        };
        return Some(format!("{who} asks: {what}{more}"));
    }
    // "Agent x replied:" says more with the reply's first line.
    let after = if first.ends_with(':') {
        lines.next()
    } else {
        None
    };
    Some(format!(
        "{who}{rest}{}",
        after.map_or(String::new(), |l| format!(" {l}"))
    ))
}

/// The line a message Hive itself sent is shown as, `None` for one of the user's.
pub(crate) fn hive_line(text: &str) -> Option<String> {
    text.starts_with(FROM_HIVE)
        .then(|| cut(&told(text).unwrap_or_else(|| text.lines().next().unwrap_or(text).to_owned())))
}

/// `line` cut to [`MESSAGE_LINE_CHARS`], ending in an ellipsis when cut.
fn cut(line: &str) -> String {
    if line.chars().count() <= MESSAGE_LINE_CHARS {
        return line.to_owned();
    }
    let kept: String = line.chars().take(MESSAGE_LINE_CHARS - 1).collect();
    format!("{}\u{2026}", kept.trim_end())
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
    let line = match (&prompt.told, first) {
        (Some(told), _) => told.clone(),
        (None, Some(line)) => cut(line),
        (None, None) => match prompt.attachments.len() {
            1 => "1 attachment".to_owned(),
            n => format!("{n} attachments"),
        },
    };
    Some(UserMessage {
        item: item.id.clone(),
        pos: item.pos,
        line,
        time: item.time.clone(),
        from_hive: prompt.told.is_some(),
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
                told: hive_line(text),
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

    /// 7b.51 (the user's request of 2026-12-26): a message Hive sent is marked, and its row says
    /// what it tells in the texts Hive really sends.
    #[test]
    fn a_message_of_hives_is_marked_and_says_what_it_tells() {
        use crate::agent_runs::{asks_user_text, asks_wait_text, reply_text, told_text};
        let id = "0b1c2d3e-4f50-6172-8394-a5b6c7d8e9f0";
        let row = |news: &str| {
            let m = of(&prompt(&told_text(news), 0, false)).unwrap();
            assert!(m.from_hive);
            m.line
        };
        let one = "\n\nIt asks (request agy-1): Run a command\n{\"command\":\"ls\"}";
        assert_eq!(
            row(&asks_wait_text(id, one)),
            "Agent 0b1c2d3e asks: Run a command"
        );
        let two = format!("{one}\n\nIt asks (request agy-2): Edit a file\n{{}}");
        assert_eq!(
            row(&asks_wait_text(id, &two)),
            "Agent 0b1c2d3e asks: Run a command (and 1 more)"
        );
        assert_eq!(
            row(&reply_text(id, Some("All green.\nMore."), false, 100)),
            "Agent 0b1c2d3e replied: All green."
        );
        assert_eq!(
            row(&reply_text(id, None, true, 100)),
            "Agent 0b1c2d3e's turn failed, with no reason given."
        );
        assert!(row(&asks_user_text(id)).starts_with("Agent 0b1c2d3e waits on the user"));
        // One agent's request is not another's: the news of two agents names the first.
        let both = format!("{}\n\n{}", asks_user_text(id), asks_wait_text("ffff", one));
        assert!(row(&both).starts_with("Agent 0b1c2d3e waits on the user"));
        // The user's own words are the user's, even about such a message.
        let mine = of(&prompt("Why did I get [From Hive, not the user?", 0, false)).unwrap();
        assert!(!mine.from_hive);
        // Cut short, it still has a row.
        let bare = of(&prompt(FROM_HIVE, 0, false)).unwrap();
        assert_eq!((bare.from_hive, bare.line.as_str()), (true, FROM_HIVE));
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
