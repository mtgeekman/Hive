// The composer, as the canvas draws it: the message, its attachments, the model and permission
// mode selects, the context and spend readout, and Send that becomes Stop while a turn runs.
// Enter sends and Shift+Enter starts a new line, or the next item after a numbered or lettered
// one (`lists.ts`, Phase 7b.11); a message sent while a turn runs joins it at the CLI's next
// step (probe p23). Focusing it starts the session's process (pre-warm, D8). A slash as the first
// word lists the commands the process said it takes (initialize's `commands`), matched on their
// aliases too. Up brings back what was sent, as in a shell (Phase 7b.2).

import { CompactBanner } from "./CompactBanner";
import {
  type ClipboardEvent,
  type DragEvent,
  type KeyboardEvent,
  type SetStateAction,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { Tip } from "../chrome/Tip";
import { useNow } from "../clock";
// What an attachment may be: the engine's own limits (the API's), generated from core, which
// checks them again (review R11).
import {
  IMAGE_MAX_BYTES as IMAGE_MAX,
  IMAGE_TYPES,
  type AgyChoices,
  type CommandChoice,
  type LocalServer,
  type ModelChoice,
  PDF_MAX_BYTES as PDF_MAX,
  TEXT_MAX_BYTES as TEXT_MAX,
} from "../generated/core";
import { rank } from "../palette/match";
import { useHive } from "../store";
import { type Attached, AttachedPreview, attachedClass, forgetSent, rememberSent } from "./Attached";
import { anyHardStop } from "../chrome/limitShares";
import { overLimits, type Period, spent } from "../chrome/spendLimits";
import { ComposerGrip } from "./ComposerGrip";
import { MessageJumps } from "./Jumps";
import { FoldSwitch } from "./ToolFold";
import { listEdit, type ListEdit } from "./lists";
import { onWay } from "./live";
import { holders, isChatSession } from "../chats";
import { tokens } from "./format";
import {
  agyChoice,
  canSend,
  CODEX_DEFAULT_MODE,
  CODEX_MODES,
  codexChoice,
  dollars,
  effortLabel,
  effortLevels,
  FULL_ACCESS,
  HANDOFF_CHOICE,
  history,
  localChoice,
  MODES,
  placeholder,
  recordedMode,
  recordedPreset,
  renameHooks,
  runningFor,
  slashQuery,
  suggested,
  working,
} from "./live";

export type { Attached };

/** A paste this long goes in as an attachment, not into the box (item 172). */
export const PASTE_ATTACH_MIN = 2000;

/** Text the user typed per session, kept while another tab shows. */
const typed = new Map<string, string>();
/** What the user attached per session and has not sent, kept as the typed text is (item 51). */
const kept = new Map<string, Attached[]>();

/** The composer showing each session: what gives it back a message refused. */
const showing = new Map<string, (holding: boolean) => void>();

/** Boxes that had the focus as their draft became its thread: they take it again (review 5). */
const refocus = new Set<string>();
/** How long such a box's mark waits for its remount (re-review RR4). */
const REFOCUS_MS = 1000;

// A Codex draft that became its thread (7b.29) keeps what its box held, and the focus the box
// had: the chat remounts under the thread's id (7b.29 review finding 5).
renameHooks.add((from, to) => {
  for (const map of [typed, kept, showing] as Map<string, unknown>[]) {
    if (!map.has(from)) continue;
    map.set(to, map.get(from));
    map.delete(from);
  }
  if (document.activeElement?.getAttribute("data-session") === from) {
    refocus.add(to);
    // For the remount the rename brings only: a box opened later takes no focus (re-review RR4).
    setTimeout(() => refocus.delete(to), REFOCUS_MS);
  }
});

/** No Codex models known: none read yet, or Codex could not list them. */
const NO_CODEX: ModelChoice[] = [];
/** Antigravity's lists before any session has opened (7b.38). */
const NO_AGY: AgyChoices = { models: [], thought: [], modes: [] };
/** Antigravity's mode before its list is known: agy's own default (a01, 1.5.21). */
const AGY_DEFAULT_MODES = [{ value: "default", label: "Default" }];
const NO_MODELS: ModelChoice[] = [];

/** Puts `text` in a session's box before it shows, unsent: Start in project from a chat (7b.40). */
export function prefill(session: string, text: string) {
  typed.set(session, text);
}

/**
 * A message refused goes back to the box, ahead of what was typed or attached since (7b.13, item
 * 106), so neither is lost; so does one withdrawn for Edit (item 256, decided 2026-11-10). A box whose send never let go of the message has no `typed` entry, since
 * a send drops it and none is kept while one goes: that box still shows the message and keeps what
 * it shows.
 */
export function giveBack(session: string, text: string, attached: Attached[]) {
  const holding = !typed.has(session);
  const since = typed.get(session);
  typed.set(session, [text, since].filter(Boolean).join("\n\n"));
  if (attached.length > 0) kept.set(session, [...attached, ...(kept.get(session) ?? [])]);
  showing.get(session)?.(holding);
}

/** Why the spend limits have a send ask first, if they do. */
function spendAsk(past: Period[]): string | null {
  return past.length === 0 ? null : `Past ${past.map((p) => (p === "day" ? "today's" : `this ${p}'s`)).join(" and ")} spend limit.`;
}

/** The spend limits passed now, for a login with no plan bars (item 211). */
function limitsPast(): Period[] {
  const s = useHive.getState();
  const plan = s.settings?.planUsage;
  if (plan && (plan.fiveHour || plan.sevenDay)) return [];
  return overLimits(spent(s.periodSpend, s.live, Date.now()), s.settings?.spendLimits);
}

/** Forgets what the composers keep, for a test's fresh start. */
export function forgetComposers() {
  typed.clear();
  kept.clear();
  onWay.clear();
  forgetSent();
}

/** Where Up has gone: the history as it was when Up was first pressed, the entry shown, the draft. */
type Recall = { entries: string[]; at: number; draft: string };

function base64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ""));
    reader.onerror = () => reject(reader.error ?? new Error("the file could not be read"));
    reader.readAsDataURL(file);
  });
}

/** A file as an attachment, or why it cannot be one. */
export async function attach(file: File): Promise<Attached | string> {
  const name = file.name || "pasted file";
  if (IMAGE_TYPES.includes(file.type)) {
    if (file.size > IMAGE_MAX) return `${name} is over 5 MB, the most an image can be.`;
    return { name, attachment: { kind: "image", mediaType: file.type, data: await base64(file) } };
  }
  if (file.type === "application/pdf" || name.toLowerCase().endsWith(".pdf")) {
    if (file.size > PDF_MAX) return `${name} is over 32 MB, the most a PDF can be.`;
    return { name, attachment: { kind: "pdf", title: name, data: await base64(file) } };
  }
  if (file.size > TEXT_MAX) return `${name} is over 1 MB, the most a text file can be.`;
  const text = await file.text();
  // A file that does not read as text (a NUL or a broken character) is not sent as text.
  if (text.includes("\u0000") || text.includes("�")) {
    return `${name} is not a text file, an image or a PDF, so it cannot be attached.`;
  }
  return { name, attachment: { kind: "text", title: name, text } };
}

const NO_SERVERS: LocalServer[] = [];

/**
 * The local server a session is on (items 259 and 260): a new session's pick; else the one Hive
 * recorded for it, else the one whose model it runs as (a session the local-worker skill started),
 * as core places it.
 */
export function sessionServer(
  servers: LocalServer[],
  fresh: boolean,
  picked: string | null,
  recorded: string | null,
  model: string | null,
): LocalServer | null {
  const byId = (id: string | null) => (id === null ? null : (servers.find((s) => s.id === id) ?? null));
  if (fresh || picked !== null) return byId(picked);
  if (recorded !== null) return byId(recorded);
  return servers.find((s) => s.model === model) ?? null;
}

export function Composer({ session }: { session: string }) {
  const live = useHive((s) => s.live[session]);
  const draft = useHive((s) => s.drafts[session]);
  // A Codex session (7b.28) takes text only; its pickers list Codex's models, efforts and presets
  // (7b.29).
  const codex = useHive(
    (s) => s.drafts[session]?.engine === "codex" || holders(s.overview).some((t) => t.sessions.some((x) => x.id === session && x.engine === "codex")),
  );
  // An Antigravity session (7b.38): its pickers list agy's models, thinking levels and modes.
  const agy = useHive(
    (s) =>
      s.drafts[session]?.engine === "antigravity" ||
      holders(s.overview).some((t) => t.sessions.some((x) => x.id === session && x.engine === "antigravity")),
  );
  const agyInstalled = useHive((s) => s.agyInstalled === true);
  const agyLists = useHive((s) => s.agyChoices) ?? NO_AGY;
  const loadConversation = useHive((s) => s.loadConversation);
  // A past Antigravity session with no rows shows Load conversation until it is loaded (7b.38):
  // it opens to no rows (review finding 5), a notice of agy's counting as none.
  const unloaded = useHive((s) => {
    const shown = s.sessions[session];
    return shown !== undefined && !shown.loading && shown.items.every((i) => i.body.kind === "notice");
  });
  const where = useHive((s) => s.whereabouts[session]);
  const facts = useHive((s) => s.facts[session]);
  const choices = useHive((s) => s.choices[session]);
  const servers = useHive((s) => s.settings?.localServers) ?? NO_SERVERS;
  // Core places a fork by the session it forks (review finding 5), so the picker does too.
  const placedBy = draft?.start.kind === "fork" ? draft.start.from : session;
  const recordedServer = useHive((s) => (placedBy === session ? null : s.live[placedBy]?.local) ?? s.settings?.localSessions[placedBy] ?? null);
  const placedModel = useHive((s) => (placedBy === session ? null : (s.live[placedBy]?.model ?? s.facts[placedBy]?.model ?? null)));
  const warm = useHive((s) => s.warm);
  const send = useHive((s) => s.send);
  const usageStop = useHive((s) => s.pastLimit);
  const interrupt = useHive((s) => s.interrupt);
  const setModel = useHive((s) => s.setModel);
  const askHandoff = useHive((s) => s.askHandoff);
  const setEffort = useHive((s) => s.setEffort);
  const setMode = useHive((s) => s.setMode);
  const codexRead = useHive((s) => s.codexModels);
  const loadCodexModels = useHive((s) => s.loadCodexModels);
  const catalog = useHive((s) => s.claudeCatalog);
  const loadClaudeModels = useHive((s) => s.loadClaudeModels);
  const now = useNow();
  // Full access picked, waiting on the user's word (7b.29): Codex would never ask first.
  const [askFull, setAskFull] = useState(false);
  // A Codex turn keeps the model, effort and preset it started with: a change made while it runs
  // reaches Codex with the next message (`turn/start`), and the box says so until the turn ends.
  // Held as the start of the turn it was made in, so the note goes with that turn.
  const [takesNext, setTakesNext] = useState<number | null>(null);
  const [text, setTextOnly] = useState(() => typed.get(session) ?? "");
  const [attached, setAttached] = useState<Attached[]>(() => kept.get(session) ?? []);
  const [refused, setRefused] = useState<string | null>(null);
  // The spend limits a send found passed, while it asks (item 211).
  // With whether the send was a Resume anyway, which Send anyway keeps (review finding 1).
  const [pastLimit, setPastLimit] = useState<{ why: string; resumeUnknown: boolean } | null>(null);
  const [sending, setSending] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  /** The box is taking the focus again itself, which is not the user coming to it. */
  const refocusing = useRef(false);
  // The message box's height: as its grip is being dragged, else as kept (item 36), else its own.
  const [dragged, setDragged] = useState<number | null>(null);
  const keptHeight = useHive((s) => s.settings?.composerHeight ?? null);
  const height = dragged ?? keptHeight;
  const [focused, setFocused] = useState(false);
  // Esc closed the command list; it opens again once the text changes (review A1).
  const [closed, setClosed] = useState(false);
  const [selected, setSelected] = useState(0);
  const [recall, setRecall] = useState<Recall | null>(null);
  // Whether the user moved the choice (the arrows, the pointer) since the text last changed.
  const [moved, setMoved] = useState(false);
  const listId = useId();
  // Every change of the text goes through here, so the command list starts afresh with it: the
  // top choice, nothing chosen by hand, open (review A1 and A5; third round B2, where a message
  // given back after a refusal kept the choice made before it was sent).
  const setText = useCallback((next: SetStateAction<string>) => {
    setTextOnly(next);
    setSelected(0);
    setMoved(false);
    setClosed(false);
  }, []);

  const busy = working(live);
  const turnStart = live?.turn.kind === "working" ? live.turn.sinceMs : null;
  /** A pick made while a Codex turn runs, which that turn does not take. */
  const later = () => {
    if (codex && turnStart !== null) setTakesNext(turnStart);
  };
  // A Code Mode session resumes only in a terminal (7b.33): its banner offers that.
  const codeMode = useHive((s) => s.facts[session]?.codeMode ?? false);
  const allowed = canSend(where) && !(codeMode && (live === undefined || live.process.kind === "asleep"));
  const unknownRefusal = live?.process.kind === "asleep" && live.refused?.kind === "unknown";

  // A Claude session with no process's list yet reads Claude Code's catalog, once a run (7b.31):
  // a file read, no process started.
  const noList = live?.info === undefined || live.info === null;
  useEffect(() => {
    if (noList && !codex) loadClaudeModels();
  }, [noList, codex, loadClaudeModels]);

  // A box that had the focus as its draft became its thread has it again (7b.29 review 5).
  useEffect(() => {
    if (refocus.delete(session)) input.current?.focus();
  }, [session]);

  // Not while a send is on its way: what the box holds then includes the message going, which a
  // return would give back to send again (review F10, re-review RR4).
  useEffect(() => {
    if (!sending) typed.set(session, text);
  }, [session, text, sending]);

  useEffect(() => {
    if (sending) return;
    if (attached.length > 0) kept.set(session, attached);
    else kept.delete(session);
  }, [session, attached, sending]);

  // A refusal heard after the user came back reaches the box they see (re-review RR6).
  useEffect(() => {
    const give = (holding: boolean) => {
      const text = typed.get(session) ?? "";
      const files = kept.get(session) ?? [];
      setText((now) => (holding && now ? now : text));
      setAttached((now) => (holding && now.length > 0 ? now : files));
    };
    showing.set(session, give);
    return () => {
      if (showing.get(session) === give) showing.delete(session);
    };
  }, [session, setText]);

  const commands = live?.info?.commands ?? [];
  const query = slashQuery(text);
  // Not over a message that cannot be sent: a textarea disabled while focused may not blur
  // (review A6).
  const matches =
    allowed && focused && query !== null && !closed ? rank(query, commands, (c) => [c.name, ...c.aliases], commands.length) : [];
  const active = Math.min(selected, Math.max(0, matches.length - 1));
  const optionId = (i: number) => `${listId}-option-${i}`;
  const activeId = matches.length > 0 ? optionId(active) : undefined;

  // The chosen command stays in view as the arrows move past the list's edge, and the top one
  // as typing changes the list; only then, so a list scrolled by hand stays where it is as the
  // session updates (review A2, third round B1).
  useEffect(() => {
    if (activeId) document.getElementById(activeId)?.scrollIntoView?.({ block: "nearest" });
  }, [activeId, query]);

  function complete(command: CommandChoice) {
    setText(`/${command.name} `);
  }

  // A resume the engine refused, or a start that failed, gives the message back, so it is not
  // lost, whether the user stayed or comes back to it (7b.9, item 54). Once a process runs, the
  // store has dropped it: a later refusal does not bring it back (third round T3). Not while the
  // send is on its way, whose end clears the box, and not for a refusal older than the message.
  const revision = live?.revision;
  useEffect(() => {
    const back = onWay.get(session);
    if (!sending && live?.process.kind === "asleep" && live.refused && back && revision !== undefined && revision > back.since) {
      onWay.delete(session);
      giveBack(session, back.text, back.attached);
    }
  }, [session, sending, revision, live?.process.kind, live?.refused]);

  async function add(files: FileList | File[]) {
    // A folder dropped reads as a file that cannot be read; the others still attach (finding 2).
    const results = await Promise.all(
      [...files].map((file) => attach(file).catch(() => `${file.name || "pasted file"} could not be read, so it was not attached.`)),
    );
    const ok = results.filter((r): r is Attached => typeof r !== "string");
    const bad = results.filter((r): r is string => typeof r === "string");
    setAttached((now) => [...now, ...ok]);
    setRefused(bad.length > 0 ? bad.join(" ") : null);
  }

  async function submit(resumeUnknown = false, pastLimitOk = false) {
    const message = text.trim();
    if ((message === "" && attached.length === 0) || sending || !allowed) return;
    // Past a spend limit, each new turn asks first (item 211), and past a hard stop of the user's
    // the session's first message does (7b.51).
    if (!pastLimitOk) {
      const spend = spendAsk(limitsPast());
      let stop: string | null = null;
      if (anyHardStop(useHive.getState().settings?.usageLimits)) {
        setSending(true);
        stop = await usageStop(session);
      }
      const why = [spend, stop].filter((w) => w !== null).join(" ");
      if (why !== "") {
        setSending(false);
        setPastLimit({ why, resumeUnknown });
        return;
      }
    }
    setPastLimit(null);
    setSending(true);
    // What is on its way is not kept for a return while it goes, or Send would send it twice
    // (review F10); a refusal puts it back, ahead of anything newer.
    typed.delete(session);
    kept.delete(session);
    // Before the send answers: the process can be live by then, and a refusal can come after it.
    // Added to one still on its way, whose refusal drops both in the engine (review finding 4).
    const before = onWay.get(session);
    onWay.set(
      session,
      before
        ? { text: [before.text, message].filter(Boolean).join("\n\n"), attached: [...before.attached, ...attached], since: before.since }
        : { text: message, attached, since: live?.revision ?? -1 },
    );
    // The uuid the sent row will carry, which keeps its files apart from another's (item 225).
    const uuid = crypto.randomUUID();
    rememberSent(session, uuid, attached);
    const sent = await send(session, message, attached.map((a) => a.attachment), resumeUnknown, uuid, pastLimitOk);
    setSending(false);
    if (!sent) {
      if (before) onWay.set(session, before);
      else onWay.delete(session);
      giveBack(session, text, attached);
    } else {
      // Only what was sent leaves the box: text typed after it during the wait stays, and a box
      // rewritten during the wait stays whole, as does a file added then (item 218).
      const sentText = text;
      setText((now) => (now === sentText ? "" : now.startsWith(sentText) ? now.slice(sentText.length).trimStart() : now));
      setAttached((now) => now.filter((a) => !attached.includes(a)));
      setRefused(null);
    }
  }

  /**
   * Up and Down through what was sent. Browsing goes on while the message brought back is
   * unchanged (an edited one is the draft), so Up does not climb a long one line by line; it
   * begins from an empty composer or its first line, where the textarea's own Up has nowhere to
   * go, and takes the draft aside. Down past the newest, or Esc, gives the draft back. True when
   * the key was taken.
   */
  function browse(e: KeyboardEvent<HTMLTextAreaElement>, browsing: boolean): boolean {
    if (e.nativeEvent.isComposing || e.shiftKey || e.altKey || e.ctrlKey || e.metaKey) return false;
    if (recall !== null && browsing) {
      const at = e.key === "ArrowUp" ? Math.min(recall.at + 1, recall.entries.length - 1) : recall.at - 1;
      if (e.key === "Escape" || (e.key === "ArrowDown" && at < 0)) {
        setText(recall.draft);
        setRecall(null);
        return true;
      }
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return false;
      setText(recall.entries[at]!);
      setRecall({ ...recall, at });
      return true;
    }
    if (e.key !== "ArrowUp" || text.slice(0, e.currentTarget.selectionStart).includes("\n")) return false;
    const { sessions, live: lives } = useHive.getState();
    const entries = history(sessions[session]?.items ?? [], lives[session], sessions[session]?.sentBefore);
    if (entries.length === 0) return false;
    setRecall({ entries, at: 0, draft: text });
    setText(entries[0]!);
    return true;
  }

  function onKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    // Tab in an empty box takes the suggested next prompt (7b.47, t635), for Enter to send.
    const suggestion = suggested(live);
    if (e.key === "Tab" && !e.shiftKey && !e.nativeEvent.isComposing && text === "" && suggestion !== null) {
      e.preventDefault();
      setText(suggestion);
      return;
    }
    // A command brought back keeps the arrows for the history, not for the command list.
    const browsing = recall !== null && text === recall.entries[recall.at];
    if (browsing && browse(e, true)) {
      e.preventDefault();
      return;
    }
    const chosen = matches[active];
    if (chosen && !e.nativeEvent.isComposing) {
      const enter = e.key === "Enter" && !e.shiftKey;
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const step = e.key === "ArrowDown" ? 1 : -1;
        setSelected((active + step + matches.length) % matches.length);
        setMoved(true);
        return;
      }
      // Tab completes the choice. Enter completes one the user moved to, or a name the typed word
      // begins; a word typed in full, or one the list only loosely matches, is sent as typed
      // (review A5). An alias counts as a name (item 63): `/cost` in full goes as `/cost`.
      const names = [chosen.name, ...chosen.aliases];
      const begins = names.some((name) => name.toLowerCase().startsWith((query ?? "").toLowerCase()));
      const whole = names.some((name) => text === `/${name}`);
      if ((e.key === "Tab" && !e.shiftKey) || (enter && !whole && (moved || begins))) {
        e.preventDefault();
        complete(chosen);
        return;
      }
      if (e.key === "Escape") {
        // Handled: the window's Esc (interrupt, or back to the hive) leaves it alone.
        e.preventDefault();
        setClosed(true);
        return;
      }
    }
    if (!browsing && browse(e, false)) {
      e.preventDefault();
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void submit();
    }
    if (e.key === "Enter" && e.shiftKey && !e.nativeEvent.isComposing && e.currentTarget.selectionStart === e.currentTarget.selectionEnd) {
      const edit = listEdit(text, e.currentTarget.selectionStart);
      if (edit) {
        e.preventDefault();
        applyEdit(e.currentTarget, edit);
      }
    }
  }

  /**
   * Makes an edit as the box's own, so Ctrl+Z takes it back; setting the box's value would clear
   * what Ctrl+Z can undo. Set by hand only where the webview has no such command. The cursor goes
   * where the edit says.
   */
  function applyEdit(box: HTMLTextAreaElement, edit: ListEdit) {
    box.setSelectionRange(edit.from, edit.to);
    if (document.execCommand?.(edit.words ? "insertText" : "delete", false, edit.words)) {
      if (box.selectionStart !== edit.cursor) box.setSelectionRange(edit.cursor, edit.cursor);
      // The command does not scroll to where it ended, measured in WebView2: a line added at the
      // box's bottom stayed below its view until the next key (item 170). Only taking the focus
      // again scrolls a box to its cursor.
      refocusing.current = true;
      box.blur();
      box.focus();
      refocusing.current = false;
      return;
    }
    setText(text.slice(0, edit.from) + edit.words + text.slice(edit.to));
    requestAnimationFrame(() => box.setSelectionRange(edit.cursor, edit.cursor));
  }

  function onPaste(e: ClipboardEvent<HTMLTextAreaElement>) {
    const files = [...e.clipboardData.files];
    if (files.length > 0) {
      e.preventDefault();
      void add(files);
      return;
    }
    const pasted = e.clipboardData.getData("text/plain").replace(/\r\n?/g, "\n");
    // Over what an attachment can hold it goes in the box, as any paste did, so nothing is lost.
    if (pasted.length < PASTE_ATTACH_MIN || new TextEncoder().encode(pasted).length > TEXT_MAX) return;
    e.preventDefault();
    setAttached((now) => {
      const before = now.filter((a) => a.name.startsWith("Pasted text")).length;
      const name = before === 0 ? "Pasted text" : `Pasted text ${before + 1}`;
      return [...now, { name, attachment: { kind: "text", title: name, text: pasted } }];
    });
  }

  function onDrop(e: DragEvent<HTMLDivElement>) {
    // Every drop is cancelled: one that is not would take the window to it, Tauri's drop handling
    // being off (review finding 1). So the box's own text goes in here, not by the webview, which
    // leaves a drop alone once the drag over it was accepted (the user's check R.2).
    e.preventDefault();
    if (!allowed) return;
    // A dragged link carries a made-up file beside its address, "<title>.download" on Windows: it
    // is a link, not a file. An image dragged from a page carries its address too, and is the file
    // (third round).
    const link = e.dataTransfer.types.includes("text/uri-list");
    const files = [...e.dataTransfer.files].filter((file) => !link || IMAGE_TYPES.includes(file.type));
    if (files.length > 0) void add(files);
    else if (e.target === input.current) insert(e.dataTransfer.getData("text/plain") || e.dataTransfer.getData("text/uri-list"));
  }

  /** Puts text dropped on the box where its cursor is, over what is selected. */
  function insert(dropped: string) {
    const box = input.current;
    // With the line ends the box counts, as typing and a paste give it (third round).
    const words = dropped.replace(/\r\n?/g, "\n");
    if (!box || !words) return;
    // Focused first: the box's own command acts on the box that has the focus (item 105).
    box.focus();
    const { selectionStart: from, selectionEnd: to } = box;
    applyEdit(box, { from, to, words, cursor: from + words.length });
  }

  function onDragOver(e: DragEvent<HTMLDivElement>) {
    e.preventDefault();
    if (!allowed) e.dataTransfer.dropEffect = "none";
  }

  // A process's own list, else Claude Code's catalog until one is warm (7b.31).
  const models = live?.info?.models ?? (catalog !== null && !("failed" in catalog) ? catalog : NO_MODELS);
  // Codex's list as read, or none: not read yet, or Codex could not list it.
  const listed = codexRead !== null && !("failed" in codexRead) ? codexRead : null;
  // A chat stays on Claude (7b.40 re-review RR2): its picker lists no Codex model.
  const chat = useHive((s) => isChatSession(s.overview, s.drafts, session));
  const codexModels = chat ? NO_CODEX : (listed?.models ?? NO_CODEX);
  // A new session picks Claude, a local server or Codex; one started stays on its own (item 259,
  // and 7b.29 for Codex).
  const fresh = draft?.start.kind === "new";
  // Read when a new session's or a Codex session's box or picker takes the focus, as a Claude
  // session's process is warmed then: never only because a view showed.
  const wantCodex = () => {
    // A chat lists no Codex model, so it reads none (7b.40 third round).
    if ((fresh && !chat) || codex) loadCodexModels();
  };
  const server = sessionServer(servers, fresh, choices?.local ?? null, live?.local ?? recordedServer, live?.model ?? facts?.model ?? placedModel);
  // A Codex session's model: the one chosen, else the one it runs or last ran on, else Codex's
  // default.
  const codexModel =
    choices?.model ?? live?.model ?? facts?.model ?? listed?.defaultModel ?? null;
  // An Antigravity session's model: the one chosen, else the one it runs on, else agy's default.
  const agyModel = choices?.model ?? live?.model ?? "";
  const model = agy ? agyChoice(agyModel) : codex ? (codexModel ? codexChoice(codexModel) : "") : server ? localChoice(server.id) : (choices?.model ?? "");
  // Auto mode's safety check does not run on a local server (the user's report, 2026-11-11), so a
  // session on one is not offered it; core never starts one in it either.
  // Codex's sandbox not set up, its Default runs read-only (seen 2026-11-12 on 0.167.2): the
  // picker says so (the user's choice, 7b.29).
  const sandboxOff = listed?.sandboxReady === false;
  const presets = sandboxOff
    ? CODEX_MODES.map((m) => (m.value === CODEX_DEFAULT_MODE || m.value === "sandboxed" ? { ...m, label: `${m.label} (read-only here)` } : m))
    : CODEX_MODES;
  const agyModes = agyLists.modes.length > 0 ? agyLists.modes.map((m) => ({ value: m.value, label: m.name })) : AGY_DEFAULT_MODES;
  const modes = agy ? agyModes : codex ? presets : server ? MODES.filter((m) => m.value !== "auto") : MODES;
  const claudeModels = models.map((m) => (
    <option key={m.value} value={m.value}>
      {m.label}
    </option>
  ));
  const codexOptions = codexModels.map((m) => (
    <option key={m.value} value={codexChoice(m.value)}>
      {listed?.defaultModel === m.value ? `${m.label} (default)` : m.label}
    </option>
  ));
  // Antigravity's group (7b.38, the user's choice of 2026-12-01): its default model, then the
  // models the newest session read; a chat stays on Claude.
  const agyOffered = agyInstalled && !chat;
  const agyOptions = [
    <option key="" value={agyChoice("")}>
      Antigravity, default model
    </option>,
    ...agyLists.models.map((m) => (
      <option key={m.value} value={agyChoice(m.value)}>
        {m.name}
      </option>
    )),
  ];
  const agyKnown = agyModel === "" || agyLists.models.some((m) => m.value === agyModel);
  // Unpicked and asleep, the mode the transcript last recorded, which a resume starts in (item 210);
  // a Codex session's preset, likewise from its rollout (7b.29).
  // A process's mode counts only when it is this engine's: a draft that switched engine may show
  // the warm process of the one it left (7b.29 review finding 1).
  const livePreset = recordedPreset(live?.mode);
  const asked = agy
    ? (choices?.mode ?? live?.mode ?? "default")
    : codex
      ? (choices?.mode ?? livePreset ?? recordedPreset(facts?.mode) ?? CODEX_DEFAULT_MODE)
      : (choices?.mode ?? (livePreset === null ? live?.mode : null) ?? recordedMode(facts?.mode) ?? "default");
  // On a local server Auto is never what runs: core starts the session in the default mode.
  const mode = server && asked === "auto" ? "default" : asked;
  // A running process's level as Hive knows it: the one it started with or set, or one read back
  // after a typed /effort; asleep, the one chosen for the next start. Nothing is read just to
  // show it (decided 2026-10-23: the live bench replays a recording exactly), so a process left
  // at the CLI's own level shows "Default effort".
  // Only a process of this engine's counts, as for the mode (a Codex process's mode is always a
  // preset; 7b.29 re-review RR2): the one a draft left shows nothing of its effort. Its model
  // never decides the levels, the switch having picked one.
  const ownLive = codex ? livePreset !== null : livePreset === null;
  const running = live?.process.kind === "live" && ownLive;
  // An Antigravity session's levels are agy's thinking levels, the same for every model (7b.38).
  const levels = agy
    ? agyLists.thought.map((t) => t.value)
    : codex
      ? effortLevels(codexModels, codexModel, live?.model ?? null)
      : effortLevels(models, choices?.model ?? null, live?.model ?? null);
  // A model that takes no level shows none, whatever was reported before it was chosen.
  const effort = levels.length === 0 ? "" : ((running ? live.effort : choices?.effort) ?? "");
  const efforts = effort && !levels.includes(effort) ? [effort, ...levels] : levels;
  const levelLabel = (level: string) => {
    if (!agy) return effortLabel(level);
    return `${agyLists.thought.find((t) => t.value === level)?.name ?? level} thinking`;
  };
  // A mode agy runs in that its kept list lacks still shows.
  const shownModes = agy && !modes.some((m) => m.value === mode) ? [{ value: mode, label: mode }, ...modes] : modes;
  const readout = [
    facts?.context != null ? tokens(facts.context) : null,
    // A local session shows tokens, no dollars (item 261), and so does a Codex one, which spend
    // leaves out until its pricing is decided (7b.28).
    // Nor an Antigravity one, whose plan Hive does not price (7b.38).
    live && live.local == null && !codex && !agy ? dollars(live.spendUsd) : null,
  ]
    .filter((part): part is string => part !== null)
    .join(" · ");

  return (
    <div className="composer-area" onDragEnter={onDragOver} onDragOver={onDragOver} onDrop={onDrop}>
      {busy && live?.turn.kind === "working" && (
        <div className="working-line mono" role="status">
          <span className="pill-dot running pulse" aria-hidden="true" />
          Working · {runningFor(live.turn.sinceMs, now)} · Esc to interrupt
        </div>
      )}
      {live?.notice && (
        <div className="composer-notice" role="alert">
          {live.notice}
          {unknownRefusal && (
            <button type="button" className="button" onClick={() => void submit(true)}>
              Resume anyway
            </button>
          )}
        </div>
      )}
      {refused && (
        <div className="composer-notice" role="alert">
          {refused}
          <button type="button" className="button" onClick={() => setRefused(null)}>
            Dismiss
          </button>
        </div>
      )}
      {agy && !draft && unloaded && live?.process.kind !== "live" && live?.process.kind !== "starting" && (
        <div className="composer-notice">
          Antigravity keeps this conversation.
          <button type="button" className="button accent" disabled={!allowed} onClick={() => loadConversation(session)}>
            Load conversation
          </button>
        </div>
      )}
      {askFull && (
        <div className="composer-notice" role="alert">
          Full access: Codex runs commands and changes files anywhere on this computer, and never asks first.
          <button
            type="button"
            className="button accent"
            onClick={() => {
              setAskFull(false);
              setMode(session, FULL_ACCESS);
              later();
            }}
          >
            Use Full access
          </button>
          <button type="button" className="button" onClick={() => setAskFull(false)}>
            Keep {modes.find((m) => m.value === mode)?.label ?? "the current"}
          </button>
        </div>
      )}
      {codex && turnStart !== null && takesNext === turnStart && (
        <div className="composer-notice" role="status">
          Codex takes the change from your next message: the turn running keeps the settings it started with.
        </div>
      )}
      {pastLimit && (
        <div className="composer-notice" role="alert">
          {`${pastLimit.why} Send anyway?`}
          <button type="button" className="button accent" onClick={() => void submit(pastLimit.resumeUnknown, true)}>
            Send anyway
          </button>
          <button type="button" className="button" onClick={() => setPastLimit(null)}>
            Not now
          </button>
        </div>
      )}
      <CompactBanner session={session} />
      <div className="composer-row">
        <div className={`composer${allowed ? "" : " disabled"}`}>
          <ComposerGrip input={input} onDrag={setDragged} />
          {matches.length > 0 && (
            <ul id={listId} className="slash-list" role="listbox" aria-label="Slash commands">
              {matches.map((command, i) => (
                <li
                  key={command.name}
                  id={optionId(i)}
                  role="option"
                  aria-selected={i === active}
                  className={i === active ? "active" : ""}
                  onPointerEnter={() => {
                    setSelected(i);
                    setMoved(true);
                  }}
                  // Keeps the focus in the message, so the list does not close before the click.
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => complete(command)}
                >
                  <span className="slash-name mono">
                    /{command.name}
                    {command.hint && <span className="slash-hint"> {command.hint}</span>}
                    {command.aliases.length > 0 && <span className="slash-hint"> also {command.aliases.map((a) => `/${a}`).join(", ")}</span>}
                  </span>
                  {command.description && <span className="slash-detail">{command.description}</span>}
                </li>
              ))}
            </ul>
          )}
          {attached.length > 0 && (
            <ul className="composer-attachments" aria-label="Attachments">
              {attached.map((a, i) => (
                <li key={`${a.name}-${i}`} className={attachedClass(a)}>
                  <AttachedPreview attached={a} />
                  <button
                    type="button"
                    className="attachment-remove"
                    aria-label={`Remove ${a.name}`}
                    onClick={() => setAttached((now) => now.filter((_, j) => j !== i))}
                  >
                    ×
                  </button>
                </li>
              ))}
            </ul>
          )}
          <textarea
            ref={input}
            className="composer-input"
            aria-label="Message"
            data-session={session}
            rows={2}
            style={height === null ? undefined : { height }}
            value={text}
            disabled={!allowed}
            placeholder={allowed ? placeholder(live, draft) : "This session is live in another window"}
            aria-autocomplete="list"
            aria-controls={matches.length > 0 ? listId : undefined}
            aria-activedescendant={activeId}
            onChange={(e) => {
              setText(e.target.value);
            }}
            onInput={(e) => {
              // Chromium's undo of a replace leaves the text it brought back selected, so the next
              // key would replace it: after a renumbering's Ctrl+Z, the moved lines (item 226).
              // The cursor goes to the selection's end instead, as after typing.
              const kind = (e.nativeEvent as InputEvent).inputType;
              const box = e.currentTarget;
              if ((kind === "historyUndo" || kind === "historyRedo") && box.selectionStart !== box.selectionEnd) {
                box.setSelectionRange(box.selectionEnd, box.selectionEnd);
              }
            }}
            onKeyDown={onKeyDown}
            onPaste={onPaste}
            onFocus={() => {
              setFocused(true);
              if (!refocusing.current) {
                warm(session);
                wantCodex();
              }
            }}
            onBlur={() => setFocused(false)}
          />
          <div className="composer-bar">
            {!codex && (
              <Tip text="Attach a file, an image or a PDF">
                <button type="button" className="button bare" disabled={!allowed} onClick={() => picker.current?.click()}>
                  Attach
                </button>
              </Tip>
            )}
            <input
              ref={picker}
              type="file"
              multiple
              hidden
              aria-label="Attach files"
              onChange={(e) => {
                if (e.target.files) void add(e.target.files);
                e.target.value = "";
              }}
            />
            <Tip text={codexRead !== null && "failed" in codexRead && ((fresh && !chat) || codex) ? `The model for this session. Codex's models are not listed: ${codexRead.failed}` : "The model for this session"}>
              <select
                aria-label="Model"
                className="composer-select"
                value={model}
                disabled={!allowed}
                onFocus={wantCodex}
                onChange={(e) => {
                  if (e.target.value === HANDOFF_CHOICE) void askHandoff(session);
                  else {
                    setModel(session, e.target.value);
                    later();
                  }
                }}
              >
                {agy && !fresh ? (
                  // An Antigravity session lists agy's models only: its engine is its own (7b.38).
                  <>
                    {!agyKnown && <option value={model}>{agyModel}</option>}
                    {agyOptions}
                  </>
                ) : codex && !fresh ? (
                  // A Codex session lists Codex's models only: its engine is its own (7b.29).
                  <>
                    {model && !codexModels.some((m) => codexChoice(m.value) === model) && (
                      <option value={model}>{codexModel}</option>
                    )}
                    {!model && <option value="">Codex's default</option>}
                    {codexOptions}
                  </>
                ) : server && !fresh ? (
                  // On a local server only that server shows: a session's server is fixed for its life.
                  <option value={localChoice(server.id)}>{server.name}</option>
                ) : (
                  <>
                    <option value="">{codex ? "Claude's default" : (live?.model ?? facts?.model ?? "Model")}</option>
                    {/* A model typed with /model may be one the list does not name (7b.9, item 55). */}
                    {model && !server && !codex && !models.some((m) => m.value === model) && <option value={model}>{model}</option>}
                    {model && codex && !codexModels.some((m) => codexChoice(m.value) === model) && <option value={model}>{codexModel}</option>}
                    {model && agy && !agyKnown && <option value={model}>{agyModel}</option>}
                    {fresh && (servers.length > 0 || codexModels.length > 0 || agyOffered) ? (
                      <>
                        <optgroup label="Claude">{claudeModels}</optgroup>
                        {servers.length > 0 && (
                          <optgroup label="Local">
                            {servers.map((s) => (
                              <option key={s.id} value={localChoice(s.id)}>
                                {s.name}
                              </option>
                            ))}
                          </optgroup>
                        )}
                        {codexModels.length > 0 && <optgroup label="Codex">{codexOptions}</optgroup>}
                        {agyOffered && <optgroup label="Antigravity">{agyOptions}</optgroup>}
                      </>
                    ) : (
                      claudeModels
                    )}
                  </>
                )}
                {/* A started session's model and server are its own; another is a new session (item 262).
                    A Codex session hands off too since 7b.31; its handoff is found by its text (Handoff.tsx). */}
                {/* An Antigravity session's handoff comes with its agents (7b.39). */}
                {!fresh && !agy && (live || facts) && <option value={HANDOFF_CHOICE}>Continue on another model...</option>}
              </select>
            </Tip>
            <Tip text={agy ? "How much the model thinks" : "How much effort the model puts in"}>
              <select
                aria-label="Effort"
                className="composer-select"
                value={effort}
                disabled={!allowed || efforts.length === 0}
                onChange={(e) => {
                  setEffort(session, e.target.value);
                  later();
                }}
              >
                <option value="">{efforts.length === 0 ? (agy ? "Default thinking" : "No effort levels") : agy ? "Default thinking" : "Default effort"}</option>
                {efforts.map((level) => (
                  <option key={level} value={level}>
                    {levelLabel(level)}
                  </option>
                ))}
              </select>
            </Tip>
            <Tip
              text={
                agy
                  ? "What Antigravity may do without asking"
                  : !codex
                  ? "What Claude may do without asking"
                  : sandboxOff
                    ? "What Codex may do without asking. Codex's Windows sandbox is not set up on this computer, so Default runs read-only"
                    : "What Codex may do without asking"
              }
            >
              <select
                aria-label="Permission mode"
                className="composer-select"
                value={mode}
                disabled={!allowed}
                onChange={(e) => {
                  if (codex && e.target.value === FULL_ACCESS && mode !== FULL_ACCESS) setAskFull(true);
                  else {
                    setMode(session, e.target.value);
                    later();
                  }
                }}
              >
                {shownModes.map((m) => (
                  <option key={m.value} value={m.value}>
                    {m.label}
                  </option>
                ))}
              </select>
            </Tip>
            <FoldSwitch session={session} />
            <span className="composer-readout mono">{readout}</span>
            {busy && (
              <button type="button" className="button" onClick={() => interrupt(session)}>
                Stop
              </button>
            )}
            {(!busy || text.trim() !== "" || attached.length > 0) && (
              <button
                type="button"
                className="button accent"
                disabled={!allowed || sending || (text.trim() === "" && attached.length === 0)}
                onClick={() => void submit()}
              >
                Send
              </button>
            )}
          </div>
        </div>
        <MessageJumps session={session} />
      </div>
    </div>
  );
}
