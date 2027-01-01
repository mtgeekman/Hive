// What the chat shows of a live session beside the rows read from its transcript: messages on
// their way, the reply being written, permission cards; and the composer's rules. The transcript
// stays the truth (decided at the Phase 5 open): each of these goes once its line is read.

import { DEFAULT_HANDOFF_PROMPT } from "../generated/core";
import type { Attached } from "./Composer";
import type {
  Change,
  Item,
  LiveState,
  ModelChoice,
  Overlay,
  OverlayBlock,
  Question,
  SentPrompt,
  Start,
  Target,
  TextDelta,
  Whereabouts,
} from "../generated/core";

/** What the user has chosen on one question of a question card. */
export type Picked = {
  /** The options chosen. */
  labels: string[];
  /** What the user typed as their own answer; null while Other is not chosen. */
  other: string | null;
  /** The user's note beside the answer (item 239); null while its box is not open. */
  note: string | null;
};

export const NOTHING_PICKED: Picked = { labels: [], other: null, note: null };

/**
 * A question's answer as the CLI takes it: the chosen labels in the options' order, then what
 * the user typed, joined with ", " (probe p29); null while nothing is chosen.
 */
export function answerText(question: Question, picked: Picked): string | null {
  const parts = question.options.map((o) => o.label).filter((label) => picked.labels.includes(label));
  const typed = picked.other?.trim();
  if (typed) parts.push(typed);
  return parts.length > 0 ? parts.join(", ") : null;
}

/** `picked` after the user chose `label` (or Other, when `label` is null). */
export function pick(question: Question, picked: Picked, label: string | null): Picked {
  if (!question.multiSelect) return label === null ? { ...picked, labels: [], other: picked.other ?? "" } : { ...picked, labels: [label], other: null };
  if (label === null) return { ...picked, other: picked.other === null ? "" : null };
  const labels = picked.labels.includes(label) ? picked.labels.filter((l) => l !== label) : [...picked.labels, label];
  return { ...picked, labels };
}

/** `picked` after the user typed `text` as their own answer, which chooses Other. */
export function typeOther(question: Question, picked: Picked, text: string): Picked {
  return question.multiSelect ? { ...picked, other: text } : { ...picked, labels: [], other: text };
}

/**
 * Items with `changes` applied, in file order. An upsert replaces the item with its id; a new one
 * goes in only at or after the first item shown, since one before it belongs to a page not
 * fetched yet (that page is read from core's model, which has the change). A remove takes the
 * item out.
 */
export function applyChanges(items: Item[], changes: Change[]): Item[] {
  if (changes.length === 0) return items;
  const first = items[0]?.pos ?? -Infinity;
  const byId = new Map(items.map((item) => [item.id, item]));
  for (const change of changes) {
    if (change.op === "remove") byId.delete(change.id);
    else if (byId.has(change.item.id) || change.item.pos >= first) byId.set(change.item.id, change.item);
  }
  return [...byId.values()].sort((a, b) => a.pos - b.pos);
}

/** The reply being written with `deltas` streamed in; a delta for another reply starts afresh. */
export function applyDeltas(overlay: Overlay | null | undefined, deltas: TextDelta[]): Overlay | null {
  let current = overlay ?? null;
  for (const delta of deltas) {
    const blocks = current && current.messageId === delta.messageId ? [...current.blocks] : [];
    const at = blocks.findIndex((b) => b.index === delta.index);
    if (at >= 0) blocks[at] = { ...blocks[at]!, text: blocks[at]!.text + delta.text };
    else blocks.push({ index: delta.index, kind: delta.kind, text: delta.text, tool: delta.tool });
    blocks.sort((a, b) => a.index - b.index);
    current = { messageId: delta.messageId, blocks };
  }
  return current;
}

/**
 * The blocks of the reply being written whose transcript lines have not been read yet. A reply's
 * lines are its blocks in order, one each, so the reply item's block count says how many have
 * landed.
 */
export function unlanded(overlay: Overlay | null | undefined, items: Item[]): OverlayBlock[] {
  if (!overlay) return [];
  if (!overlay.messageId) return overlay.blocks;
  // A Codex reply's id is its item's (`codex:<id>`, 7b.28), which the delta names whole.
  const reply = items.find((item) => item.id === `reply:${overlay.messageId}` || item.id === overlay.messageId);
  const landed = reply?.body.kind === "reply" ? reply.body.blocks.length : 0;
  return overlay.blocks.filter((block) => block.index >= landed);
}

/**
 * Messages sent whose transcript line has not been read yet. Core keeps one until its turn ends,
 * by when its row can be far above the items shown: `before` is what the page said is above them
 * (`SessionPage.sentBefore`).
 */
export function onTheirWay(live: LiveState | undefined, items: Item[], before: readonly string[] = []): SentPrompt[] {
  if (!live || live.sent.length === 0) return [];
  const landed = new Set<string>(before);
  for (const item of items) {
    if ((item.body.kind === "prompt" || item.body.kind === "command") && item.body.source) landed.add(item.body.source);
  }
  return live.sent.filter((prompt) => !landed.has(prompt.uuid));
}

/**
 * What the composer's Up brings back, newest first: messages on their way, then the session's
 * own messages and typed slash commands as read (decided 2026-10-23), with a message repeated
 * in a row there once. Attachments do not come back, only the text. A `!` command run in the CLI
 * does not: sent from here it would go to the model as words (item 146).
 */
export function history(items: Item[], live: LiveState | undefined, before: readonly string[] = []): string[] {
  const out: string[] = onTheirWay(live, items, before)
    .map((prompt) => prompt.text)
    .reverse();
  for (let i = items.length - 1; i >= 0; i--) {
    const body = items[i]!.body;
    if (body.kind === "command" && body.name === "!") continue;
    const text = body.kind === "prompt" ? body.text : body.kind === "command" ? `${body.name} ${body.args}`.trim() : null;
    if (text !== null && text.trim() !== "" && out[out.length - 1] !== text) out.push(text);
  }
  // Those whose rows are above the items come last, being older.
  const above = onTheirWay(live, items).filter((prompt) => before.includes(prompt.uuid));
  for (const { text } of above.reverse()) if (text.trim() !== "" && out[out.length - 1] !== text) out.push(text);
  return out;
}

/**
 * A session started in Hive and not yet written: a new session or a fork. `engine`: Codex's
 * (7b.29: a new session on a Codex model picked, whose first message starts its thread; then the
 * thread Codex named, until its rollout is read), or Antigravity's (7b.38, likewise).
 */
export type Draft = { project: string; cwd: string; start: Start; engine?: OtherEngine };

/** An engine other than Claude's: Codex (7b.28) or Antigravity (7b.38). */
export type OtherEngine = "codex" | "antigravity";

/**
 * The composer's model, effort and mode for a session, applied at its next start when it is
 * asleep.
 */
/** `local`: the local model server a new session starts on, by its id in Settings (item 259). */
export type Choices = { model: string | null; effort: string | null; mode: string | null; local?: string | null };

export const NO_CHOICES: Choices = { model: null, effort: null, mode: null, local: null };

/**
 * What the session is asked by default; its whole reply is the handoff. Settings may hold another
 * (item 266), which the store sends instead.
 */
export const HANDOFF_PROMPT = DEFAULT_HANDOFF_PROMPT;

/** The picker's entry that asks for a handoff, which is never a model. */
export const HANDOFF_CHOICE = "handoff:";

/** The model picker's value for local server `id` (item 259). */
export function localChoice(id: string): string {
  return `local:${id}`;
}

/** The local server a model picker's value names, if it names one. */
export function localOf(value: string): string | null {
  return value.startsWith("local:") ? value.slice("local:".length) : null;
}

/** A Codex session's prompt row holding just the handoff's text. */
export function isHandoffPrompt(item: Item, asked: string): boolean {
  return item.id.startsWith("codex:") && item.body.kind === "prompt" && item.body.text.trim() === asked.trim();
}

/** The model picker's value for Codex model `id` (7b.29). */
export function codexChoice(id: string): string {
  return `codex:${id}`;
}

/** The Codex model a model picker's value names, if it names one. */
export function codexOf(value: string): string | null {
  return value.startsWith("codex:") ? value.slice("codex:".length) : null;
}

/**
 * The model picker's value for Antigravity model `id` (7b.38); `""` is Antigravity's default
 * model, the one entry the picker has before any Antigravity session has opened.
 */
export function agyChoice(id: string): string {
  return `agy:${id}`;
}

/** The Antigravity model a model picker's value names, if it names one; `""` for its default. */
export function agyOf(value: string): string | null {
  return value.startsWith("agy:") ? value.slice("agy:".length) : null;
}

/**
 * Codex's presets, the mode picker's choices for a Codex session (7b.29), as core names them
 * (`hive_protocol::codex::Preset`).
 */
export const CODEX_MODES: { value: string; label: string }[] = [
  { value: "read-only", label: "Read only" },
  { value: "workspace-write", label: "Default" },
  // The Default's sandbox with nothing asked (probe c23; the user's request of 2026-12-15).
  { value: "sandboxed", label: "Sandboxed, no asking" },
  { value: "full-access", label: "Full access" },
];

/** The preset a Codex session starts in when none is picked or recorded. */
export const CODEX_DEFAULT_MODE = "workspace-write";

/** The preset Full access is: the one the composer asks about before it is taken. */
export const FULL_ACCESS = "full-access";

/** The preset a rollout recorded, when it is one of Codex's presets (7b.29). */
export function recordedPreset(mode: string | null | undefined): string | null {
  return mode && CODEX_MODES.some((m) => m.value === mode) ? mode : null;
}

/**
 * Each place outside the store that keeps something per session, told when a Codex draft becomes
 * its thread (7b.29), so what it keeps follows: the composer's typed text and attachments.
 */
export const renameHooks = new Set<(from: string, to: string) => void>();

/** The levels `--effort` takes (2.1.305), offered while the session's models are not known. */
export const EFFORTS = ["low", "medium", "high", "xhigh", "max"];

/**
 * The effort levels the session's model takes: the chosen model's, else the one it runs as;
 * every level `--effort` takes while neither is known.
 */
export function effortLevels(models: ModelChoice[], chosen: string | null, running: string | null): string[] {
  const model =
    models.find((m) => m.value === chosen) ?? models.find((m) => m.resolved !== null && m.resolved === running);
  return model ? model.efforts : EFFORTS;
}

/** An effort level in words: `xhigh` reads "Extra high effort". */
export function effortLabel(level: string): string {
  const word = level === "xhigh" ? "Extra high" : level.charAt(0).toUpperCase() + level.slice(1);
  return `${word} effort`;
}

/**
 * Each session's message on its way, until a process runs it or a refusal gives it back (7b.9,
 * item 54). Outside the composer, which goes when the user leaves: the engine answers a send to a
 * sleeping session before its live check, so a refusal can come after they left.
 */
export const onWay = new Map<string, { text: string; attached: Attached[]; since: number }>();

/** What the engine needs to start or reach the session's process. */
export function targetFor(
  session: string,
  cwd: string,
  draft: Draft | undefined,
  choices: Choices | undefined,
  resumeUnknown = false,
  recorded: string | null = null,
  engine: OtherEngine | null = null,
  recordedModel: string | null = null,
): Target {
  const start = draft?.start ?? { kind: "resume" as const };
  const which = draft?.engine ?? engine;
  const codex = which === "codex";
  // Antigravity's conversation is its own, unread by Hive (7b.38): nothing recorded is passed.
  const agy = which === "antigravity";
  return {
    session,
    cwd: draft?.cwd ?? cwd,
    start,
    // None unless picked: a resume or a fork keeps the model its session ran on by itself,
    // measured on 2.1.316 (7b.19 review), alias and `[1m]` included, which an id passed would drop.
    // A Codex thread resumes on the model its rollout last recorded (7b.29): Codex is told it, as
    // the composer shows it.
    model: choices?.model ?? (codex && start.kind === "resume" ? recordedModel : null),
    // Only for the check of the user's usage limits, by the model it goes on with.
    ...(recordedModel ? { recordedModel } : {}),
    effort: choices?.effort ?? null,
    // Unpicked, a resume starts in the mode its transcript last recorded (item 210); a Codex
    // session's mode is a preset (7b.29).
    mode: choices?.mode ?? (start.kind === "resume" && !agy ? (codex ? recordedPreset(recorded) : recordedMode(recorded)) : null),
    resumeUnknown,
    // Only a new session picks a server; one already on a server is placed on it by core (item 260).
    local: start.kind === "new" ? (choices?.local ?? null) : null,
    // A Codex session's process is codex app-server (7b.28), an Antigravity one's agy acp (7b.38).
    ...(which ? { engine: which } : {}),
  };
}

/**
 * The mode a transcript recorded, when it is one the composer offers (item 210); any other
 * (`bypassPermissions`, `dontAsk`) is left to the CLI, as Hive never starts one in it.
 */
export function recordedMode(mode: string | null | undefined): string | null {
  return mode && MODES.some((m) => m.value === mode) ? mode : null;
}

/** The permission modes the composer offers (the canvas's four; decided at the 5b open). */
export const MODES: { value: string; label: string }[] = [
  { value: "default", label: "Ask before acting" },
  { value: "acceptEdits", label: "Accept edits" },
  { value: "plan", label: "Plan only" },
  { value: "auto", label: "Auto" },
];

export function working(live: LiveState | undefined): boolean {
  return live?.turn.kind === "working";
}

/**
 * Waiting on the user, as core's `needs_you` counts it: a permission or question card, a preview
 * site card (Phase 7b.6), a proposal (Phase 7b.7), an agent waiting to start (item 264) or an MCP
 * server's question (7b.35; review finding 1: these two were left out here).
 */
export function needsYou(live: LiveState | undefined): boolean {
  return (
    live !== undefined &&
    (live.cards.length > 0 || live.sites.length > 0 || live.proposals.length > 0 || live.agentCards.length > 0 || live.elicitations.length > 0)
  );
}

/** The command name being typed while the message is a slash and one word, else `null`. */
export function slashQuery(text: string): string | null {
  const typed = /^\/(\S*)$/.exec(text);
  return typed ? typed[1]! : null;
}

/** Whether the composer may send: not while the session is live in another window. */
export function canSend(whereabouts: Whereabouts | undefined): boolean {
  return whereabouts?.kind !== "elsewhere";
}

/**
 * The CLI's suggested next prompt (7b.47, t635), while the session waits on nothing: core keeps it
 * from a turn's end until a message is sent, a turn starts or the process ends.
 */
export function suggested(live: LiveState | undefined): string | null {
  if (live === undefined || needsYou(live) || working(live)) return null;
  return live.suggestion ?? null;
}

/** The ghost text an empty composer shows for a suggestion: Tab takes it. */
export const SUGGESTION_HINT = "  (Tab)";

/** The composer's placeholder, from what the session is doing (the canvas's wording). */
export function placeholder(live: LiveState | undefined, draft: Draft | undefined): string {
  const suggestion = suggested(live);
  if (suggestion !== null) return `${suggestion}${SUGGESTION_HINT}`;
  if (needsYou(live)) return "Reply, or answer the request above";
  // A message sent mid-turn joins the turn at the CLI's next step (probe p23).
  if (working(live)) return "Send a message into this turn";
  if (live?.process.kind === "live" || live?.process.kind === "starting") return "Reply to Claude";
  if (draft?.start.kind === "fork") return "Message to start the fork";
  if (draft) return "Message to start this session";
  return "Message to resume this session";
}

/** `$0.84`: dollars as the CLI reports them (decided at the 5b open). */
export function dollars(usd: number): string {
  return `$${usd.toFixed(2)}`;
}

/** The waiting time a card shows: `waiting 12s`, `waiting 3m`. */
export function waited(sinceMs: number, now: number): string {
  const seconds = Math.max(0, Math.floor((now - sinceMs) / 1000));
  if (seconds < 60) return `waiting ${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `waiting ${minutes}m`;
  return `waiting ${Math.floor(minutes / 60)}h`;
}

/** How long a turn has run: `41m`, `12s`. */
export function runningFor(sinceMs: number, now: number): string {
  const seconds = Math.max(0, Math.floor((now - sinceMs) / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes}m` : `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

/** The text a card shows for what the tool will do: a command, a path, else its input. */
export function cardSubject(input: string): string {
  try {
    const value = JSON.parse(input) as Record<string, unknown>;
    for (const key of ["command", "file_path", "path", "url", "pattern", "description"]) {
      const field = value[key];
      if (typeof field === "string" && field) return field;
    }
  } catch {
    // A cut preview is not whole JSON; it is shown as it is.
  }
  return input;
}

/** What a publish's card says itself, or leaves out as the tool's own bookkeeping. */
const ARTIFACT_QUIET = new Set(["action", "title", "file_path", "url", "icon", "label"]);

/** A value on one line of a card, where a line break could pass for the card's next line. */
const oneLine = (text: string) => text.replace(/[^\S ]+/g, " ").trim();

/**
 * The heading and subject of a card on the CLI's Artifact tool, when it publishes or deletes
 * (Phase 7b.10, item 62, decided 2026-10-30): what goes to the user's account on claude.ai says so
 * plainly, and the tool's own fields stay out of it. `null` is the plain card: any other action,
 * any other tool, or an input that does not read as an object.
 */
export function artifactCard(tool: string, input: string): { title: string; subject: string } | null {
  if (tool !== "Artifact") return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(input);
  } catch {
    return null;
  }
  // The CLI's input is an object; anything else is not read here, and must not throw in a render.
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return null;
  const value = parsed as Record<string, unknown>;
  const said = (key: string) => {
    const field = value[key];
    return (typeof field === "string" && oneLine(field)) || null;
  };
  const url = said("url");
  const action = said("action") ?? "publish";
  if (action !== "publish" && action !== "delete") return null;
  const deleting = action === "delete";
  // Whatever else goes with it shows too, so a field the tool adds is not hidden (review finding 2).
  // One the card reads shows here too when it is not the type the card reads.
  const read = (key: string, field: unknown) =>
    key === "force" ? typeof field === "boolean" : (ARTIFACT_QUIET.has(key) || (deleting && key === "path")) && typeof field === "string";
  const others = Object.entries(value)
    .filter(([key, field]) => !key.startsWith("__") && !read(key, field))
    .map(([key, field]) => `${key}: ${typeof field === "string" ? oneLine(field) : JSON.stringify(field).replaceAll("\\\\", "\\")}`);
  const only = (lines: (string | null)[]) => lines.filter((line) => line !== null).join("\n");
  if (deleting) {
    const asset = said("path");
    return { title: "Claude wants to delete from claude.ai", subject: only([url ?? input, asset && `Only ${asset}`, ...others]) };
  }
  const force = value.force === true ? "Discards any newer version" : null;
  return {
    title: "Claude wants to publish to claude.ai",
    subject: only([said("title"), said("file_path"), url && `Updates ${url}`, force, ...others]) || input,
  };
}

/** Who a card's heading names: the session's engine (7b.39, task t517). */
export const ENGINE_NAMES = { codex: "Codex", antigravity: "Antigravity" } as const;

/**
 * The card's heading: whose session asks (7b.39, task t517), and what for. Hive gives a Codex
 * card the matching Claude Code tool's name (`engine/codex.rs`), so it reads in the same words.
 */
export function cardTitle(tool: string, engine: keyof typeof ENGINE_NAMES | null = null): string {
  const who = engine === null ? "Claude" : ENGINE_NAMES[engine];
  switch (tool) {
    case "Bash":
    case "PowerShell":
      return `${who} wants to run a command`;
    case "Edit":
    case "MultiEdit":
    case "Write":
    case "NotebookEdit":
      return `${who} wants to edit a file`;
    case "WebFetch":
    case "WebSearch":
      return `${who} wants to use the web`;
    default:
      return `${who} wants to use ${tool}`;
  }
}
