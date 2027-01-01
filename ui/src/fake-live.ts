// The fake shell's session engine: live states, streamed text and transcript growth, enough for
// the UI tests and the browser preview. Tests play a turn by hand (`reply`, `ask`); the preview
// plays one by itself after every send (`autoReply`).

import type {
  Choice,
  Item,
  LiveState,
  Outgoing,
  ContextBreakdown,
  PermissionCard,
  PlanUsage,
  AgyChoices,
  AgyUsage,
  CodexModels,
  CodexUsage,
  Question,
  SessionPage,
  ProposalCard,
  Proposed,
  ElicitationCard,
  SiteAnswer,
  SiteCard,
  Target,
  TextDelta,
  Whereabouts,
} from "./generated/core";
import { CODEX_MODES } from "./chat/live";
import type { CloseAsked, GrewEvent, Renamed, Unsubscribe } from "./ipc";

export type FakeLive = {
  liveStates(): Promise<LiveState[]>;
  warm(target: Target): Promise<void>;
  send(target: Target, message: Outgoing, pastLimit?: boolean): Promise<void>;
  /** Why each session's messages wait on Send anyway (7b.51), until one is sent past it. */
  pastLimits: Record<string, string>;
  pastLimit(target: Target): Promise<string | null>;
  answer(session: string, requestId: string, choice: Choice): Promise<void>;
  /** The user's word on a preview site card, as the engine takes it (Phase 7b.6). */
  answerSite(session: string, requestId: string, answer: SiteAnswer): void;
  /** The user's word on an agent card (item 264), as the engine takes it. */
  answerAgent(session: string, requestId: string, answer: SiteAnswer): void;
  /** A session asks to start an agent, as a session's start_agent call does before the card. */
  askAgent(session: string, card: import("./generated/core").AgentCard): void;
  interrupt(session: string): Promise<void>;
  cancelQueued(session: string, message: string): Promise<boolean>;
  sendNow(session: string, message: string): Promise<void>;
  /** Messages the fake's turn has taken in, so a withdrawal of one answers false. */
  takenIn: Set<string>;
  setModel(session: string, model: string): Promise<void>;
  setEffort(session: string, level: string): Promise<void>;
  setMode(session: string, mode: string): Promise<void>;
  stopSession(session: string): Promise<void>;
  restartSession(target: Target): Promise<void>;
  whereabouts(session: string): Promise<Whereabouts>;
  followSession(session: string): Promise<void>;
  pickFolder(purpose?: "default"): Promise<string | null>;
  closeShown(): Promise<void>;
  quit(): Promise<void>;
  onLive(handler: (state: LiveState) => void): Promise<Unsubscribe>;
  onRenamed(handler: (renamed: Renamed) => void): Promise<Unsubscribe>;
  onText(handler: (delta: TextDelta) => void): Promise<Unsubscribe>;
  onGrew(handler: (event: GrewEvent) => void): Promise<Unsubscribe>;
  onCloseAsked(handler: (asked: CloseAsked) => void): Promise<Unsubscribe>;
  onPlanUsage(handler: (usage: PlanUsage) => void): Promise<Unsubscribe>;
  onCodexUsage(handler: (usage: CodexUsage) => void): Promise<Unsubscribe>;
  onCodexModels(handler: (models: CodexModels) => void): Promise<Unsubscribe>;
  onAgyChoices(handler: (choices: AgyChoices) => void): Promise<Unsubscribe>;
  onAgyUsage(handler: (usage: AgyUsage) => void): Promise<Unsubscribe>;
  onContext(handler: (breakdown: ContextBreakdown) => void): Promise<Unsubscribe>;
  readContext(session: string): Promise<void>;
  setRemoteControl(session: string, enabled: boolean, name: string | null): Promise<void>;
  /** The live state as the engine holds it. */
  liveState(session: string): LiveState | undefined;
  /** Adds rows to the session's transcript, its turn running on. */
  grow(session: string, items: Item[]): void;
  /** Streams `text` as the session's reply, lands the prompt and the reply, and ends the turn. */
  reply(session: string, text: string): void;
  /** Streams text into the reply being written, without ending the turn. */
  stream(session: string, messageId: string, text: string): void;
  /** Sends one delta as core would, its number given (item 222). */
  emitText(delta: TextDelta): void;
  /** Opens a permission card for a Bash command. */
  ask(session: string, command: string, rule?: string): PermissionCard;
  /** Opens AskUserQuestion's question card. */
  askQuestions(session: string, questions: Question[]): PermissionCard;
  /** Opens a preview site card: the session asked to open `url` on a host not this computer's. */
  askSite(session: string, url: string): SiteCard;
  /** Opens a proposal card: the session proposed `change` to `project`'s notes (Phase 7b.7). */
  propose(session: string, project: string, change: Proposed): ProposalCard;
  /** Takes a proposal card the user answered, as the engine does; throws when it is gone. */
  takeProposal(session: string, requestId: string): ProposalCard;
  /** An MCP server's question to the user, on a card (7b.35). */
  elicit(session: string, card: Omit<ElicitationCard, "requestId" | "sinceMs">): ElicitationCard;
  /** The card asked under `requestId`, if it still is. */
  elicitation(session: string, requestId: string): ElicitationCard | undefined;
  /** The answered question's card, taken; refused when none is asked under `requestId`. */
  takeElicitation(session: string, requestId: string): ElicitationCard;
  /** Sessions live in another window, by id. */
  elsewhere: Set<string>;
  /** Whether live status is unknown. */
  unknown: boolean;
  /** What the folder picker answers. */
  folder: string | null;
  /** The shell asks to confirm a close; by default for a session at work. */
  askClose(asked?: CloseAsked): void;
  /** Delivers a live state as the shell's event would, as it is. */
  emitState(state: LiveState): void;
  /** Delivers the plan's usage as the shell's event would. */
  emitUsage(usage: PlanUsage): void;
  /** Delivers Codex's limits as the shell's event would (7b.30). */
  emitCodexUsage(usage: CodexUsage): void;
  emitCodexModels(models: CodexModels): void;
  /** Delivers Antigravity's lists as the shell's event would (7b.38). */
  emitAgyChoices(choices: AgyChoices): void;
  /** Delivers a usage read of Antigravity's as the shell's event would (7b.39). */
  emitAgyUsage(usage: AgyUsage): void;
  /** Delivers a context breakdown as the shell's event would. */
  emitContext(breakdown: ContextBreakdown): void;
};

export type LiveOptions = {
  now: number;
  /** Whether the overview shows a session live (busy or idle), as the live listing would. */
  listed?: (session: string) => boolean;
  calls: string[];
  /** The session's items as the fake's transcript holds them; new rows are added here. */
  open: Map<string, Item[]>;
  /** Plays each turn by itself after a send (the browser preview). */
  autoReply?: boolean;
  /** Event listeners register only once this settles. */
  listenGate?: Promise<void>;
};

/** p29's questions, which the preview asks. */
export const SAMPLE_QUESTIONS: Question[] = [
  {
    id: null,
    question: "Pick a color",
    header: "Color",
    multiSelect: false,
    options: [
      { label: "Red", description: "Warm", preview: null },
      { label: "Blue", description: "Cool", preview: null },
    ],
  },
  {
    id: null,
    question: "Pick sizes",
    header: "Sizes",
    multiSelect: true,
    options: [
      { label: "Small", description: "S", preview: null },
      { label: "Large", description: "L", preview: null },
    ],
  },
];

/** p33's question, whose options carry previews, and an option without one; the preview asks it. */
export const PREVIEW_QUESTIONS: Question[] = [
  {
    id: null,
    question: "Pick a layout",
    header: "Layout",
    multiSelect: false,
    options: [
      {
        label: "Grid",
        description: "Tiles in rows",
        preview: "# Grid\n\n| Tile A | Tile B | Tile C |\n|--------|--------|--------|\n| Tile D | Tile E | Tile F |",
      },
      { label: "List", description: "One per line", preview: "# List\n\n- First item\n- Second item" },
      { label: "Cards", description: "Not drawn yet", preview: null },
    ],
  },
];

/** Codex's presets as core names them (7b.29), from the composer's own list. */
const CODEX_PRESETS = CODEX_MODES.map((m) => m.value);

export function createFakeLive(options: LiveOptions): FakeLive {
  const { calls, open } = options;
  const states = new Map<string, LiveState>();
  const liveHandlers = new Set<(state: LiveState) => void>();
  const renamedHandlers = new Set<(renamed: Renamed) => void>();
  /** The Codex threads named so far: a draft's first message names the next (7b.29). */
  let threads = 0;
  const textHandlers = new Set<(delta: TextDelta) => void>();
  const grewHandlers = new Set<(event: GrewEvent) => void>();
  const closeHandlers = new Set<(asked: CloseAsked) => void>();
  const usageHandlers = new Set<(usage: PlanUsage) => void>();
  const codexUsageHandlers = new Set<(usage: CodexUsage) => void>();
  const codexModelsHandlers = new Set<(models: CodexModels) => void>();
  const agyChoicesHandlers = new Set<(choices: AgyChoices) => void>();
  const agyUsageHandlers = new Set<(usage: AgyUsage) => void>();
  const contextHandlers = new Set<(breakdown: ContextBreakdown) => void>();
  let revision = 0;
  let serial = 0;
  /** The deltas sent, counted as core counts them (item 222). */
  let deltaSerial = 0;

  async function listener<T>(handlers: Set<(value: T) => void>, handler: (value: T) => void) {
    await options.listenGate;
    // One entry per subscription, as Tauri's `listen` registers each call apart.
    const entry = (value: T) => handler(value);
    handlers.add(entry);
    return () => {
      handlers.delete(entry);
    };
  }

  function blank(session: string): LiveState {
    return {
      session,
      revision: 0,
      textSeq: 0,
      process: { kind: "asleep" },
      turn: { kind: "idle" },
      model: null,
      mode: null,
      effort: null,
      typedModel: null,
      cards: [],
      decisions: [],
      sent: [],
      spendUsd: 0,
      local: null,
      agentCards: [],
      agents: [],
      agentOf: null,
      turns: 0,
      jobs: [],
      foreground: [],
      overlay: null,
      notice: null,
      refused: null,
      info: null,
      sites: [],
      proposals: [], elicitations: [],
    };
  }

  function state(session: string): LiveState {
    let found = states.get(session);
    if (!found) {
      found = blank(session);
      states.set(session, found);
    }
    return found;
  }

  function emit(session: string) {
    const current = state(session);
    current.revision = ++revision;
    const copy = structuredClone(current);
    liveHandlers.forEach((h) => h(structuredClone(copy)));
  }

  function up(target: Target) {
    const current = state(target.session);
    if (current.process.kind === "live") return;
    current.process = { kind: "live", pid: 4242, sinceMs: Date.now() };
    current.notice = null;
    if (target.engine === "codex") {
      // As core: Codex's default model when none is chosen, the default preset when no preset.
      current.model = target.model ?? "gpt-6-luna";
      current.mode = target.mode && CODEX_PRESETS.includes(target.mode) ? target.mode : "workspace-write";
      current.effort = target.effort;
      current.info = null;
      return;
    }
    current.model = target.model ?? "claude-opus-5-5";
    current.mode = target.mode ?? "default";
    // As the engine: known when started with one, else unknown (nothing reads it just to show it).
    current.effort = target.effort;
    current.info = {
      version: "2.1.296",
      models: [
        { value: "default", label: "Default (recommended)", description: null, resolved: "claude-opus-5-5", efforts: ["low", "medium", "high", "xhigh", "max"] },
        { value: "opus", label: "Opus", description: null, resolved: "claude-opus-5-5", efforts: ["low", "medium", "high", "xhigh", "max"] },
        { value: "haiku", label: "Haiku", description: null, resolved: "claude-haiku-4-5", efforts: [] },
      ],
      commands: [
        { name: "compact", description: "Compact the conversation", hint: null, aliases: [] },
        { name: "context", description: "Show what fills the context window", hint: null, aliases: [] },
        { name: "cost", description: "Show the session's spend", hint: null, aliases: [] },
        { name: "review", description: "Review a pull request", hint: "[pr]", aliases: [] },
      ],
    };
  }

  function grow(session: string, items: Item[]) {
    const shown = open.get(session);
    const event: GrewEvent = { session, changes: [], opened: null, error: null };
    if (shown) {
      shown.push(...items);
      event.changes = items.map((item) => ({ op: "upsert", item }));
    } else {
      open.set(session, [...items]);
      const page: SessionPage = { session, items: [...items], more: false, complete: true };
      event.opened = page;
    }
    grewHandlers.forEach((h) => h(structuredClone(event)));
  }

  function nextPos(session: string): number {
    const items = open.get(session);
    return items && items.length > 0 ? items[items.length - 1]!.pos + 1000 : 0;
  }

  const live: FakeLive = {
    elsewhere: new Set(),
    unknown: false,
    folder: "E:\\dev\\new-project",

    async liveStates() {
      calls.push("liveStates");
      return [...states.values()].map((s) => structuredClone(s));
    },
    async warm(target) {
      calls.push(`warm ${target.session} ${target.start.kind}`);
      up(target);
      emit(target.session);
    },
    pastLimits: {},
    async pastLimit(target) {
      return live.pastLimits[target.session] ?? null;
    },
    async send(target, message, pastLimit = false) {
      if (pastLimit) {
        calls.push(`pastLimit ${target.session}`);
        delete live.pastLimits[target.session];
      }
      // As core: past a hard stop, nothing goes without the user's Send anyway.
      const why = live.pastLimits[target.session];
      if (why !== undefined) throw `Not sent. ${why}`;
      calls.push(`send ${target.session} ${target.start.kind} ${message.text}`);
      if (live.elsewhere.has(target.session) && target.start.kind === "resume") {
        throw "This session is live in another window, so Hive did not resume it.";
      }
      up(target);
      const current = state(target.session);
      const working = current.turn.kind === "working";
      current.sent.push({
        uuid: message.uuid,
        text: message.text,
        attachments: message.attachments.length,
        sentMs: options.now,
        joinedTurn: working,
      });
      current.turn = { kind: "working", sinceMs: options.now };
      emit(target.session);
      // As core (7b.29): a Codex draft's first message starts its thread, and the draft is
      // renamed to the thread Codex named, the UI told before the thread's first state.
      let session = target.session;
      if (target.engine === "codex" && target.start.kind === "new") {
        session = `codex-thread-${++threads}`;
        states.delete(target.session);
        current.session = session;
        states.set(session, current);
        const renamed = { from: target.session, to: session };
        renamedHandlers.forEach((h) => h({ ...renamed }));
        emit(session);
      }
      if (options.autoReply && !working) {
        // The preview asks back when told to, so the question card can be tried.
        if (/\bask me\b/i.test(message.text)) {
          const questions = /\bpreviews?\b/i.test(message.text) ? PREVIEW_QUESTIONS : SAMPLE_QUESTIONS;
          setTimeout(() => live.askQuestions(session, questions), 400);
        } else setTimeout(() => live.reply(session, `You said: ${message.text}`), 400);
      }
    },
    async answer(session, requestId, choice) {
      // The answers, and a deny's message, are part of what is checked when there are any.
      // Notes only when there are any, so an answer with none reads as it did before item 239.
      const noted = choice.kind === "answers" && Object.keys(choice.notes).length > 0 ? ` notes ${JSON.stringify(choice.notes)}` : "";
      const said = choice.kind === "answers" ? JSON.stringify(choice.answers) + noted : choice.kind === "deny" ? choice.message : null;
      calls.push(`answer ${session} ${requestId} ${choice.kind}${said ? ` ${said}` : ""}`);
      const current = state(session);
      const card = current.cards.find((c) => c.requestId === requestId);
      if (!card) throw "That request was already answered or withdrawn.";
      // As the engine does: a question is answered or skipped, a permission is not answered.
      const asks = card.questions.length > 0;
      if (asks && (choice.kind === "allow" || choice.kind === "always")) throw "That request is a question: answer it or skip it.";
      if (!asks && choice.kind === "answers") throw "That request is not a question.";
      current.cards = current.cards.filter((c) => c.requestId !== requestId);
      const names = { allow: "allowed", always: "always", deny: "denied", answers: "answered" } as const;
      current.decisions.push({
        toolUseId: card.toolUseId,
        tool: card.tool,
        choice: names[choice.kind],
        rule: choice.kind === "always" ? card.rule : null,
        waitedMs: Math.max(0, Date.now() - card.sinceMs),
      });
      emit(session);
      if (options.autoReply && choice.kind === "answers") {
        const said = Object.entries(choice.answers).map(([q, a]) => `${q}: ${a}`);
        setTimeout(() => live.reply(session, `You answered. ${said.join("; ")}`), 400);
      }
    },
    answerSite(session, requestId, answer) {
      const current = state(session);
      const card = current.sites.find((s) => s.requestId === requestId);
      if (!card) throw "That site card was already answered or withdrawn.";
      // As the engine: an allow opens every page waiting on the host, always every page waiting.
      current.sites = current.sites.filter(
        (s) => s.requestId !== requestId && (answer === "deny" || (answer === "allow" && s.host !== card.host)),
      );
      calls.push(`site ${answer === "deny" ? "refused" : answer === "always" ? "always allowed" : "allowed"}`);
      emit(session);
    },
    answerAgent(session, requestId, answer) {
      const current = state(session);
      if (!current.agentCards.some((c) => c.requestId === requestId)) throw "No agent card waits under that id: the call may have ended.";
      // As the engine: always lets every start waiting go too.
      current.agentCards = answer === "always" ? [] : current.agentCards.filter((c) => c.requestId !== requestId);
      calls.push(`agent ${answer === "deny" ? "refused" : answer === "always" ? "always allowed" : "allowed"}`);
      emit(session);
    },
    askAgent(session, card) {
      const current = state(session);
      current.agentCards = [...current.agentCards, card];
      emit(session);
    },
    takenIn: new Set<string>(),
    async cancelQueued(session, message) {
      calls.push(`cancelQueued ${session} ${message}`);
      const current = state(session);
      if (!current.sent.some((s) => s.uuid === message)) throw "That message is no longer waiting.";
      if (live.takenIn.has(message)) return false;
      current.sent = current.sent.filter((s) => s.uuid !== message);
      emit(session);
      return true;
    },
    async sendNow(session, message) {
      calls.push(`sendNow ${session} ${message}`);
      const current = state(session);
      if (!current.sent.some((s) => s.uuid === message)) throw "That message is no longer waiting.";
      if (current.turn.kind !== "working") throw "Nothing is running: the message goes on its own.";
    },
    async interrupt(session) {
      calls.push(`interrupt ${session}`);
      const current = state(session);
      if (current.turn.kind !== "working") throw "Nothing is running.";
      current.turn = { kind: "idle" };
      current.cards = [];
      current.turns += 1;
      emit(session);
    },
    async setModel(session, model) {
      calls.push(`setModel ${session} ${model}`);
      state(session).model = model;
      emit(session);
    },
    async setEffort(session, level) {
      calls.push(`setEffort ${session} ${level}`);
      state(session).effort = level;
      emit(session);
    },
    async setMode(session, mode) {
      calls.push(`setMode ${session} ${mode}`);
      state(session).mode = mode;
      emit(session);
    },
    async stopSession(session) {
      calls.push(`stopSession ${session}`);
      const current = state(session);
      current.process = { kind: "asleep" };
      current.turn = { kind: "idle" };
      emit(session);
    },
    async restartSession(target) {
      calls.push(`restartSession ${target.session} ${target.start.kind}`);
      // As the engine refuses it.
      const current = states.get(target.session);
      if (current && current.turn.kind === "working") throw "A turn is running: stop it, or let it end, then restart.";
      up(target);
      emit(target.session);
    },
    async whereabouts(session) {
      calls.push(`whereabouts ${session}`);
      if (live.unknown) return { kind: "unknown" };
      if (states.get(session)?.process.kind === "live") return { kind: "inHive" };
      // A session the listing shows live under a process Hive did not start is live elsewhere.
      if (live.elsewhere.has(session) || options.listed?.(session)) return { kind: "elsewhere", busy: false };
      return { kind: "notLive" };
    },
    async followSession(session) {
      calls.push(`followSession ${session}`);
    },
    async pickFolder(purpose) {
      calls.push(purpose ? `pickFolder ${purpose}` : "pickFolder");
      return live.folder;
    },
    async closeShown() {
      calls.push("closeShown");
    },
    async quit() {
      calls.push("quit");
    },
    onLive: (handler) => listener(liveHandlers, handler),
    onRenamed: (handler) => listener(renamedHandlers, handler),
    onText: (handler) => listener(textHandlers, handler),
    onGrew: (handler) => listener(grewHandlers, handler),
    onCloseAsked: (handler) => listener(closeHandlers, handler),
    onPlanUsage: (handler) => listener(usageHandlers, handler),
    onCodexUsage: (handler) => listener(codexUsageHandlers, handler),
    onCodexModels: (handler) => listener(codexModelsHandlers, handler),
    onAgyChoices: (handler) => listener(agyChoicesHandlers, handler),
    onAgyUsage: (handler) => listener(agyUsageHandlers, handler),
    onContext: (handler) => listener(contextHandlers, handler),

    // As the engine does: a session with no process is refused, and none is started for it.
    async setRemoteControl(session, enabled, name) {
      calls.push(`setRemoteControl ${session} ${enabled} ${name ?? "-"}`);
      if (states.get(session)?.process.kind !== "live") throw "The session has no process running.";
      const current = state(session);
      if (!enabled) {
        delete current.remote;
        emit(session);
        return;
      }
      // As p35: starting, then the bridge ready with the link, then connected.
      current.remote = { state: "starting", url: null };
      emit(session);
      queueMicrotask(() => {
        if (!current.remote) return;
        current.remote = { state: "ready", url: "https://remote-control.localhost/session" };
        emit(session);
        queueMicrotask(() => {
          if (!current.remote) return;
          current.remote = { ...current.remote, state: "connected" };
          emit(session);
        });
      });
    },
    async readContext(session) {
      calls.push(`readContext ${session}`);
      if (states.get(session)?.process.kind !== "live") throw "The session has no process running.";
      const part = (name: string, tokens: number, kind = "used", group: string | null = null, path: string | null = null) => ({ name, tokens, kind, group, path });
      const breakdown: ContextBreakdown = {
        session,
        total: 24_436,
        max: 1_000_000,
        autoCompactAt: 967_000,
        parts: [
          part("System prompt", 3276),
          part("System tools", 14_972),
          part("System tools (deferred)", 15_502, "deferred"),
          part("Skills", 2239),
          part("Messages", 3949),
          part("Autocompact buffer", 33_000, "buffer"),
          part("Free space", 942_564, "free"),
        ],
        messages: [part("Attachments", 3800), part("Claude's replies", 7), part("Your messages", 6)],
        skills: [part("dataviz", 482, "used", "built-in"), part("claude-api", 361, "used", "built-in"), part("code-review", 331, "used", "userSettings", "C:\\Users\\you\\.claude\\skills\\code-review\\SKILL.md")],
        memoryFiles: [part("CLAUDE.md", 1240, "used", "Project"), part(".claude/rules/style.md", 310, "used", "Project")],
        mcpTools: [part("mcp__wiki__read_page", 180, "used", "wiki"), part("mcp__wiki__search", 0, "deferred", "wiki")],
        agents: [part("reviewer", 25, "used", "projectSettings")],
        readMs: Date.now(),
      };
      setTimeout(() => contextHandlers.forEach((h) => h(breakdown)), 0);
    },

    emitContext(breakdown) {
      for (const handler of contextHandlers) handler(breakdown);
    },

    emitUsage(usage) {
      for (const handler of usageHandlers) handler(usage);
    },

    emitCodexModels(models) {
      for (const handler of codexModelsHandlers) handler(models);
    },
    emitAgyChoices(choices) {
      for (const handler of agyChoicesHandlers) handler(choices);
    },
    emitAgyUsage(usage) {
      for (const handler of agyUsageHandlers) handler(usage);
    },
    emitCodexUsage(usage) {
      for (const handler of codexUsageHandlers) handler(usage);
    },

    liveState: (session) => states.get(session),

    grow,

    stream(session, messageId, text) {
      for (const handler of textHandlers) {
        handler({ session, messageId, index: 0, kind: "text", tool: null, text, seq: ++deltaSerial });
      }
    },

    reply(session, text) {
      const current = state(session);
      const messageId = `msg-fake-${++serial}`;
      const half = Math.ceil(text.length / 2);
      live.stream(session, messageId, "");
      live.stream(session, messageId, text.slice(0, half));
      live.stream(session, messageId, text.slice(half));
      const at = new Date(options.now).toISOString();
      let pos = nextPos(session);
      const rows: Item[] = [];
      for (const sent of current.sent) {
        rows.push({
          id: `line:${sent.uuid}`,
          pos,
          time: at,
          abandoned: false,
          body: { kind: "prompt", text: sent.text, attachments: [], queued: sent.joinedTurn, source: sent.uuid },
        });
        pos += 1000;
      }
      rows.push({
        id: `reply:${messageId}`,
        pos,
        time: at,
        abandoned: false,
        body: { kind: "reply", model: current.model, apiError: null, blocks: [{ kind: "text", text }] },
      });
      grow(session, rows);
      current.sent = [];
      current.turn = { kind: "idle" };
      current.turns += 1;
      current.spendUsd += 0.42;
      emit(session);
    },

    ask(session, command, rule) {
      const current = state(session);
      const card: PermissionCard = {
        requestId: `req-${++serial}`,
        toolUseId: `toolu-${serial}`,
        tool: "Bash",
        title: null,
        description: null,
        input: JSON.stringify({ command }),
        rule: rule ?? null,
        blockedPath: null,
        sinceMs: options.now - 60_000,
        agentId: null,
        questions: [],
      };
      current.cards.push(card);
      if (current.turn.kind !== "working") current.turn = { kind: "working", sinceMs: options.now };
      emit(session);
      return card;
    },

    askQuestions(session, questions) {
      const current = state(session);
      const card: PermissionCard = {
        requestId: `req-${++serial}`,
        toolUseId: `toolu-${serial}`,
        tool: "AskUserQuestion",
        title: "AskUserQuestion",
        description: null,
        input: JSON.stringify({ questions }),
        rule: null,
        blockedPath: null,
        sinceMs: options.now - 5_000,
        agentId: null,
        questions,
      };
      current.cards.push(card);
      if (current.turn.kind !== "working") current.turn = { kind: "working", sinceMs: options.now };
      emit(session);
      return card;
    },

    askSite(session, url) {
      const current = state(session);
      const card: SiteCard = { requestId: `site-${++serial}`, host: new URL(url).hostname, url, sinceMs: options.now - 5_000, onPage: false };
      current.sites.push(card);
      if (current.turn.kind !== "working") current.turn = { kind: "working", sinceMs: options.now };
      emit(session);
      return card;
    },

    propose(session, project, change) {
      const current = state(session);
      const card: ProposalCard = { requestId: `proposal-${++serial}`, project, change, summary: change.kind === "claudeMd" || change.kind === "skill" ? "Says what the change does." : null, sinceMs: options.now - 5_000 };
      current.proposals.push(card);
      if (current.turn.kind !== "working") current.turn = { kind: "working", sinceMs: options.now };
      emit(session);
      return card;
    },

    takeProposal(session, requestId) {
      const current = state(session);
      const card = current.proposals.find((p) => p.requestId === requestId);
      if (!card) throw "That proposal was already answered or withdrawn.";
      current.proposals = current.proposals.filter((p) => p !== card);
      emit(session);
      return card;
    },

    elicit(session, asked) {
      const current = state(session);
      const card: ElicitationCard = { ...asked, requestId: `elicit-${++serial}`, sinceMs: options.now - 5_000 };
      current.elicitations.push(card);
      emit(session);
      return card;
    },

    elicitation(session, requestId) {
      return state(session).elicitations.find((c) => c.requestId === requestId);
    },

    takeElicitation(session, requestId) {
      const current = state(session);
      const card = current.elicitations.find((c) => c.requestId === requestId);
      if (!card) throw "That question is no longer asked.";
      current.elicitations = current.elicitations.filter((c) => c !== card);
      emit(session);
      return card;
    },

    askClose(asked = { sessions: true, remote: false, terminals: [], unsaved: false }) {
      closeHandlers.forEach((h) => h(asked));
    },

    emitState(state) {
      liveHandlers.forEach((h) => h(structuredClone(state)));
    },

    emitText(delta) {
      for (const handler of textHandlers) handler({ ...delta });
    },
  };
  return live;
}
