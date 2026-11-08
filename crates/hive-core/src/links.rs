//! `hive://` links (Phase 7b.24, item 244): Session History MCP's search hits each carry
//! `hive://session/<session-id>?uuid=<line-uuid>`, later with `machine=` and `project=`. Hive opens
//! the session and scrolls to the line; a session not on this disk gets a card that says so. A
//! link is the user's own click, read here and never followed anywhere else.

use serde::Serialize;
use ts_rs::TS;

use crate::index::Index;

/// The longest link Hive reads: a session id, a line's and a machine's and project's names.
pub const LINK_MAX: usize = 2_048;

/// A `hive://` link, read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HiveLink {
    /// The link as given.
    pub link: String,
    pub session: String,
    /// The line to scroll to (`uuid=`); none opens the session at its end.
    pub uuid: Option<String>,
    /// The machine the session is on (`machine=`), when the link names one.
    pub machine: Option<String>,
    /// The key of the project on this disk that holds the session; none when it is not here.
    pub project: Option<String>,
}

/// Where an item starts, for a jump to the line a link names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinePlace {
    pub item: String,
    pub pos: u64,
}

/// An id as the CLI writes them: letters, digits and dashes (a UUID), at most 64.
fn id_like(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// `%XX` escapes decoded, as a link's query values may carry them; `None` for a bad escape or text
/// that is not UTF-8.
fn decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = text.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Reads `text` as a `hive://session/<id>` link, its query read for `uuid` and `machine` (and
/// anything else let be). What it is not, said in words.
pub fn parse(text: &str) -> Result<HiveLink, String> {
    let text = text.trim();
    if text.len() > LINK_MAX {
        return Err("the link is too long to be one of Hive's".into());
    }
    let rest = text
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("hive://"))
        .map(|_| &text[7..])
        .ok_or_else(|| format!("{text} is not a hive:// link"))?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.split_once('#').map_or(path, |(p, _)| p);
    let session = path
        .strip_prefix("session/")
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| id_like(s))
        .ok_or_else(|| format!("{text} names no session Hive can open"))?;
    let (mut uuid, mut machine) = (None, None);
    for pair in query.split_once('#').map_or(query, |(q, _)| q).split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = decoded(value).filter(|v| !v.is_empty());
        match name {
            // As the CLI writes a line's id, lowercase, whatever case the link has (review 9).
            "uuid" => uuid = value.filter(|v| id_like(v)).map(|v| v.to_ascii_lowercase()),
            "machine" => machine = value.map(|v| v.chars().take(200).collect()),
            _ => {}
        }
    }
    Ok(HiveLink {
        link: text.to_owned(),
        session: session.to_ascii_lowercase(),
        uuid,
        machine,
        project: None,
    })
}

/// A link the user followed, as the UI takes it: read and placed, or what it was and why Hive
/// cannot open it (the UI says so on a card; never nothing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Followed {
    Link { link: HiveLink },
    Refused { text: String, why: String },
}

/// The message a later start hands over for `link` (`open <link>`), and one with none (`show`).
pub const SHOW: &str = "show";

/// What a later start's message asks: `None` to bring the window forward, else the link it
/// followed, read.
pub fn followed(message: &str) -> Option<Followed> {
    let text = message.trim().strip_prefix("open ")?.trim();
    Some(match parse(text) {
        Ok(link) => Followed::Link { link },
        Err(why) => Followed::Refused {
            text: text.chars().take(200).collect(),
            why,
        },
    })
}

/// The `hive://` link among a start's arguments, as Windows passes a followed link (`%1`).
pub fn link_argument(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().skip(1).find(|a| {
        a.get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("hive://"))
    })
}

/// `link` with the project on this disk that holds its session, if one does.
pub fn placed(index: &Index, mut link: HiveLink) -> HiveLink {
    link.project = index
        .projects
        .iter()
        .find(|p| p.sessions.iter().any(|s| s.id == link.session))
        .map(|p| p.key().to_owned());
    link
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_link_reads_its_session_line_and_machine() {
        let link = parse(
            "hive://session/C7A04C03-94ac-458e-ab69-544330ffca02?uuid=5e8c54c5-c9ae-4143-9dac-17ca39e1d3e6&machine=Mini%20Server&project=x",
        )
        .unwrap();
        assert_eq!(link.session, "c7a04c03-94ac-458e-ab69-544330ffca02");
        assert_eq!(
            link.uuid.as_deref(),
            Some("5e8c54c5-c9ae-4143-9dac-17ca39e1d3e6")
        );
        assert_eq!(link.machine.as_deref(), Some("Mini Server"));
        assert_eq!(link.project, None, "placed later, from the index");
        let bare = parse("HIVE://session/abc/").unwrap();
        assert_eq!((bare.session.as_str(), bare.uuid), ("abc", None));
    }

    /// 7b.24 review finding 9: a line's id is matched as the CLI writes it, lowercase, whatever
    /// case the link carries.
    #[test]
    fn a_lines_id_is_read_lowercase() {
        let link = parse("hive://session/abc?uuid=5E8C54C5-C9AE-4143-9DAC-17CA39E1D3E6").unwrap();
        assert_eq!(
            link.uuid.as_deref(),
            Some("5e8c54c5-c9ae-4143-9dac-17ca39e1d3e6")
        );
    }

    #[test]
    fn a_later_starts_message_is_read_as_show_or_a_link() {
        assert_eq!(followed(SHOW), None);
        let Some(Followed::Link { link }) = followed("open hive://session/abc?uuid=u1") else {
            panic!("not a link");
        };
        assert_eq!(
            (link.session.as_str(), link.uuid.as_deref()),
            ("abc", Some("u1"))
        );
        assert!(matches!(
            followed("open https://example.com"),
            Some(Followed::Refused { .. })
        ));
        let args = ["hive-app.exe", "--x", "HIVE://session/abc"].map(String::from);
        assert_eq!(link_argument(args).as_deref(), Some("HIVE://session/abc"));
        assert_eq!(
            link_argument(["hive://session/a"].map(String::from)),
            None,
            "not the program"
        );
    }

    #[test]
    fn what_is_not_a_session_link_is_refused() {
        for bad in [
            "https://claude.ai/x",
            "hive://",
            "hive://session/",
            "hive://project/abc",
            "hive://session/../../x",
            "hive://session/a b",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse(&format!("hive://session/{}", "a".repeat(LINK_MAX))).is_err());
        // A line id that is no id is let go; the session still opens.
        let link = parse("hive://session/abc?uuid=%ZZ&uuid2=1").unwrap();
        assert_eq!(link.uuid, None);
        let link = parse("hive://session/abc?uuid=a/b").unwrap();
        assert_eq!(link.uuid, None);
    }
}
