//! One session's transcript, open in Hive: its render model, the history still to read behind
//! the tail, and the reader for what the CLI appends.
//!
//! A cold open reads back from the end only until the last screen of messages is in hand
//! (protocol-findings c: one MiB covered 50 messages in at least 90% of sessions, the worst
//! took 3.33 MB). The rest of the history comes one chunk per [`OpenTranscript::read_history`]
//! call, which the owner runs off the UI thread.
//!
//! A Codex session's rollout (7b.28) is read the same way, into a Codex model; one Codex has
//! compressed (`.jsonl.zst`) is unpacked whole when opened, and does not grow.

use std::io;
use std::path::{Path, PathBuf};

use hive_protocol::message::{ContentBlock, ToolResultContent, UserContent};
use serde::de::{IgnoredAny, MapAccess};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::claude_paths;
use crate::render::{
    Change, PayloadRef, Transcript, bash_output, command_output, patch_lines, text_of,
    tool_result_text,
};
use crate::transcript::line::{self, Body, Line};
use crate::transcript::read::{Backward, CHUNK, Forward, Growth, MAX_LINE};
use crate::transcript::tool_result::{Lenient, Shape};

/// Prompts and replies a cold open reads before showing the session.
pub const TAIL_MESSAGES: usize = 50;
/// Bytes a cold open reads at most before showing the session, whatever it found.
pub const TAIL_BYTES: u64 = 4 << 20;

pub struct OpenTranscript {
    path: PathBuf,
    /// An Antigravity session's lines, in memory (7b.38), and how far they have been read; its
    /// `path` names no file.
    log: Option<(crate::agy::Log, u64)>,
    model: Transcript,
    /// `None` once the start of the file has been read.
    history: Option<Backward>,
    /// `None` for a compressed rollout, which Codex does not append to.
    growth: Option<Forward>,
    chunk: usize,
    tail: (usize, u64),
    rebuilds: u32,
}

/// A shell's result as the CLI keeps it beside the text the model saw, which runs its stdout and
/// stderr together: the inspector shows them apart (Phase 7b.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Streams {
    pub stdout: String,
    pub stderr: String,
    /// The user or a timeout stopped the command.
    pub interrupted: bool,
    /// What the CLI made of the exit code (`returnCodeInterpretation`), when it said.
    pub exit_note: Option<String>,
}

impl Shape for Streams {
    /// A result with neither `stdout` nor `stderr` is not a shell's.
    fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Self>, A::Error> {
        let mut streams = Streams::default();
        let mut shell = false;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "stdout" | "stderr" => {
                    let text = map.next_value::<Lenient<String>>()?.0;
                    shell |= text.is_some();
                    let into = if key == "stdout" {
                        &mut streams.stdout
                    } else {
                        &mut streams.stderr
                    };
                    *into = text.unwrap_or_default();
                }
                "interrupted" => {
                    streams.interrupted = map.next_value::<Lenient<bool>>()?.0 == Some(true);
                }
                "returnCodeInterpretation" => {
                    streams.exit_note = map.next_value::<Lenient<String>>()?.0;
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(shell.then_some(streams))
    }
}

/// The one field of a result line the streams are read from.
#[derive(Deserialize)]
struct ShellLine {
    #[serde(default, rename = "toolUseResult")]
    result: Lenient<Streams>,
}

/// A content block's whole payload, read back from disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Payload {
    Text {
        text: String,
    },
    /// An image or a document, base64 as the transcript holds it.
    #[serde(rename_all = "camelCase")]
    Data {
        media_type: Option<String>,
        base64: String,
    },
}

impl OpenTranscript {
    /// Opens the transcript at `path` and reads its tail.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_with(path, CHUNK, TAIL_MESSAGES, TAIL_BYTES)
    }

    /// Opens a session of `engine`'s at `path`: a Claude transcript, or a Codex rollout.
    pub fn open_as(path: &Path, engine: crate::index::Engine) -> io::Result<Self> {
        match engine {
            crate::index::Engine::Claude => Self::open(path),
            crate::index::Engine::Codex => Self::open_codex(path, CHUNK),
            // An Antigravity session has no file Hive reads (7b.38): its rows come from its log.
            crate::index::Engine::Antigravity => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "an Antigravity session has no file to open; it loads through agy",
            )),
        }
    }

    /// A Codex rollout (7b.28): read back from its end as a transcript is, or, compressed,
    /// unpacked and read whole.
    pub fn open_codex(path: &Path, chunk: usize) -> io::Result<Self> {
        if crate::codex_paths::compressed(path) {
            let mut data = crate::codex_paths::read_rollout(path, None)?;
            if data.last().is_some_and(|b| *b != b'\n') {
                data.push(b'\n');
            }
            let mut model = Transcript::new_codex();
            let whole = crate::transcript::read::Chunk::split(0, data, MAX_LINE);
            model.quietly(|model| {
                model.add(&whole);
                model.set_complete();
            });
            return Ok(Self {
                path: path.to_owned(),
                log: None,
                model,
                history: None,
                growth: None,
                chunk,
                tail: (TAIL_MESSAGES, TAIL_BYTES),
                rebuilds: 0,
            });
        }
        Self::read_tail(
            path,
            Transcript::new_codex(),
            chunk,
            TAIL_MESSAGES,
            TAIL_BYTES,
        )
    }

    /// An Antigravity session's lines (7b.38), read whole from `log` and followed as the engine
    /// adds to it; `name` stands in for a path, naming no file.
    pub fn open_agy(log: crate::agy::Log, name: &str) -> Self {
        let mut open = Self {
            path: PathBuf::from(name),
            log: Some((log, 0)),
            model: Transcript::new_agy(),
            history: None,
            growth: None,
            chunk: CHUNK,
            tail: (TAIL_MESSAGES, TAIL_BYTES),
            rebuilds: 0,
        };
        open.model.set_complete();
        let _ = open.read_log();
        open
    }

    /// The lines the engine added to the log since the last read, each whole line a row.
    fn read_log(&mut self) -> Vec<Change> {
        let Some((log, read)) = &mut self.log else {
            return Vec::new();
        };
        let mut data = log.from(*read);
        let Some(end) = data.iter().rposition(|b| *b == b'\n') else {
            return Vec::new();
        };
        data.truncate(end + 1);
        let at = *read;
        *read += data.len() as u64;
        self.model
            .add(&crate::transcript::read::Chunk::split(at, data, MAX_LINE))
    }

    /// [`OpenTranscript::open`] with a chosen chunk size and tail (tests use small ones).
    pub fn open_with(path: &Path, chunk: usize, messages: usize, bytes: u64) -> io::Result<Self> {
        Self::read_tail(path, Transcript::new(), chunk, messages, bytes)
    }

    fn read_tail(
        path: &Path,
        model: Transcript,
        chunk: usize,
        messages: usize,
        bytes: u64,
    ) -> io::Result<Self> {
        let history = Backward::open_with(path, chunk, MAX_LINE)?;
        let growth = Forward::new_with(path, history.end(), chunk, MAX_LINE)?;
        let mut open = Self {
            path: path.to_owned(),
            log: None,
            model,
            history: Some(history),
            growth: Some(growth),
            chunk,
            tail: (messages, bytes),
            rebuilds: 0,
        };
        let mut read = 0;
        while open.history.is_some() && open.model.messages() < messages && read < bytes {
            read += open.history_step(true)?.1;
        }
        Ok(open)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn model(&self) -> &Transcript {
        &self.model
    }

    /// Whether the whole file has been read.
    pub fn history_done(&self) -> bool {
        self.history.is_none()
    }

    /// How many times the file was found rewritten and read again from scratch.
    pub fn rebuilds(&self) -> u32 {
        self.rebuilds
    }

    /// Reads one more chunk of history. Returns nothing once the start of the file is read.
    pub fn read_history(&mut self) -> io::Result<Vec<Change>> {
        Ok(self.history_step(false)?.0)
    }

    /// [`OpenTranscript::read_history`] for a caller that wants no changes, which costs less:
    /// none are made.
    pub fn skim_history(&mut self) -> io::Result<()> {
        self.history_step(true).map(|_| ())
    }

    /// One chunk back, and how many bytes it held; no changes when `quiet`.
    fn history_step(&mut self, quiet: bool) -> io::Result<(Vec<Change>, u64)> {
        let Some(history) = &mut self.history else {
            return Ok((Vec::new(), 0));
        };
        match history.next_chunk()? {
            Some(chunk) => {
                let read = chunk.data.len() as u64;
                let changes = if quiet {
                    self.model.quietly(|model| model.add(&chunk))
                } else {
                    self.model.add(&chunk)
                };
                Ok((changes, read))
            }
            None => {
                self.history = None;
                let changes = if quiet {
                    self.model.quietly(Transcript::set_complete)
                } else {
                    self.model.set_complete()
                };
                Ok((changes, 0))
            }
        }
    }

    /// Reads every complete line the CLI appended since the last call. A file found rewritten
    /// is read again from scratch: every old item is removed and the new tail inserted.
    pub fn read_growth(&mut self) -> io::Result<Vec<Change>> {
        if self.log.is_some() {
            return Ok(self.read_log());
        }
        let mut changes = Vec::new();
        loop {
            let Some(growth) = self.growth.as_mut() else {
                return Ok(changes);
            };
            match growth.read(&self.path)? {
                Growth::Nothing => return Ok(changes),
                Growth::Lines(chunk) => changes.extend(self.model.add(&chunk)),
                Growth::Replaced => {
                    let old = self.model.items();
                    let (messages, bytes) = self.tail;
                    let rebuilds = self.rebuilds + 1;
                    let fresh = if self.model.is_codex() {
                        Transcript::new_codex()
                    } else {
                        Transcript::new()
                    };
                    *self =
                        Self::read_tail(&self.path.clone(), fresh, self.chunk, messages, bytes)?;
                    self.rebuilds = rebuilds;
                    let mut changes: Vec<Change> = old
                        .into_iter()
                        .map(|item| Change::Remove { id: item.id })
                        .collect();
                    changes.extend(
                        self.model
                            .items()
                            .into_iter()
                            .map(|item| Change::Upsert { item }),
                    );
                    return Ok(changes);
                }
            }
        }
    }

    /// The whole payload a preview or an attachment points at.
    pub fn payload(&self, source: PayloadRef) -> io::Result<Payload> {
        if self.log.is_some() {
            let line = self.bytes_at(source)?;
            return crate::render::agy::payload_text(&line, source.block)
                .map(|text| Payload::Text { text })
                .ok_or_else(|| bad("the item has no such payload"));
        }
        if self.model.is_codex() {
            let line = self.bytes_at(source)?;
            // A generated image's picture, from its line (7b.32).
            if source.block == crate::render::codex::IMAGE {
                return crate::render::codex::image_of(&line, source.part)
                    .map(|(media_type, base64)| Payload::Data {
                        media_type: Some(media_type),
                        base64,
                    })
                    .ok_or_else(|| bad("the item holds no image"));
            }
            return crate::render::codex::payload_text(&line, source.block, source.part)
                .map(|text| Payload::Text { text })
                .ok_or_else(|| bad("the item has no such payload"));
        }
        let message = self.line_at(source)?;
        // A Code Mode script's output, from the event in this line that delivered it (7b.33).
        if source.block == crate::render::script::EVAL_BLOCK {
            let eval = source
                .part
                .ok_or_else(|| bad("the payload names no script run"))?;
            let texts: Vec<String> = match message.body {
                Body::Attachment(attachment) => attachment.events,
                Body::User(user) => match user.content {
                    UserContent::Blocks(blocks) => blocks
                        .into_iter()
                        .filter_map(|b| match b {
                            ContentBlock::ToolResult(r) => {
                                Some(tool_result_text(&r.content).0.into_owned())
                            }
                            _ => None,
                        })
                        // A Poll result's, as the builder reads them: not another tool's result
                        // quoting an event (7b.33 re-review RR1).
                        .filter(|text| text.starts_with(crate::render::script::DELIVERY))
                        .collect(),
                    UserContent::Text(_) => Vec::new(),
                },
                _ => Vec::new(),
            };
            return texts
                .iter()
                .flat_map(|text| crate::render::script::repl_evals(text))
                .find(|(n, _, _)| *n == eval)
                .map(|(_, _, text)| Payload::Text { text })
                .ok_or_else(|| bad("the line holds no output of that script run"));
        }
        let block = source.block as usize;
        let blocks = match message.body {
            Body::Assistant(a) => a.content,
            // In a user line only a command's output is a preview of text, and the builder
            // read it from every text block together.
            Body::User(u) => match u.content {
                UserContent::Blocks(blocks)
                    if matches!(blocks.get(block), Some(ContentBlock::Text(_))) =>
                {
                    return Ok(whole_text(
                        text_of(&UserContent::Blocks(blocks)),
                        source.part,
                    ));
                }
                UserContent::Blocks(blocks) => blocks,
                UserContent::Text(text) if block == 0 => return Ok(whole_text(text, source.part)),
                UserContent::Text(_) => return Err(bad("no such block")),
            },
            // A queued message that holds an image keeps its blocks in `attachment.prompt`.
            Body::Attachment(line::Attachment {
                prompt: Some(UserContent::Blocks(blocks)),
                ..
            }) => blocks,
            // A slash command's output can come as a `system` line; its text is block 0.
            Body::System(s) if block == 0 => {
                return s
                    .content
                    .map(|text| whole_text(text, None))
                    .ok_or_else(|| bad("the payload's line has no content"));
            }
            _ => return Err(bad("the payload's line has no content blocks")),
        };
        let block = blocks
            .into_iter()
            .nth(block)
            .ok_or_else(|| bad("no such block"))?;
        Ok(match block {
            ContentBlock::Text(t) => Payload::Text { text: t.text },
            ContentBlock::Thinking(t) => Payload::Text { text: t.thinking },
            ContentBlock::ToolUse(t) => Payload::Text {
                text: serde_json::to_string(&t.input).unwrap_or_default(),
            },
            // An image in the result is read alone; the result's text otherwise.
            ContentBlock::ToolResult(r) => match (source.part, r.content) {
                (None, content) => Payload::Text {
                    text: tool_result_text(&content).0.into_owned(),
                },
                (Some(k), ToolResultContent::Blocks(parts)) => {
                    match parts.into_iter().nth(k as usize) {
                        Some(ContentBlock::Image(image)) => data(image.source),
                        _ => return Err(bad("the tool result has no image there")),
                    }
                }
                (Some(_), ToolResultContent::Text(_)) => {
                    return Err(bad("the tool result holds text only"));
                }
            },
            ContentBlock::Image(image) => data(image.source),
            ContentBlock::Document(doc) => match doc.source.kind.as_str() {
                "text" => Payload::Text {
                    text: doc.source.data.unwrap_or_default(),
                },
                _ => data(doc.source),
            },
            ContentBlock::ToolReference(r) => Payload::Text { text: r.tool_name },
            ContentBlock::Fallback(_) => return Err(bad("a fallback block has no payload")),
            ContentBlock::Unknown(_) => return Err(bad("a block Hive does not model")),
        })
    }

    /// The whole patch a tool result's `Patch` detail heads, `source` being the result's
    /// preview source: one string per line, as the detail's head has them.
    pub fn patch(&self, source: PayloadRef) -> io::Result<Vec<String>> {
        if self.model.is_codex() {
            return crate::render::codex::patch_of(&self.bytes_at(source)?, source.part)
                .ok_or_else(|| bad("the item is no file change"));
        }
        let Body::User(user) = self.line_at(source)?.body else {
            return Err(bad("the patch's line is not a tool result"));
        };
        user.tool_use_result
            .as_ref()
            .and_then(patch_lines)
            .ok_or_else(|| bad("the tool result carries no patch"))
    }

    /// A shell's stdout and stderr apart, `source` being its result's preview source; `None`
    /// when the result is not a shell's.
    pub fn shell_streams(&self, source: PayloadRef) -> io::Result<Option<Streams>> {
        // A Codex command's output is one stream (`aggregated_output`).
        if self.model.is_codex() {
            return Ok(None);
        }
        let bytes = self.bytes_at(source)?;
        let text =
            std::str::from_utf8(&bytes).map_err(|_| bad("the result's line is not UTF-8"))?;
        // As the line reader reads it: a lone surrogate escape is repaired, not refused (RV2).
        let (line, _) = hive_protocol::json::from_str::<ShellLine>(text)
            .map_err(|e| bad(&format!("the result's line does not read: {e}")))?;
        Ok(line.result.0)
    }

    /// The conversation line `source` points at, read again from disk.
    fn line_at(&self, source: PayloadRef) -> io::Result<line::Message> {
        match line::parse(&self.bytes_at(source)?).line {
            Line::Message(message) => Ok(*message),
            _ => Err(bad("the payload's line is not a conversation line")),
        }
    }

    /// The bytes of the line `source` points at, read again from disk.
    fn bytes_at(&self, source: PayloadRef) -> io::Result<Vec<u8>> {
        // The line's range leaves out its newline, and a `\r` before it.
        let mut bytes = if let Some((log, _)) = &self.log {
            let mut line = log.from(source.offset);
            line.truncate((source.len + 2) as usize);
            line
        } else if crate::codex_paths::compressed(&self.path) {
            let whole = crate::codex_paths::read_rollout(&self.path, None)?;
            let from = (source.offset as usize).min(whole.len());
            let to = (source.offset + source.len + 2).min(whole.len() as u64) as usize;
            let mut line = whole[from..to].to_vec();
            // The last line of an unpacked rollout may end with the file, as the open read it.
            if to == whole.len() && line.len() as u64 == source.len {
                line.push(b'\n');
            }
            line
        } else if self.model.is_codex() {
            read_at_most(
                &mut crate::codex_paths::open(&self.path)?,
                source.offset,
                source.len + 2,
            )?
        } else {
            read_at_most(
                &mut claude_paths::open(&self.path)?,
                source.offset,
                source.len + 2,
            )?
        };
        let len = source.len as usize;
        match &bytes.get(len..) {
            Some([b'\n', ..]) | Some([b'\r', b'\n']) => bytes.truncate(len),
            _ => return Err(bad("the payload's line no longer ends where it did")),
        }
        Ok(bytes)
    }
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_owned())
}

/// A line's whole text as its preview showed it: a slash command's output without the tags around
/// it, or a `!` command's stdout, or with a `part` its stderr.
fn whole_text(text: String, part: Option<u32>) -> Payload {
    if let Some(bash) = bash_output(&text) {
        let text = if part.is_some() {
            bash.errors
        } else {
            bash.output
        };
        return Payload::Text { text };
    }
    match command_output(&text) {
        Some(output) => Payload::Text {
            text: output.to_owned(),
        },
        None => Payload::Text { text },
    }
}

fn data(source: hive_protocol::message::Source) -> Payload {
    Payload::Data {
        media_type: source.media_type,
        base64: source.data.unwrap_or_default(),
    }
}

/// Up to `len` bytes from `offset`; fewer where the file ends.
fn read_at_most(file: &mut std::fs::File, offset: u64, len: u64) -> io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(len).read_to_end(&mut bytes)?;
    Ok(bytes)
}
