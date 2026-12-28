//! The preview pane as tools for Hive's own `claude` processes (Phase 7b.6, item 34, decided
//! 2026-10-28): a tool server Hive serves over each process's control channel, named in
//! `initialize` (`sdkMcpServers`) and spoken to with `mcp_message` requests carrying JSON-RPC
//! (probe p36 on 2.1.311). This module is the server's words: its tool list and each call's
//! arguments read into a [`PreviewTool`]; the handshake and a call's result are
//! [`crate::host_server`]'s, which the project's server speaks too.
//! The engine routes the calls ([`crate::engine`]); the shell runs them on a page of the project's
//! preview.
//!
//! Since Phase 7b.8 (item 52, decided 2026-10-29) a project's preview holds tabs: each page tool
//! takes an optional `tab` (an id from `list_tabs`; without it, the tab the user sees), and four
//! tools list, open, close and switch them. `switch_tab` changes the tab the user sees, and so
//! does a link on that tab that opens a new window (whoever clicked it) and closing that tab, which
//! shows another; a `navigate` on the tab shown changes its page. A tab `open_tab` opens waits
//! behind the others, and its address asks as `navigate`'s does.
//!
//! Where a session may go (decided 2026-10-28): any http or https address; a local one opens at
//! once, the first visit to any other host asks the user (the engine's site card), and Always
//! allow on a card lets the session go anywhere but the closed sites below. Since 7b.25 (item 251,
//! decided 2026-11-11) a file is an address too: one in the session's own project folder opens at
//! once, any other asks on a card naming its folder (`files in <folder>`), a network share's file
//! asks as its server's host does, and the Claude data directory, the CLI's `~/.claude.json` and
//! the shares of this machine are closed outright ([`close_path`], [`is_closed`]). Every tool acts only on a page on a host the
//! session may open ([`Hosts`], review finding 2). Hosts are read as a browser reads them
//! (WHATWG, the `url` crate), so an address cannot look local here and open elsewhere. A script of the session's own (`run_script`) runs on a local page only: on
//! another host it could send the page's data anywhere, past the host rule. The user's Anthropic
//! sites ([`CLOSED`], decided 2026-10-30) are shut to all of it, whatever the user allowed.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use crate::host_server::{self, Server};

/// The server's name: its tools are `mcp__hive-preview__<tool>`. Not `preview`, which a user's
/// own server could be called, and the CLI keeps servers by name.
pub const SERVER: &str = "hive-preview";

/// The most of a page's text and list `read_page` answers when the call says nothing (7b.35, the
/// user's decision of 2026-11-19: 6,000, down from 20,000).
pub const READ_CHARS: u32 = 6_000;
/// The most `read_page` answers whatever the call asks.
pub const READ_CHARS_MAX: u32 = 100_000;
/// How many of the console's last lines `console` answers when the call says nothing, and each
/// line's most characters (7b.35, the user's values of 2026-11-19); a call may ask for up to what
/// the page keeps, [`CONSOLE_LINES_MAX`] lines of [`CONSOLE_LINE_CHARS_MAX`].
pub const CONSOLE_LINES: u32 = 50;
pub const CONSOLE_LINE_CHARS: u32 = 500;
/// What the shell's keeper holds of a page's console (`CONSOLE_KEEPER` in `preview.rs`).
pub const CONSOLE_LINES_MAX: u32 = 200;
pub const CONSOLE_LINE_CHARS_MAX: u32 = 2_000;

/// The most of a page's text the page script hands over, so an `offset` past a cut can be read:
/// a page longer than this is read only this far, and the answer says so.
pub const PAGE_TEXT_MAX: u32 = 1_000_000;

/// What the server tells the model about itself (MCP's `instructions`): routing only, each tool's
/// rules in its description (7b.35, sub-phase F), and what changes the user's view, which no one
/// tool says (item 77).
const INSTRUCTIONS: &str = "These tools drive the preview pane beside this session in Hive, \
    which the user sees: read_page and screenshot see a page, click and type act on it, and the \
    tab tools hold its tabs. To read a page the user has open, call read_page: no address is \
    needed. A page on a host this session may not act on yet asks the user on a card first. What \
    the user sees changes with switch_tab, a navigate on the tab the user sees, a link on it that \
    opens a new window, or closing it.";

/// How `read_page` reads a page (7b.47, t679, the user's item of 2026-12-05): its visible text
/// (the default, the user's choice of 2026-12-08: an agent asks for markdown), as markdown, as an
/// outline of its headings with a section id and a size each, or one section's markdown. The page
/// script does the reading (`preview_page.js`'s `read`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadHow {
    pub markdown: bool,
    pub outline: bool,
    /// A section's id, from an outline.
    pub section: Option<String>,
}

impl ReadHow {
    /// As the page script takes it.
    pub fn to_json(&self) -> Value {
        json!({
            "format": if self.markdown { "markdown" } else { "text" },
            "outline": self.outline,
            "section": self.section,
        })
    }
}

/// One tool call, its arguments read.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewTool {
    /// No tool of the server's: the engine asking the shell, before a navigate raises a site card,
    /// whether the shell would let the tab go (item 130). `Text` yes, `Error` the refusal.
    MayLeave,
    /// The same before an `open_tab` raises one: whether the project has room for another tab.
    MayOpen,
    Navigate {
        url: String,
    },
    ReadPage {
        max_chars: u32,
        /// A CSS selector: only the first element it matches is read, its text and its links,
        /// buttons and fields (7b.35).
        selector: Option<String>,
        /// Where in the answer's text and list to start, in characters, to continue past a cut.
        offset: u32,
        /// As markdown, an outline or one section (7b.47, t679); the plain text by default.
        how: ReadHow,
    },
    Click {
        target: Target,
    },
    Type {
        target: Target,
        text: String,
        submit: bool,
    },
    Screenshot,
    /// 7b.37 (the user's request of 2026-11-26): the tab's page laid out at a width and height in
    /// CSS pixels, shown scaled to fit the pane, which keeps its size; it stays for the tab until
    /// reset. `None` resets it to the pane's own size.
    Viewport {
        size: Option<(u32, u32)>,
    },
    Console {
        errors_only: bool,
        /// How many of the last lines to answer.
        lines: u32,
        /// The most characters of each.
        line_chars: u32,
    },
    RunScript {
        code: String,
    },
    /// Phase 7b.8: the project's tabs, each its id, title and address, and which one shows.
    ListTabs,
    /// A new tab at `url`, behind the others: the user's view stays where it is.
    OpenTab {
        url: String,
    },
    CloseTab {
        tab: u32,
    },
    /// Shows tab `tab` to the user.
    SwitchTab {
        tab: u32,
    },
}

/// A call as read: its tool, and the tab it names (Phase 7b.8), if it names one; without, the tab
/// that shows. The tab tools carry their tab in the tool and name none here.
#[derive(Debug, Clone, PartialEq)]
pub struct Aimed {
    pub tab: Option<u32>,
    pub tool: PreviewTool,
}

impl PreviewTool {
    /// Whether the call reads or acts on a page that is there, rather than opening one or handling
    /// the tabs (item 150).
    pub fn acts_on_a_page(&self) -> bool {
        matches!(
            self,
            Self::ReadPage { .. }
                | Self::Click { .. }
                | Self::Type { .. }
                | Self::Screenshot
                | Self::Console { .. }
                | Self::RunScript { .. }
                | Self::Viewport { .. }
        )
    }
}

/// The element a click or a typing goes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A ref `read_page` gave.
    Ref(u32),
    Selector(String),
    /// CSS pixels from the top left of what the page shows (as scrolled), as `elementFromPoint`
    /// reads them.
    Point {
        x: f64,
        y: f64,
    },
}

/// What the shell's run of a call came to.
pub use crate::host_server::Outcome;
/// A tool call's reply, from what its run came to.
pub use crate::host_server::result;

/// What the server makes of one JSON-RPC message.
pub type Handled = host_server::Handled<Aimed>;

const PREVIEW: Server<'static, Aimed> = Server {
    name: SERVER,
    instructions: INSTRUCTIONS,
    tools: &tools,
    read: &aimed,
};

/// Reads one message from the CLI.
pub fn handle(message: &Value) -> Handled {
    host_server::handle(message, &PREVIEW)
}

/// The server's tools as a Codex session takes them, one `dynamicTools` namespace (7b.30).
pub fn codex_tools() -> Value {
    // The server's own instructions fit Codex's limit and hold for either engine.
    host_server::codex_namespace(&PREVIEW, INSTRUCTIONS)
}

/// A side of a page size `viewport` takes, in CSS pixels: a phone's narrowest to a large screen's.
pub const VIEWPORT_SIDES: std::ops::RangeInclusive<u32> = 240..=3840;

/// Reads a call's tab and arguments, or says what is wrong with them.
fn aimed(name: &str, args: &Value) -> Result<Aimed, String> {
    let tool = tool(name, args)?;
    let tab = match &tool {
        PreviewTool::ListTabs
        | PreviewTool::OpenTab { .. }
        | PreviewTool::CloseTab { .. }
        | PreviewTool::SwitchTab { .. } => None,
        _ => match args.get("tab") {
            None | Some(Value::Null) => None,
            Some(_) => Some(tab_id(args)?),
        },
    };
    Ok(Aimed { tab, tool })
}

/// The `tab` a call names: a tab's id, from list_tabs.
fn tab_id(args: &Value) -> Result<u32, String> {
    args.get("tab")
        .and_then(Value::as_u64)
        .and_then(|t| u32::try_from(t).ok())
        .ok_or_else(|| "a tab is the id list_tabs gave".to_owned())
}

/// Reads a call's arguments, or says what is wrong with them.
fn tool(name: &str, args: &Value) -> Result<PreviewTool, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
    Ok(match name {
        "navigate" => {
            let url = text("url").ok_or("navigate needs a url")?;
            PreviewTool::Navigate {
                url: kept_address(url)?,
            }
        }
        "read_page" => PreviewTool::ReadPage {
            max_chars: match args.get("max_chars") {
                None | Some(Value::Null) => READ_CHARS,
                Some(n) => n
                    .as_u64()
                    .filter(|&n| n > 0)
                    .ok_or("max_chars is a whole number above 0")?
                    .min(u64::from(READ_CHARS_MAX)) as u32,
            },
            selector: match args.get("selector") {
                None | Some(Value::Null) => None,
                Some(s) => Some(
                    s.as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or("a selector is a CSS selector, as text")?
                        .to_owned(),
                ),
            },
            offset: match args.get("offset") {
                None | Some(Value::Null) => 0,
                Some(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or(
                    "offset is a whole number, the character a cut read said to go on from",
                )?,
            },
            how: read_how(args)?,
        },
        "click" => PreviewTool::Click {
            target: target(args)?,
        },
        "type" => PreviewTool::Type {
            target: target(args)?,
            text: text("text")
                .ok_or("type needs the text to type")?
                .to_owned(),
            submit: flag("submit"),
        },
        "screenshot" => PreviewTool::Screenshot,
        "viewport" => {
            let side = |key: &str| match args.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(n) => n
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| VIEWPORT_SIDES.contains(n))
                    .map(Some)
                    .ok_or_else(|| {
                        format!(
                            "{key} is a whole number of CSS pixels from {} to {}",
                            VIEWPORT_SIDES.start(),
                            VIEWPORT_SIDES.end()
                        )
                    }),
            };
            match (side("width")?, side("height")?) {
                (Some(width), Some(height)) => PreviewTool::Viewport {
                    size: Some((width, height)),
                },
                (None, None) => PreviewTool::Viewport { size: None },
                _ => return Err("viewport needs both width and height, or neither to reset".into()),
            }
        }
        "console" => {
            let count = |key: &str, default: u32, max: u32| match args.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(n) => n
                    .as_u64()
                    .filter(|&n| n > 0)
                    .map(|n| n.min(u64::from(max)) as u32)
                    .ok_or(format!("{key} is a whole number above 0")),
            };
            PreviewTool::Console {
                errors_only: flag("errors_only"),
                lines: count("lines", CONSOLE_LINES, CONSOLE_LINES_MAX)?,
                line_chars: count("line_chars", CONSOLE_LINE_CHARS, CONSOLE_LINE_CHARS_MAX)?,
            }
        }
        "run_script" => PreviewTool::RunScript {
            code: text("code")
                .ok_or("run_script needs the code to run")?
                .to_owned(),
        },
        "list_tabs" => PreviewTool::ListTabs,
        "open_tab" => {
            let url = text("url").ok_or("open_tab needs a url")?;
            PreviewTool::OpenTab {
                url: kept_address(url)?,
            }
        }
        "close_tab" => PreviewTool::CloseTab { tab: tab_id(args)? },
        "switch_tab" => PreviewTool::SwitchTab { tab: tab_id(args)? },
        other => return Err(format!("Hive's preview server has no tool {other}")),
    })
}

/// `read_page`'s `format`, `outline` and `section` (7b.47, t679). An outline and a section are
/// asked apart, and a section is the whole page's, so it takes no selector.
fn read_how(args: &Value) -> Result<ReadHow, String> {
    let markdown = match args.get("format") {
        None | Some(Value::Null) => false,
        Some(f) => match f.as_str() {
            Some("text") => false,
            Some("markdown") => true,
            _ => return Err("format is \"text\" or \"markdown\"".into()),
        },
    };
    let outline = match args.get("outline") {
        None | Some(Value::Null) => false,
        Some(o) => o.as_bool().ok_or("outline is true or false")?,
    };
    let section = match args.get("section") {
        None | Some(Value::Null) => None,
        Some(s) => Some(
            s.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("a section is its id from an outline, as text")?
                .to_owned(),
        ),
    };
    if outline && section.is_some() {
        return Err("ask for the outline or a section, not both".into());
    }
    if section.is_some() && args.get("selector").is_some_and(|s| !s.is_null()) {
        return Err("a section is the whole page's: leave the selector out".into());
    }
    Ok(ReadHow {
        markdown,
        outline,
        section,
    })
}

/// `read_page`'s answer from what the page script's `read` gave (`url`, `title`, `text` as far as
/// the read needs it, `length`, the whole text's in characters, and `items`, one line each): the
/// address and title,
/// then the text and the list of links, buttons and fields as one run of characters, of which
/// `max_chars` from `offset` are answered (7b.35). A cut says the offset that goes on, and a
/// continued answer where it starts, so the model reads on without reading again from the top.
pub fn read_answer(
    read: &Value,
    selector: Option<&str>,
    max_chars: u32,
    offset: u32,
    how: &ReadHow,
) -> String {
    let text = |key: &str| read[key].as_str().unwrap_or_default();
    let mut head = format!("Address: {}\nTitle: {}", text("url"), text("title"));
    if let Some(selector) = selector {
        head += &format!("\nPart read: the first element matching {selector}");
    }
    // What the text is (7b.47, t679).
    if how.outline {
        head += "\nThe page's headings: read one with section and its id";
    } else if let Some(id) = &how.section {
        let named = read["section"]["text"].as_str().unwrap_or_default();
        head += &format!("\nSection {id} ({named}), as markdown");
    } else if how.markdown {
        head += "\nAs markdown";
    }
    // The script hands over the text only as far as the read needs it, and its whole length
    // (7b.35 review finding 6): the run is the whole text, as far as PAGE_TEXT_MAX, then the list.
    let handed = text("text");
    let have = handed.chars().count();
    let whole = read["length"]
        .as_u64()
        .map_or(have, |n| n as usize)
        .max(have);
    let kept = whole.min(PAGE_TEXT_MAX as usize);
    let mut tail = String::new();
    if whole > kept {
        tail += &format!(
            "\n[the page's text runs past {PAGE_TEXT_MAX} characters; the rest is not read]"
        );
    }
    let items: Vec<&str> = read["items"]
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if items.is_empty() {
        tail += "\n\nNo links, buttons or fields.";
    } else {
        tail += "\n\nLinks, buttons and fields (ref, kind, name):\n";
        tail += &items.join("\n");
    }
    let total = kept + tail.chars().count();
    // What the script handed over: the text as far as it went, and the rest of the run once the
    // whole text is there.
    let mut body: String = handed.chars().take(kept).collect();
    if have >= kept {
        body += &tail;
    }
    let start = offset as usize;
    if start > 0 && start >= total {
        return format!("{head}\n\nNothing past character {offset}: this read ends at {total}.");
    }
    let end = total.min(start + max_chars as usize);
    let part: String = body.chars().skip(start).take(end - start).collect();
    let mut out = head;
    if start > 0 {
        out += &format!("\n[from character {start}]");
    }
    out += "\n\n";
    out += &part;
    if end < total {
        out +=
            &format!("\n[cut at character {end} of {total}: read_page with offset {end} goes on]");
    }
    out
}

/// `console`'s answer from the page's kept lines (`None` when it kept none: it loaded before Hive
/// watched it): the last `lines` of them, each cut to `line_chars` (7b.35), saying how many came
/// before when some are left out.
pub fn console_answer(kept: Option<&[String]>, lines: u32, line_chars: u32) -> String {
    let Some(kept) = kept else {
        return "The page has kept no console lines (it loaded before Hive watched it).".into();
    };
    if kept.is_empty() {
        return "Nothing in the console since the page loaded.".into();
    }
    let skip = kept.len().saturating_sub(lines as usize);
    let mut out = String::new();
    if skip > 0 {
        out += &format!("[{skip} earlier lines left out; lines asks for more]\n");
    }
    let shown: Vec<String> = kept[skip..]
        .iter()
        .map(|line| {
            let chars = line.chars().count();
            if chars > line_chars as usize {
                let head: String = line.chars().take(line_chars as usize).collect();
                format!("{head} [cut at {line_chars} of {chars} characters]")
            } else {
                line.clone()
            }
        })
        .collect();
    out += &shown.join("\n");
    out
}

/// The element a call names: one of a ref, a selector, or a point.
fn target(args: &Value) -> Result<Target, String> {
    let reference = args.get("ref").filter(|v| !v.is_null());
    let selector = args.get("selector").and_then(Value::as_str);
    let point = (args.get("x"), args.get("y"));
    let given = [
        reference.is_some(),
        selector.is_some(),
        point.0.is_some() || point.1.is_some(),
    ];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err(
            "name the element one way: a ref from read_page, a CSS selector, or x and y".into(),
        );
    }
    if let Some(r) = reference {
        let r = r
            .as_u64()
            .and_then(|r| u32::try_from(r).ok())
            .ok_or("a ref is the number read_page gave")?;
        return Ok(Target::Ref(r));
    }
    if let Some(s) = selector {
        return Ok(Target::Selector(s.to_owned()));
    }
    match (
        point.0.and_then(Value::as_f64),
        point.1.and_then(Value::as_f64),
    ) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0 => {
            Ok(Target::Point { x, y })
        }
        _ => Err("x and y are both numbers, 0 or more".into()),
    }
}

/// What the user or a session gave the preview, read as the address the browser loads: an http or
/// https address with a host and no spaces, or a file (item 251, decided with the user
/// 2026-11-10), as a `file:` address, a path on one of this machine's drives (`F:\jobs\a.html`) or
/// a path on a network share (`\\server\share\a.html`). A path's `%`, `#` and `?` are its own
/// characters, not an address's escapes, fragment or query.
pub fn preview_address(address: &str) -> Result<url::Url, String> {
    let text = address.trim();
    let lower = text.to_ascii_lowercase();
    let path = |p: &str| {
        p.replace('%', "%25")
            .replace('#', "%23")
            .replace('?', "%3F")
            .replace('\\', "/")
    };
    let web = lower.starts_with("http://") || lower.starts_with("https://");
    let as_url = if web || lower.starts_with("file:") {
        text.to_owned()
    } else if is_drive_path(text) {
        format!("file:///{}", path(text))
    } else if let Some(share) = text.strip_prefix("\\\\") {
        format!("file://{}", path(share))
    } else {
        return Err(format!(
            "{text} is not an http or https address or a file the preview can open"
        ));
    };
    let parsed = url::Url::parse(&as_url)
        .map_err(|e| format!("{text} is not an address the preview can open: {e}"))?;
    let fits = match parsed.scheme() {
        "http" | "https" => parsed.host_str().is_some() && !text.contains(char::is_whitespace),
        // A file's path names something past the drive or the share, and climbs nowhere by an
        // encoded separator (`..%5C`, 7b.25 re-review RR3): the url crate keeps one as part of a
        // name, and the folder rules below would read the path as inside where it is not.
        // It also names a share's server or a drive (7b.42): with neither (extra slashes, or
        // `localhost` as the server, which the url crate drops) there is no host to ask a card
        // for and no path the closed folders can be checked against.
        "file" => {
            let path = parsed.path().to_ascii_lowercase();
            path.trim_matches('/').contains(|c| c != ':' && c != '/')
                && !path.contains("%5c")
                && !path.contains("%2f")
                && (parsed.host_str().is_some_and(|h| !h.is_empty())
                    || on_a_drive(&path)
                    || rooted_off_windows(&parsed))
        }
        _ => false,
    };
    if !fits {
        return Err(format!(
            "{text} is not an http or https address or a file the preview can open"
        ));
    }
    Ok(parsed)
}

/// Whether a file address with no server names a file where there are no drives: off Windows a
/// rooted path is a whole one, and the closed folders are checked against it as they were
/// before 7b.42 (whose drive rule closed every such file in CI's Linux run of core's tests,
/// 2026-12-01). On Windows a path with no drive is no place, and this answers no.
fn rooted_off_windows(parsed: &url::Url) -> bool {
    std::env::consts::OS != "windows" && parsed.to_file_path().is_ok()
}

/// Whether a file address's path is on a drive: `/c:` alone or `/c:/...`.
fn on_a_drive(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 3
        && b[0] == b'/'
        && b[1].is_ascii_alphabetic()
        && b[2] == b':'
        && b.get(3).is_none_or(|&c| c == b'/')
}

/// Whether `text` starts with a drive: a letter, a colon and a slash either way.
pub(crate) fn is_drive_path(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

/// An address as a tab keeps it: an http or https one as given (trimmed), a file as the `file:`
/// address the browser loads, so a path and the page's own report of it are the same address.
pub fn kept_address(address: &str) -> Result<String, String> {
    let parsed = preview_address(address)?;
    Ok(if parsed.scheme() == "file" {
        parsed.to_string()
    } else {
        address.trim().to_owned()
    })
}

/// How a folder of files on this machine's drives is named among a session's allowed hosts and on
/// its site card (7b.25 review, decided with the user 2026-11-11): `files in c:/users/me/pages`.
/// Allowed, it lets the session into that folder and every folder below it.
pub const FILES_IN: &str = "files in ";

/// A folder as the hosts compare it: forward slashes, lowercase (Windows reads paths so), no
/// trailing slash.
fn folder_key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// The allowed-host name of the files in `folder` and below: a session's own project folder is
/// one from its start.
pub fn files_host(folder: &Path) -> String {
    format!("{FILES_IN}{}", folder_key(&folder.to_string_lossy()))
}

/// The folder key of a file on this machine's drives, or `None` for any other address.
/// A file's path as a key. Off Windows the url crate reads `file:///C:/x` as the rooted path
/// `/C:/x`: the drive is the name, so the slash before it goes. `file_folder` and `is_closed` read
/// a path the same way through this (CI's check:rust on Linux, 2026-11-11: `is_closed` kept the
/// slash, so a closed `z:/...` never held `/z:/...`).
fn path_key(path: &Path) -> String {
    let text = folder_key(&path.to_string_lossy());
    match text.strip_prefix('/') {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.to_owned(),
        _ => text,
    }
}

fn file_folder(parsed: &url::Url) -> Option<String> {
    if parsed.scheme() != "file" || parsed.host_str().is_some_and(|h| !h.is_empty()) {
        return None;
    }
    let text = path_key(&parsed.to_file_path().ok()?);
    Some(
        text.rsplit_once('/')
            .map_or(text.clone(), |(folder, _)| folder.to_owned()),
    )
}

/// Whether `folder` is `key` or a folder below it.
fn within(folder: &str, key: &str) -> bool {
    folder == key
        || folder
            .strip_prefix(key)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The folders and files no session's preview tools open, whatever the user allowed: the Claude
/// data directory, where the CLI keeps its credentials, settings and transcripts, and the CLI's
/// own config file beside it (7b.25 review and re-review RR2, decided with the user 2026-11-11).
/// Each is kept as written and as Windows resolves it, so another spelling of it (an 8.3 short
/// name, a junction) is closed too (re-review RR1). `State::open` closes the ones it reads; the
/// list only grows.
static CLOSED_FOLDERS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// `path` as Windows resolves it (links, junctions and short names followed), as a key; for a
/// file not there yet, its folder resolved and its name. `None` when neither resolves.
pub(crate) fn resolved_key(path: &Path) -> Option<String> {
    let resolved = std::fs::canonicalize(path).ok().or_else(|| {
        let folder = std::fs::canonicalize(path.parent()?).ok()?;
        Some(folder.join(path.file_name()?))
    })?;
    let text = resolved.to_string_lossy();
    // Windows answers a verbatim path: `\\?\C:\...`, or `\\?\UNC\server\...` for a share.
    let text = text
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .unwrap_or_else(|| text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned());
    Some(folder_key(&text))
}

/// Closes `path`, a folder and all below it or one file, to every session's preview tools (see
/// [`CLOSED_FOLDERS`]).
pub fn close_path(path: &Path) {
    let keys = [
        Some(folder_key(&path.to_string_lossy())),
        resolved_key(path),
    ];
    let mut closed = CLOSED_FOLDERS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for key in keys.into_iter().flatten() {
        if !closed.contains(&key) {
            closed.push(key);
        }
    }
}

/// Whether a share's server is this machine itself (re-review RR1): its loopback address, or its
/// own name, through which an admin share (`c$`) reaches its drives past the folder rules.
fn this_machine(server: &str) -> bool {
    let server = server.trim_end_matches('.').to_ascii_lowercase();
    let own = std::env::var("COMPUTERNAME")
        .ok()
        .is_some_and(|name| name.eq_ignore_ascii_case(&server));
    // The url crate writes the IPv4-mapped loopback as `[::ffff:7f00:1]` (third round).
    own || server == "localhost"
        || server.starts_with("127.")
        || server == "[::1]"
        || server.starts_with("[::ffff:7f")
}

/// Whether a path key (`folder_key`'s form) is on a share of this machine: a drive path that
/// resolves to one (a drive mapped to `\\127.0.0.1\c$`, a link to it) reaches its drives past
/// the folder rules (third round).
fn on_this_machine(key: &str) -> bool {
    key.strip_prefix("//")
        .and_then(|rest| rest.split('/').next())
        .is_some_and(this_machine)
}

/// The host an address opens, as the browser reads it (lowercase; an IPv6 address in brackets):
/// a web address's, a network share's server, or for a file on this machine's drives the folder
/// it is in, as `files in <folder>`. `None` for an address the preview cannot open.
pub fn host(address: &str) -> Option<String> {
    let parsed = preview_address(address).ok()?;
    if let Some(folder) = file_folder(&parsed) {
        return Some(format!("{FILES_IN}{folder}"));
    }
    parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .map(str::to_owned)
}

/// Whether an address is on this machine, where a session may go without asking: localhost, a
/// name under `.localhost`, 127.0.0.1 or `[::1]`. A file is not (7b.25 review, decided with the
/// user 2026-11-11): one in the session's own project folder is allowed from its start, any other
/// asks on a card, and a network share's file is on its server.
pub fn is_local(address: &str) -> bool {
    match preview_address(address) {
        Ok(parsed) if parsed.scheme() == "file" => false,
        Ok(_) => host(address).is_some_and(|h| {
            let h = h.trim_end_matches('.');
            h == "localhost" || h.ends_with(".localhost") || h == "127.0.0.1" || h == "[::1]"
        }),
        Err(_) => false,
    }
}

/// The address a page is judged by: a `blob:` page has no host of its own, and is on the site that
/// made it (item 93).
pub fn page_address(address: &str) -> &str {
    address.strip_prefix("blob:").unwrap_or(address)
}

/// The sites no session's preview tools act on, or any name under them (decided 2026-10-30, spec
/// pillar 3): the user's Anthropic account signs in on them, a sign-in stays in the pane's WebView2
/// profile, and a session there could act as the user across the whole account. No card asks, and
/// Always allow does not reach them. The user may still browse them in the pane. The tools that
/// open a page name each of them to the model.
pub const CLOSED: &[&str] = &["claude.ai", "claude.com", "anthropic.com"];

/// The hosts of Hive's own window, as Tauri serves it on Windows: its page, its IPC and its
/// assets. They are closed as [`CLOSED`] is (7b.42): each is a name under `.localhost`, which a
/// session would otherwise open without asking. A session is told why in other words, and the
/// tools do not name them: no model has cause to go there.
pub const OWN: &[&str] = &["tauri.localhost", "ipc.localhost", "asset.localhost"];

/// Every host closed to a session's preview tools, for the page's own check of where it is.
pub fn closed_hosts() -> Vec<&'static str> {
    CLOSED.iter().chain(OWN).copied().collect()
}

/// Whether `host` is `site` or a name under it.
fn on_site(host: &str, site: &str) -> bool {
    host == site
        || host
            .strip_suffix(site)
            .is_some_and(|name| name.ends_with('.'))
}

/// Whether `host`, as [`host`] reads one, is a closed site or a name under one.
fn closed_host(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    CLOSED.iter().chain(OWN).any(|site| on_site(host, site))
}

/// What [`Hosts::refuses`] names in place of a host for a file page at no drive and no server.
const NOWHERE: &str = "a file at no drive and no server";

/// Whether `address` is a file's that [`preview_address`] does not take.
fn nowhere(address: &str) -> bool {
    address.trim().to_ascii_lowercase().starts_with("file:") && preview_address(address).is_err()
}

/// Whether a page at `address` is on a closed site.
pub fn is_closed(address: &str) -> bool {
    let Ok(parsed) = preview_address(address) else {
        // A file address the preview does not open (no drive, no server) names nothing the
        // closed folders can be checked against: closed, not open (7b.42 review finding 9).
        return nowhere(address);
    };
    if parsed.scheme() == "file" {
        if let Some(server) = parsed.host_str().filter(|h| !h.is_empty()) {
            return this_machine(server);
        }
        let Ok(path) = parsed.to_file_path() else {
            return false;
        };
        // The file as written and as Windows resolves it: either inside a closed path closes it.
        let keys = [Some(path_key(&path)), resolved_key(&path)];
        let closed = CLOSED_FOLDERS
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        return keys
            .iter()
            .flatten()
            .any(|file| on_this_machine(file) || closed.iter().any(|key| within(file, key)));
    }
    host(address).is_some_and(|h| closed_host(&h))
}

/// The hosts a session's preview tools may act on (7b.6 review finding 2, decided 2026-10-28):
/// a page on this machine always; elsewhere a host the user allowed on a site card, or any host
/// once the user chose Always allow for the session; never a closed site ([`CLOSED`]), whatever
/// the user allowed. Each call carries them, and the shell checks
/// the page against them in the page itself, so a click, a form or a script that took the page
/// elsewhere gives the session nothing there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hosts {
    Any,
    Only(BTreeSet<String>),
}

impl Hosts {
    /// Whether the session may open or act on a page at `address`.
    pub fn allows(&self, address: &str) -> bool {
        let file = preview_address(address).ok().as_ref().and_then(file_folder);
        !is_closed(address)
            && (is_local(address)
                || match self {
                    Self::Any => true,
                    // A file: in an allowed folder or one below it.
                    Self::Only(hosts) => match &file {
                        Some(folder) => hosts.iter().any(|h| {
                            h.strip_prefix(FILES_IN)
                                .is_some_and(|key| within(folder, key))
                        }),
                        None => host(address).is_some_and(|h| hosts.contains(&h)),
                    },
                })
    }

    /// The host of a page at `address` the session may not act on, or `None` when it may, or when
    /// the address (for a `blob:` page, the one that made it: `page_address`) is not http or
    /// https: the shell's check of the page's address as WebView2 holds it, before and after each
    /// call, which no script of the page can reach (7b.6 re-review RR1). WebView2 says a failed
    /// load's own address for its error page, so an error page for a host the session may not
    /// open is refused too.
    pub fn refuses(&self, address: &str) -> Option<String> {
        let address = page_address(address);
        let Some(host) = host(address) else {
            // A file page at an address the preview does not open, which a file page's own
            // link can still reach: refused, whatever the session was allowed (7b.42 review
            // finding 9).
            return nowhere(address).then(|| NOWHERE.to_owned());
        };
        (!self.allows(address)).then_some(host)
    }

    /// What a session is told when it may not act on a page at `address`, or `None` when it
    /// may: [`Hosts::refuses`], worded from the address, so a closed file is said to be closed
    /// and not to be asked about (7b.43).
    pub fn refusal(&self, address: &str) -> Option<String> {
        let host = self.refuses(address)?;
        Some(closed_said(page_address(address), &host))
    }

    /// The hosts as the page script takes them: `None` for any.
    pub fn listed(&self) -> Option<Vec<&str>> {
        match self {
            Self::Any => None,
            Self::Only(hosts) => Some(hosts.iter().map(String::as_str).collect()),
        }
    }
}

/// What a session is told of a closed address it asked to open ([`is_closed`]), whose host is
/// `host`. A closed file is told as one (7b.43): [`blocked`] knows a host only, and said of a
/// closed folder that the user would be asked, which no card ever does.
pub fn closed_said(address: &str, host: &str) -> String {
    // By the address, which says what the host alone cannot: that it is a file's, and closed
    // however it was spelled (a link, a short name, a drive that is this machine's own share).
    let file = preview_address(address).is_ok_and(|parsed| parsed.scheme() == "file");
    if file && is_closed(address) {
        return format!(
            "{host} is closed to the preview tools: it is data no session opens (Claude's, Codex's, \
             Antigravity's or Hive's own), or a share of this machine itself, so no session may open it, and the user cannot \
             allow it."
        );
    }
    blocked(host)
}

/// What a session is told of a page on a host it may not open.
pub fn blocked(host: &str) -> String {
    if host == NOWHERE {
        return "The preview's page is a file whose address names no drive and no server, which \
                no session may act on. Open the file by its whole path with navigate."
            .to_owned();
    }
    // A folder of files, or a share's server that is this machine itself: closed ones are said
    // to be closed here too (7b.43 review finding 6), since the page checks, which know only
    // the host, told a session the user would be asked about a folder no card opens.
    let closed_file = || {
        format!(
            "{host} is closed to the preview tools: it is data no session opens (Claude's, Codex's, \
             Antigravity's or Hive's own), or a share of this machine itself, so no session may open it, and the user cannot \
             allow it."
        )
    };
    if let Some(folder) = host.strip_prefix(FILES_IN) {
        let closed = CLOSED_FOLDERS
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if closed.iter().any(|key| within(folder, key)) {
            return closed_file();
        }
        return format!(
            "The preview's page is in {host}, which this session may not open without the \
             user's leave: call navigate with the file's path, and the user is asked."
        );
    }
    // The page script says a host with its port.
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    if OWN
        .iter()
        .any(|site| on_site(name.trim_end_matches('.'), site))
    {
        return format!(
            "{host} is closed to the preview tools: it is Hive's own page, which no session may \
             open, and the user cannot allow it."
        );
    }
    if closed_host(name) {
        return format!(
            "{host} is closed to the preview tools: it is where the user's Anthropic account signs \
             in, so no session may act there, and the user cannot allow it. Give the user the page \
             as a link in your reply, and they can open it themselves."
        );
    }
    format!(
        "The preview's page is on {host}, which this session may not open without the user's \
         leave: call navigate with the page's address, and the user is asked."
    )
}

/// The tools, as `tools/list` answers them.
pub(crate) fn tools() -> Value {
    let element = json!({
        "ref": {"type": "integer", "description": "The element's ref, from read_page."},
        "selector": {"type": "string", "description": "A CSS selector; its first match."},
        "x": {"type": "number", "description": "CSS pixels from the left edge of what the page shows (as scrolled); the screenshot says how its picture's pixels meet them."},
        "y": {"type": "number", "description": "CSS pixels from the top edge of what the page shows (as scrolled)."},
    });
    let with = |extra: Value| {
        let mut props = element.clone();
        props
            .as_object_mut()
            .expect("an object")
            .extend(extra.as_object().expect("an object").clone());
        props
    };
    let tab = json!({"type": "integer", "description": "A tab's id, from list_tabs; without it, the tab the user sees."});
    let mut list = json!([
        {
            "name": "navigate",
            "description": "Open an http or https address, or a file, in this project's preview \
                page, beside the session in Hive, and wait for it to load (up to 30 s). Answers the \
                address it ended at and the page's title. A local address (localhost, 127.0.0.1, \
                [::1], *.localhost) or a file in this session's project folder (a path such as \
                C:\\project\\index.html, or a file:// address) opens at once; the first visit to any \
                other host, a file's folder elsewhere and a network share's server included, asks \
                the user. Claude's own data folder is refused. \
                claude.ai, claude.com and anthropic.com are refused: give the user a link. A tab \
                on one of them stays as it is: open_tab opens another page.",
            "inputSchema": {
                "type": "object",
                "properties": {"url": {"type": "string", "description": "The address, or the file's path, to open."}},
                "required": ["url"],
            },
        },
        {
            "name": "read_page",
            "description": "The preview page's address, title and visible text, then its links, \
                buttons and fields, each with a ref for click and type that lasts until the page \
                loads again. A cut answer names the offset to go on from. For a long page, \
                outline gives its headings with section ids to read one by.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_chars": {
                        "type": "integer",
                        "description": format!("The most to answer (default {READ_CHARS}, at most {READ_CHARS_MAX})."),
                    },
                    "selector": {"type": "string", "description": "Read only the first element this CSS selector matches."},
                    "offset": {"type": "integer", "description": "Where to go on from."},
                    "format": {"type": "string", "enum": ["text", "markdown"], "description": "markdown keeps headings, links, lists, tables and code."},
                    "outline": {"type": "boolean", "description": "Only the headings, each with its section id and size."},
                    "section": {"type": "string", "description": "One section's markdown, by its id."},
                },
            },
        },
        {
            "name": "click",
            "description": "Click an element of the preview page: by its ref from read_page, by \
                CSS selector, or at a point. The click comes from a script (an untrusted event), \
                which most pages take.",
            "inputSchema": {"type": "object", "properties": element},
        },
        {
            "name": "type",
            "description": "Put text into a field of the preview page, replacing what it holds, \
                as typing would; with submit, then submit the field's form.",
            "inputSchema": {
                "type": "object",
                "properties": with(json!({
                    "text": {"type": "string", "description": "The text to put in."},
                    "submit": {"type": "boolean", "description": "Submit the field's form after."},
                })),
                "required": ["text"],
            },
        },
        {
            "name": "screenshot",
            "description": "A PNG of the preview page as drawn, with the page's size in CSS \
                pixels. click and type take CSS pixels from the top left of what shows: for a \
                point in the picture, take its share of the picture's width and height and \
                multiply by the page's (or the span it says).",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "viewport",
            "description": "Lay the page out at width x height CSS pixels, shown scaled to fit \
                the pane, until reset (neither resets).",
            "inputSchema": {"type": "object", "properties": {
                "width": {"type": "integer"},
                "height": {"type": "integer"},
            }},
        },
        {
            "name": "console",
            "description": format!("What the preview page wrote to its console, and its uncaught \
                errors, since it loaded: by default the last {CONSOLE_LINES} lines, each cut at \
                {CONSOLE_LINE_CHARS} characters."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "errors_only": {"type": "boolean", "description": "Only errors."},
                    "lines": {"type": "integer"},
                    "line_chars": {"type": "integer"},
                },
            },
        },
        {
            "name": "run_script",
            "description": "Run JavaScript in the preview page and answer its value as JSON; a \
                promise is waited for (up to 10 s). Only on a local page (localhost and the like).",
            "inputSchema": {
                "type": "object",
                "properties": {"code": {"type": "string", "description": "The script: its last expression is the answer."}},
                "required": ["code"],
            },
        },
    ]);
    // Each page tool takes the tab it acts on (Phase 7b.8).
    for tool in list.as_array_mut().expect("an array") {
        tool["inputSchema"]["properties"]
            .as_object_mut()
            .expect("an object")
            .insert("tab".into(), tab.clone());
    }
    let id = json!({"type": "integer", "description": "The tab's id, from list_tabs."});
    list.as_array_mut().expect("an array").extend([
        json!({
            "name": "list_tabs",
            "description": "The preview's tabs in this project: each one's id, title and address, \
                and which one the user sees.",
            "inputSchema": {"type": "object", "properties": {}},
        }),
        json!({
            "name": "open_tab",
            "description": "Open an http or https address, or a file, in a new tab, behind the others: the \
                user keeps seeing the tab they see. Waits for it to load (up to 30 s) and answers \
                the new tab's id. Another host asks the user as navigate does, and claude.ai, \
                claude.com and anthropic.com are refused. Refused when the \
                project holds its most tabs.",
            "inputSchema": {
                "type": "object",
                "properties": {"url": {"type": "string", "description": "The address, or the file's path, to open."}},
                "required": ["url"],
            },
        }),
        json!({
            "name": "close_tab",
            "description": "Close a tab, the user's too, but not one on claude.ai, claude.com or \
                anthropic.com, which stays. Closing the one they see shows the nearest tab this \
                session may open, those on its right first; with none, an empty tab takes its \
                place.",
            "inputSchema": {"type": "object", "properties": {"tab": id}, "required": ["tab"]},
        }),
        json!({
            "name": "switch_tab",
            "description": "Show a tab to the user. Refused for a tab on a host this session may \
                not open.",
            "inputSchema": {"type": "object", "properties": {"tab": id}, "required": ["tab"]},
        }),
    ]);
    list
}

#[cfg(test)]
mod tests {
    /// Review finding 2: nor does the tool itself claim otherwise.
    #[test]
    fn switch_tab_does_not_claim_to_be_the_one_call() {
        assert!(!super::tools().to_string().contains("the one call"));
    }

    /// Item 77: `navigate` on the shown tab and a link's new window change the view too.
    #[test]
    fn the_instructions_say_all_that_changes_what_the_user_sees() {
        assert!(!super::INSTRUCTIONS.contains("only switch_tab"));
        for word in [
            "switch_tab",
            "navigate on the tab the user sees",
            "new window",
            // Re-review 8: closing the tab shown shows another.
            "closing it",
        ] {
            assert!(super::INSTRUCTIONS.contains(word), "{word}");
        }
    }

    use super::*;

    fn call(name: &str, arguments: Value) -> Handled {
        handle(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
                       "params": {"name": name, "arguments": arguments}}))
    }

    fn refused(handled: Handled) -> String {
        let Handled::Reply(reply) = handled else {
            panic!("a reply: {handled:?}")
        };
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn the_handshake_answers_as_p36_recorded_and_lists_twelve_tools() {
        let Handled::Reply(init) =
            handle(&json!({"method": "initialize", "jsonrpc": "2.0", "id": 0,
            "params": {"protocolVersion": "2025-11-25", "capabilities": {}}}))
        else {
            panic!("a reply")
        };
        assert_eq!(init["id"], 0);
        assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(init["result"]["serverInfo"]["name"], SERVER);
        assert_eq!(init["result"]["capabilities"], json!({"tools": {}}));
        assert_eq!(
            handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
            Handled::Reply(json!({"jsonrpc": "2.0", "result": {}}))
        );
        let Handled::Reply(list) =
            handle(&json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1}))
        else {
            panic!("a reply")
        };
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "navigate",
                "read_page",
                "click",
                "type",
                "screenshot",
                "viewport",
                "console",
                "run_script",
                "list_tabs",
                "open_tab",
                "close_tab",
                "switch_tab"
            ]
        );
        for tool in list["result"]["tools"].as_array().unwrap() {
            assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        }
    }

    /// Review finding 1 (7b.37): `viewport` acts on the page there, so a page on a host the session
    /// may not act on is refused or asks on a card first, as a screenshot is.
    #[test]
    fn rf1_a_page_size_is_set_only_where_the_session_may_act() {
        assert!(
            PreviewTool::Viewport {
                size: Some((390, 844))
            }
            .acts_on_a_page()
        );
        assert!(PreviewTool::Viewport { size: None }.acts_on_a_page());
        // The tab tools still act on no page.
        assert!(!PreviewTool::ListTabs.acts_on_a_page());
    }

    /// 7b.37: viewport takes both sides or neither (a reset), each a whole number in
    /// VIEWPORT_SIDES, and the tab it acts on.
    #[test]
    fn viewport_takes_both_sides_or_neither() {
        assert_eq!(
            tool("viewport", &json!({"width": 390, "height": 844})),
            Ok(PreviewTool::Viewport {
                size: Some((390, 844))
            })
        );
        assert_eq!(
            tool("viewport", &json!({})),
            Ok(PreviewTool::Viewport { size: None })
        );
        assert_eq!(
            tool("viewport", &json!({"width": null, "height": null})),
            Ok(PreviewTool::Viewport { size: None })
        );
        assert!(tool("viewport", &json!({"width": 390})).is_err());
        assert!(tool("viewport", &json!({"width": 100, "height": 844})).is_err());
        assert!(tool("viewport", &json!({"width": 390, "height": 5000})).is_err());
        assert!(tool("viewport", &json!({"width": 390.5, "height": 844})).is_err());
        assert_eq!(
            aimed("viewport", &json!({"tab": 2, "width": 1440, "height": 900}))
                .unwrap()
                .tab,
            Some(2)
        );
    }

    #[test]
    fn a_method_the_server_lacks_is_a_json_rpc_error_and_a_cancel_names_its_call() {
        let Handled::Reply(reply) =
            handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}))
        else {
            panic!("a reply")
        };
        assert_eq!(reply["error"]["code"], -32601);
        assert_eq!(
            handle(
                &json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                           "params": {"requestId": 4, "reason": "aborted"}})
            ),
            Handled::Cancelled {
                reply: json!({"jsonrpc": "2.0", "result": {}}),
                id: json!(4)
            }
        );
    }

    #[test]
    fn a_call_names_its_tab_and_the_tab_tools_read_theirs() {
        let aimed = |name, args| match call(name, args) {
            Handled::Call { tool, .. } => tool,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            aimed("screenshot", json!({"tab": 3})),
            Aimed {
                tab: Some(3),
                tool: PreviewTool::Screenshot
            }
        );
        assert_eq!(
            aimed("read_page", json!({"tab": null})).tab,
            None,
            "no tab: the one the user sees"
        );
        assert_eq!(aimed("list_tabs", json!({})).tool, PreviewTool::ListTabs);
        assert_eq!(
            aimed("open_tab", json!({"url": " http://localhost:3000/ "})),
            Aimed {
                tab: None,
                tool: PreviewTool::OpenTab {
                    url: "http://localhost:3000/".into()
                }
            }
        );
        assert_eq!(
            aimed("close_tab", json!({"tab": 2})),
            Aimed {
                tab: None,
                tool: PreviewTool::CloseTab { tab: 2 }
            }
        );
        assert_eq!(
            aimed("switch_tab", json!({"tab": 5})),
            Aimed {
                tab: None,
                tool: PreviewTool::SwitchTab { tab: 5 }
            }
        );
        for (name, args) in [
            ("screenshot", json!({"tab": "two"})),
            ("screenshot", json!({"tab": -1})),
            ("close_tab", json!({})),
            ("switch_tab", json!({"tab": 1.5})),
            // A file opens since item 251; another scheme is still refused.
            ("open_tab", json!({"url": "ftp://files.example/x"})),
            ("open_tab", json!({})),
        ] {
            assert!(
                !refused(call(name, args.clone())).is_empty(),
                "{name} {args}"
            );
        }
        // Every page tool's schema names the tab; the tab tools' own do too.
        let Handled::Reply(list) =
            handle(&json!({"method": "tools/list", "jsonrpc": "2.0", "id": 1}))
        else {
            panic!("a reply")
        };
        for tool in list["result"]["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            let has = tool["inputSchema"]["properties"].get("tab").is_some();
            assert_eq!(has, !matches!(name, "list_tabs" | "open_tab"), "{name}");
        }
    }

    #[test]
    fn calls_read_their_arguments() {
        assert_eq!(
            call("navigate", json!({"url": " http://localhost:5173/ "})),
            Handled::Call {
                id: json!(7),
                tool: Aimed {
                    tab: None,
                    tool: PreviewTool::Navigate {
                        url: "http://localhost:5173/".into()
                    }
                }
            }
        );
        let tool = |name, args| match call(name, args) {
            Handled::Call { tool, .. } => tool.tool,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            tool("read_page", json!({})),
            PreviewTool::ReadPage {
                max_chars: READ_CHARS,
                selector: None,
                offset: 0,
                how: ReadHow::default(),
            }
        );
        assert_eq!(
            tool("read_page", json!({"max_chars": 10_000_000})),
            PreviewTool::ReadPage {
                max_chars: READ_CHARS_MAX,
                selector: None,
                offset: 0,
                how: ReadHow::default(),
            }
        );
        assert_eq!(
            tool("click", json!({"ref": 12})),
            PreviewTool::Click {
                target: Target::Ref(12)
            }
        );
        assert_eq!(
            tool("click", json!({"x": 10.5, "y": 0})),
            PreviewTool::Click {
                target: Target::Point { x: 10.5, y: 0.0 }
            }
        );
        assert_eq!(
            tool(
                "type",
                json!({"selector": "#q", "text": "hives", "submit": true})
            ),
            PreviewTool::Type {
                target: Target::Selector("#q".into()),
                text: "hives".into(),
                submit: true
            }
        );
        assert_eq!(tool("screenshot", json!({})), PreviewTool::Screenshot);
        assert_eq!(
            tool("console", json!({"errors_only": true})),
            PreviewTool::Console {
                errors_only: true,
                lines: CONSOLE_LINES,
                line_chars: CONSOLE_LINE_CHARS,
            }
        );
        assert_eq!(
            tool("console", json!({"lines": 5000, "line_chars": 120})),
            PreviewTool::Console {
                errors_only: false,
                lines: CONSOLE_LINES_MAX,
                line_chars: 120,
            }
        );
        assert_eq!(
            (CONSOLE_LINES, CONSOLE_LINE_CHARS),
            (50, 500),
            "the user's values"
        );
        assert_eq!(
            tool("run_script", json!({"code": "1 + 1"})),
            PreviewTool::RunScript {
                code: "1 + 1".into()
            }
        );
    }

    #[test]
    fn calls_with_arguments_that_do_not_read_say_why_to_the_model() {
        for (name, args, why) in [
            ("navigate", json!({}), "needs a url"),
            (
                "navigate",
                // A file opens since item 251; another scheme is still refused.
                json!({"url": "ftp://files.example/x"}),
                "not an http or https",
            ),
            (
                "navigate",
                json!({"url": "javascript:alert(1)"}),
                "not an http or https",
            ),
            (
                "navigate",
                json!({"url": "localhost:5173"}),
                "not an http or https",
            ),
            ("navigate", json!({"url": "http://"}), "not an address"),
            ("read_page", json!({"max_chars": 0}), "above 0"),
            ("read_page", json!({"max_chars": "lots"}), "above 0"),
            ("read_page", json!({"selector": 3}), "a CSS selector"),
            ("read_page", json!({"selector": "  "}), "a CSS selector"),
            (
                "read_page",
                json!({"offset": -5}),
                "offset is a whole number",
            ),
            (
                "console",
                json!({"lines": 0}),
                "lines is a whole number above 0",
            ),
            (
                "console",
                json!({"line_chars": "all"}),
                "line_chars is a whole number",
            ),
            ("click", json!({}), "one way"),
            ("click", json!({"ref": 1, "selector": "a"}), "one way"),
            ("click", json!({"ref": -1}), "the number read_page gave"),
            ("click", json!({"x": 3}), "both numbers"),
            ("click", json!({"x": -1, "y": 2}), "both numbers"),
            ("type", json!({"ref": 2}), "the text to type"),
            ("run_script", json!({}), "the code to run"),
            ("teleport", json!({}), "no tool teleport"),
        ] {
            let text = refused(call(name, args.clone()));
            assert!(text.contains(why), "{name} {args}: {text}");
        }
    }

    #[test]
    fn an_outcome_is_the_calls_result() {
        assert_eq!(
            result(&json!(2), &Outcome::Text("Loaded".into())),
            json!({"jsonrpc": "2.0", "id": 2, "result": {"content": [{"type": "text", "text": "Loaded"}]}})
        );
        let image = result(
            &json!(3),
            &Outcome::Image {
                png_base64: "iVBO".into(),
                text: "16 x 16".into(),
            },
        );
        assert_eq!(
            image["result"]["content"][0],
            json!({"type": "image", "data": "iVBO", "mimeType": "image/png"})
        );
        assert_eq!(image["result"]["content"][1]["text"], "16 x 16");
        let error = result(&json!(4), &Outcome::Error("no page".into()));
        assert_eq!(error["result"]["isError"], true);
    }

    #[test]
    fn local_means_this_machine_as_the_browser_reads_the_address() {
        for local in [
            "http://localhost:5173/",
            "https://LOCALHOST/x",
            "http://localhost./",
            "http://app.localhost:3000/",
            "http://127.0.0.1:8080/",
            "http://[::1]:3000/",
            "http://user:pw@localhost/",
            // The browser reads a backslash as a slash: the host is localhost.
            "http://localhost\\@evil.example/",
        ] {
            assert!(is_local(local), "{local}");
        }
        for elsewhere in [
            "https://example.com/",
            // The part before @ is a user name; the host is after it.
            "http://localhost@evil.example/",
            "http://localhost:80@evil.example/",
            "http://localhost.evil.example/",
            "http://evil.example/localhost",
            "http://127.0.0.1.evil.example/",
            "http://evil.example?localhost",
            "http://evil.example#@localhost",
            // A file on a network share is on its server (item 251).
            "\\\\nas\\jobs\\a.html",
            "file://nas/jobs/a.html",
            "not an address",
            "mailto:dev@hive.localhost",
        ] {
            assert!(!is_local(elsewhere), "{elsewhere}");
        }
        // A file on this machine's drives is not "this machine" for a session (the 7b.25 review,
        // decided with the user 2026-11-11): its host is its folder, which a session may open
        // only once allowed (its own project folder from its start).
        for (file, folder) in [
            ("file:///c:/localhost", "c:"),
            (
                "F:\\Insight\\jobs\\2026-11-09-hatch.html",
                "f:/insight/jobs",
            ),
            ("f:/insight/a.html", "f:/insight"),
            ("file://localhost/c:/x.html", "c:"),
        ] {
            assert!(!is_local(file), "{file}");
            assert_eq!(host(file), Some(format!("files in {folder}")), "{file}");
        }
        assert_eq!(host("\\\\NAS\\jobs\\a.html"), Some("nas".into()));
        assert_eq!(
            host("https://Example.COM:8443/a"),
            Some("example.com".into())
        );
        assert_eq!(
            host("http://localhost@evil.example/"),
            Some("evil.example".into())
        );
        assert_eq!(host("mailto:dev@hive.localhost"), None);
    }

    /// CI's check:rust on Linux (2026-11-11): a rooted `/Z:/...`, as the url crate gives a drive
    /// path off Windows, is keyed by its drive, as on Windows; a plain rooted path keeps its slash.
    #[test]
    fn a_drive_path_is_keyed_by_its_drive_with_or_without_a_slash_before_it() {
        assert_eq!(path_key(Path::new("/Z:/data/a.json")), "z:/data/a.json");
        assert_eq!(path_key(Path::new("Z:/Data/a.json")), "z:/data/a.json");
        assert_eq!(path_key(Path::new("/home/me/a.json")), "/home/me/a.json");
    }

    /// The 7b.25 review's third round: a drive path whose resolved form is a share on this machine
    /// is on this machine; another server's share is not.
    #[test]
    fn a_path_resolving_to_this_machines_share_is_on_it() {
        assert!(on_this_machine("//127.0.0.1/c$/users/me/data"));
        assert!(on_this_machine("//[::ffff:7f00:1]/c$/x"));
        assert!(!on_this_machine("//nas/jobs/x"));
        assert!(!on_this_machine("c:/users/me/data"));
    }

    /// Item 251: what the user or a session types, read as the address the preview loads.
    #[test]
    fn a_path_or_a_file_address_is_the_file_the_preview_loads() {
        let read = |text: &str| preview_address(text).map(|u| u.to_string());
        assert_eq!(
            read("  F:\\Insight\\Honda-Insight-2000-2006\\jobs\\2026-11-09-hatch-removal-installation.html "),
            Ok("file:///F:/Insight/Honda-Insight-2000-2006/jobs/2026-11-09-hatch-removal-installation.html".into())
        );
        assert_eq!(
            read("C:/Users/me/My Pages/a b.html"),
            Ok("file:///C:/Users/me/My%20Pages/a%20b.html".into())
        );
        // A path's own #, ? and % stay in the file's name.
        assert_eq!(
            read("C:\\notes\\100% #1?.html"),
            Ok("file:///C:/notes/100%25%20%231%3F.html".into())
        );
        assert_eq!(
            read("\\\\nas\\share\\job.html"),
            Ok("file://nas/share/job.html".into())
        );
        assert_eq!(read("file:///F:/a.html"), Ok("file:///F:/a.html".into()));
        // Web addresses read as before.
        assert_eq!(
            read("http://localhost:3000"),
            Ok("http://localhost:3000/".into())
        );
        assert_eq!(
            kept_address(" http://localhost:3000 "),
            Ok("http://localhost:3000".into())
        );
        assert_eq!(kept_address("F:\\a.html"), Ok("file:///F:/a.html".into()));
        for refused in [
            "",
            "not an address",
            "F:",
            "F:\\",
            "\\\\nas",
            "file:///",
            "http://",
            "http://localhost/a b",
            "javascript:alert(1)",
            "mailto:me@example.com",
            "relative\\path.html",
        ] {
            assert!(preview_address(refused).is_err(), "{refused}");
        }
    }

    /// 7b.35 sub-phase B: read_page takes a selector and an offset.
    #[test]
    fn a_read_takes_a_part_and_a_place_to_go_on_from() {
        let read = |args: Value| match handle(&json!({"jsonrpc": "2.0", "id": 1,
            "method": "tools/call", "params": {"name": "read_page", "arguments": args}}))
        {
            Handled::Call { tool, .. } => tool.tool,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            read(json!({"selector": "main", "offset": 6000})),
            PreviewTool::ReadPage {
                max_chars: READ_CHARS,
                selector: Some("main".into()),
                offset: 6000,
                how: ReadHow::default(),
            }
        );
    }

    /// 7b.47 (t679): format, outline and section are read and checked: markdown on asking, an
    /// outline or a section but not both, a section with no selector.
    #[test]
    fn t679_read_pages_format_outline_and_section_are_checked() {
        let how = |args: Value| match call("read_page", args) {
            Handled::Call { tool, .. } => match tool.tool {
                PreviewTool::ReadPage { how, .. } => Ok(how),
                other => panic!("{other:?}"),
            },
            Handled::Reply(reply) => Err(reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()),
            other => panic!("{other:?}"),
        };
        assert_eq!(how(json!({})), Ok(ReadHow::default()));
        assert_eq!(how(json!({"format": "text"})), Ok(ReadHow::default()));
        assert!(how(json!({"format": "markdown"})).unwrap().markdown);
        assert!(how(json!({"outline": true})).unwrap().outline);
        assert_eq!(
            how(json!({"section": " s3 ", "format": "markdown"}))
                .unwrap()
                .section
                .as_deref(),
            Some("s3")
        );
        for (bad, said) in [
            (json!({"format": "html"}), "format is"),
            (json!({"outline": "yes"}), "outline is true or false"),
            (json!({"section": ""}), "a section is its id"),
            (json!({"outline": true, "section": "s1"}), "not both"),
            (
                json!({"section": "s1", "selector": "main"}),
                "leave the selector out",
            ),
        ] {
            let refused = how(bad.clone()).unwrap_err();
            assert!(refused.contains(said), "{bad}: {refused}");
        }
        // Outline with a selector is that part's outline.
        assert!(
            how(json!({"outline": true, "selector": "main"}))
                .unwrap()
                .outline
        );
        // As the page script takes it.
        assert_eq!(
            ReadHow {
                markdown: true,
                outline: false,
                section: Some("s2".into())
            }
            .to_json(),
            json!({"format": "markdown", "outline": false, "section": "s2"})
        );
    }

    /// 7b.47 (t679): the answer's head says what the text is.
    #[test]
    fn t679_the_answer_says_whether_it_is_markdown_an_outline_or_a_section() {
        let mut read = page(
            "## Install

Run it",
            &[],
        );
        read["section"] = json!({"id": "s2", "text": "Install"});
        let said = |how: ReadHow| read_answer(&read, None, READ_CHARS, 0, &how);
        assert!(
            said(ReadHow {
                markdown: true,
                ..ReadHow::default()
            })
            .contains(
                "
As markdown
"
            )
        );
        assert!(
            said(ReadHow {
                outline: true,
                ..ReadHow::default()
            })
            .contains(
                "
The page's headings: read one with section and its id
"
            )
        );
        assert!(
            said(ReadHow {
                section: Some("s2".into()),
                ..ReadHow::default()
            })
            .contains(
                "
Section s2 (Install), as markdown
"
            )
        );
        let plain = said(ReadHow::default());
        assert!(
            !plain.contains("markdown") && !plain.contains("headings"),
            "{plain}"
        );
    }

    fn page(text: &str, items: &[&str]) -> Value {
        json!({"url": "http://localhost:5173/", "title": "Docs", "text": text, "cut": false,
            "items": items})
    }

    /// 7b.35 sub-phase B: the answer is the text and the list as one run, cut at max_chars with
    /// the offset that goes on, and a read from there starts where the cut was.
    #[test]
    fn a_long_read_is_cut_and_says_where_to_go_on() {
        let text = "x".repeat(50);
        let read = page(&text, &["[1] link \"Home\" -> /", "[2] button \"Save\""]);
        let whole = read_answer(&read, None, 1_000, 0, &ReadHow::default());
        assert!(
            whole.starts_with("Address: http://localhost:5173/\nTitle: Docs\n\n"),
            "{whole}"
        );
        assert!(whole.contains("[2] button \"Save\""), "{whole}");
        assert!(!whole.contains("[cut at"), "{whole}");

        let total = whole
            .split_once("Title: Docs\n\n")
            .unwrap()
            .1
            .chars()
            .count();
        let first = read_answer(&read, None, 40, 0, &ReadHow::default());
        let cut = format!("[cut at character 40 of {total}: read_page with offset 40 goes on]");
        assert!(first.ends_with(&cut), "{first}");
        assert!(!first.contains("Save"), "{first}");
        let next = read_answer(&read, None, 1_000, 40, &ReadHow::default());
        assert!(next.contains("[from character 40]"), "{next}");
        assert!(next.contains("[2] button \"Save\""), "{next}");
        // The two parts together are the whole run, nothing lost or said twice.
        let body = |s: &str, from: &str| s.split_once(from).unwrap().1.to_owned();
        let first_part = body(&first, "Title: Docs\n\n");
        let first_part = first_part.split("\n[cut at").next().unwrap();
        let next_part = body(&next, "[from character 40]\n\n");
        assert_eq!(
            format!("{first_part}{next_part}"),
            body(&whole, "Title: Docs\n\n")
        );

        let past = read_answer(&read, None, 40, 500, &ReadHow::default());
        let end = format!("Nothing past character 500: this read ends at {total}.");
        assert!(past.contains(&end), "{past}");
    }

    /// The default answers no more than READ_CHARS of the page, its head aside.
    #[test]
    fn a_default_read_answers_no_more_than_the_default() {
        // The user's value (2026-11-19).
        assert_eq!(READ_CHARS, 6_000);
        let read = page(&"word ".repeat(10_000), &["[1] link \"Home\" -> /"]);
        let answer = read_answer(&read, None, READ_CHARS, 0, &ReadHow::default());
        let head = "Address: http://localhost:5173/\nTitle: Docs\n\n";
        let body = answer.strip_prefix(head).unwrap();
        let part = body.split("\n[cut at").next().unwrap();
        assert_eq!(part.chars().count(), READ_CHARS as usize);
        assert!(
            answer.contains(&format!("offset {READ_CHARS} goes on")),
            "{answer}"
        );
    }

    /// A part read says so; a page whose text ran past what the script hands over says that too.
    #[test]
    fn a_part_read_and_an_overlong_page_say_so() {
        let answer = read_answer(
            &page("Intro", &[]),
            Some("#intro"),
            READ_CHARS,
            0,
            &ReadHow::default(),
        );
        assert!(
            answer.contains("Part read: the first element matching #intro"),
            "{answer}"
        );
        assert!(
            answer.ends_with("Intro\n\nNo links, buttons or fields."),
            "{answer}"
        );
        // 7b.35 review finding 6: the script says the text's whole length, not a cut flag.
        let mut long = page("a", &[]);
        long["length"] = json!(PAGE_TEXT_MAX as u64 + 5);
        let answer = read_answer(&long, None, READ_CHARS, 0, &ReadHow::default());
        assert!(!answer.contains("runs past"), "not yet: {answer}");
    }

    /// 7b.35 sub-phase D: how a point in a screenshot meets the page's CSS pixels is said once, in
    /// the description (review finding 10's rule, moved from every caption).
    #[test]
    fn a_screenshots_description_says_how_its_pixels_meet_the_pages() {
        let tools = tools();
        let shot = tools
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "screenshot")
            .unwrap();
        let said = shot["description"].as_str().unwrap();
        assert!(
            said.contains("share of the picture's width and height"),
            "{said}"
        );
        assert!(said.contains("multiply by the page's"), "{said}");
        assert!(said.contains("CSS pixels from the top left"), "{said}");
    }

    /// 7b.35 sub-phase E: console answers the last lines, each cut, and says what it left out.
    #[test]
    fn a_console_answer_keeps_the_last_lines_each_cut() {
        let kept: Vec<String> = (1..=60).map(|n| format!("log: line {n}")).collect();
        let said = console_answer(Some(&kept), 50, 500);
        assert!(
            said.starts_with("[10 earlier lines left out; lines asks for more]\n"),
            "{said}"
        );
        assert!(
            said.contains("log: line 11\n") && said.ends_with("log: line 60"),
            "{said}"
        );
        assert!(!said.contains("log: line 10\n"), "{said}");
        let all = console_answer(Some(&kept), 200, 500);
        assert!(
            !all.contains("left out") && all.starts_with("log: line 1\n"),
            "{all}"
        );

        let long = vec![format!("error: {}", "z".repeat(1_993))];
        let said = console_answer(Some(&long), 50, 500);
        assert!(said.ends_with(" [cut at 500 of 2000 characters]"), "{said}");
        assert_eq!(said.split(" [cut at").next().unwrap().chars().count(), 500);
        assert!(!console_answer(Some(&long), 50, 2_000).contains("[cut at"));

        assert!(console_answer(None, 50, 500).contains("kept no console lines"));
        assert!(console_answer(Some(&[]), 50, 500).contains("Nothing in the console"));
    }

    /// 7b.35 review finding 6: the page script hands over only the text a read needs (up to
    /// offset plus max_chars) and the text's whole length; the answer still counts the whole run
    /// and says where to go on.
    #[test]
    fn rv6_a_read_handed_part_of_the_text_counts_the_whole() {
        let mut read = page(&"x".repeat(50), &["[1] link \"Home\" -> /"]);
        read["length"] = json!(1_000);
        let tail = "\n\nLinks, buttons and fields (ref, kind, name):\n[1] link \"Home\" -> /";
        let total = 1_000 + tail.chars().count();
        let answer = read_answer(&read, None, 40, 10, &ReadHow::default());
        assert!(answer.contains("[from character 10]"), "{answer}");
        assert!(
            answer.ends_with(&format!(
                "[cut at character 50 of {total}: read_page with offset 50 goes on]"
            )),
            "{answer}"
        );
        assert!(
            !answer.contains("Home"),
            "the list comes after the whole text: {answer}"
        );
        // Past PAGE_TEXT_MAX the read says so, after the text it was handed.
        let mut long = page(&"a".repeat(PAGE_TEXT_MAX as usize), &[]);
        long["length"] = json!(PAGE_TEXT_MAX as u64 + 5);
        assert!(
            read_answer(&long, None, 100, PAGE_TEXT_MAX - 1, &ReadHow::default())
                .contains("runs past")
        );
    }
}
