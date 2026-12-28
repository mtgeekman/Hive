// The rows a live session shows before the transcript has them: a message on its way, the reply
// being written (its text as it streams), a permission card (the canvas's Deny / Allow once /
// Always allow), and AskUserQuestion's question card (Phase 7b.1), with each option's preview
// (Phase 7b.2).

import { type KeyboardEvent, memo, useLayoutEffect, useRef, useState } from "react";
import { ProposalDiff } from "./ProposalDiff";
import { useNow } from "../clock";
import type {
  AgentCard,
  AgentMode,
  ElicitationCard,
  ElicitField,
  ElicitValue,
  OverlayBlock,
  PermissionCard,
  ProjectCommand,
  ProposalCard,
  Proposed,
  Question,
  SentPrompt,
  SiteCard,
} from "../generated/core";
import { Tip } from "../chrome/Tip";
import { cardKey, type HiveStore, sessionEngine, useHive } from "../store";
import { AttachedPreview, attachedClass, sentAttached } from "./Attached";
import { giveBack } from "./Composer";
import { FromHive } from "./ItemRow";
import { RowTime } from "./RowTime";
import { answerText, artifactCard, cardSubject, cardTitle, ENGINE_NAMES, NOTHING_PICKED, type Picked, pick, typeOther, waited } from "./live";
import { Markdown } from "./Markdown";
import { commandIn, Explain } from "./Words";

/** What Skip tells the model: a question card is skipped with a deny carrying this. */
export const SKIPPED = "The user chose not to answer these questions.";

export function SentRow({ session, prompt }: { session: string; prompt: SentPrompt }) {
  // Kept by the composer that sent it; another window's, or one from before a restart, says how many.
  const attached = prompt.attachments > 0 ? sentAttached(session, prompt.uuid) : null;
  const working = useHive((s) => s.live[session]?.turn.kind === "working");
  // A Codex message that joined the running turn was slipped into it (turn/steer, c22): Codex has
  // it, so there is nothing to withdraw.
  const codex = useHive((s) => sessionEngine(s, session) === "codex");
  // Edit gives back what this window kept; with attachments it did not keep, it would lose them
  // (review finding 9), so it is off and says why.
  const givesBack = prompt.attachments === 0 || attached !== null;
  const [asking, setAsking] = useState(false);
  // Edit and Cancel withdraw it first (item 256); Edit then gives it back to the box, above the
  // draft, as a refused message is. Waiting behind a running turn only: one that started its own
  // turn has reached Claude.
  const withdraw = async (edit: boolean) => {
    setAsking(true);
    const withdrawn = await useHive.getState().withdrawSent(session, prompt.uuid);
    setAsking(false);
    if (withdrawn && edit) giveBack(session, prompt.text, attached ?? []);
  };
  return (
    <div className="prompt sent">
      <RowTime time={new Date(prompt.sentMs).toISOString()} />
      <div className={`prompt-bubble${prompt.told ? " from-hive" : ""}`}>
        {prompt.joinedTurn && !prompt.told && <div className="prompt-note">Sent while {codex ? "Codex" : "Claude"} was working</div>}
        {prompt.told ? (
          <FromHive session={session} id={prompt.uuid} told={prompt.told} text={prompt.text} />
        ) : (
          <div className="prompt-text">{prompt.text}</div>
        )}
        {attached ? (
          <div className="attachments">
            {attached.map((a, i) => (
              <span key={i} className={attachedClass(a)}>
                <AttachedPreview attached={a} />
              </span>
            ))}
          </div>
        ) : prompt.attachments > 0 && (
          <div className="prompt-note">
            {prompt.attachments} {prompt.attachments === 1 ? "attachment" : "attachments"}
          </div>
        )}
        <div className="prompt-note sending">
          Sending…
          {prompt.joinedTurn && working && !codex && (
            <span className="sent-actions">
              <button
                type="button"
                className="sent-action"
                disabled={asking || !givesBack}
                title={givesBack ? undefined : "Its attachments were sent from another window or before a restart, so Edit cannot give them back; Cancel withdraws it"}
                onClick={() => void withdraw(true)}
              >
                Edit
              </button>
              <button type="button" className="sent-action" disabled={asking} onClick={() => void withdraw(false)}>
                Cancel
              </button>
              <Tip text="Stops what Claude is doing, a command it runs included, and sends this now">
                <button type="button" className="sent-action" disabled={asking} onClick={() => useHive.getState().sendNow(session, prompt.uuid)}>
                  Send now
                </button>
              </Tip>
            </span>
          )}
        </div>
      </div>
    </div>
  );
}

/**
 * The reasoning a model is writing (7b.31, the user's request of 2026-11-12). On a local server the
 * row offers to show the reasoning itself as it streams, which p51 found the CLI passes on; the
 * choice is kept for every session (`Settings::show_thinking`). Elsewhere it reads Thinking only.
 */
function LiveThinking({ text, local }: { text: string; local: boolean }) {
  const show = useHive((s) => s.settings?.showThinking ?? false);
  const setShow = useHive((s) => s.setShowThinking);
  const box = useRef<HTMLDivElement>(null);
  const shown = local && show && text !== "";
  // It follows the newest of the reasoning, as the chat follows its newest row.
  useLayoutEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [text, shown]);
  if (!local) return <div className="note-row thinking-live">Thinking…</div>;
  return (
    <div className="thinking-live-block">
      <div className="note-row thinking-live">
        Thinking…
        <button type="button" className="thinking-toggle" aria-pressed={show} onClick={() => setShow(!show)}>
          {show ? "Hide thinking" : "Show thinking"}
        </button>
      </div>
      {shown && (
        <div ref={box} className="thinking-text thinking-live-text" aria-label="The model's thinking">
          {text}
        </div>
      )}
    </div>
  );
}

/** One block of the reply being written; only its own text re-parses as it grows. */
const StreamingBlock = memo(function StreamingBlock({ block, local }: { block: OverlayBlock; local: boolean }) {
  switch (block.kind) {
    case "text":
      return <Markdown text={block.text} />;
    case "thinking":
      return <LiveThinking text={block.text} local={local} />;
    default:
      return <div className="note-row">Calling {block.tool ?? "a tool"}…</div>;
  }
});

export function StreamingRow({ session, blocks }: { session: string; blocks: OverlayBlock[] }) {
  // A session or agent on one of the user's model servers (7b.31).
  const local = useHive((s) => (s.live[session]?.local ?? null) !== null);
  return (
    <div className="reply streaming" aria-live="polite" aria-busy="true">
      <span className="reply-hex hex" aria-hidden="true">
        <span className="hex" />
      </span>
      <div className="reply-body">
        {blocks.map((block) => (
          <StreamingBlock key={block.index} block={block} local={local} />
        ))}
      </div>
    </div>
  );
}

/** The option whose preview a question shows first: its first with one. */
function firstPreview(q: Question): string | null {
  return q.options.find((o) => o.preview !== null)?.label ?? null;
}

/**
 * The arrow keys move between a multiSelect question's checkboxes, as a radio group's do natively
 * between its options; moving checks nothing.
 */
function moveAmongBoxes(e: KeyboardEvent<HTMLDivElement>) {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  const from = e.target;
  if (!(from instanceof HTMLInputElement) || from.type !== "checkbox") return;
  const boxes = [...e.currentTarget.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];
  const at = boxes.indexOf(from);
  const step = e.key === "ArrowDown" ? 1 : boxes.length - 1;
  boxes[(at + step) % boxes.length]?.focus();
  e.preventDefault();
}

/**
 * Every option's preview, as Markdown, in one cell, only the one `label` names shown: the cell is
 * the tallest's size whichever shows, so pointing at an option with a short preview no longer
 * shrinks the card and slides the options under the pointer (7b.46, t583). A hidden layer is
 * aria-hidden and inert.
 */
function OptionPreviews({ q, label }: { q: Question; label: string }) {
  return (
    <div className="question-previews">
      {q.options.map((o) => {
        const shown = o.label === label;
        return (
          <section
            key={o.label}
            className={`question-preview${shown ? "" : " stacked"}`}
            aria-label={`Preview of ${o.label}`}
            aria-hidden={shown ? undefined : true}
            inert={!shown}
          >
            {o.preview ? <Markdown text={o.preview} /> : <p className="question-preview-none">No preview for this option.</p>}
          </section>
        );
      })}
    </div>
  );
}

/**
 * AskUserQuestion's card: each question with its options (one, or any for a multiSelect
 * question) and an answer of the user's own; an option in focus or pointed at shows its preview
 * beside them; Submit sends the answers, Skip declines.
 */
function QuestionCard({ session, card }: { session: string; card: PermissionCard }) {
  const answer = useHive((s) => s.answer);
  const now = useNow(1000);
  // The picks are the store's, so a switch of session that unmounts the card keeps them (item 237).
  const kept = useHive((s) => s.cardPicks[cardKey(session, card.requestId)]);
  const setCardPicks = useHive((s) => s.setCardPicks);
  const picked: Picked[] = kept ?? card.questions.map(() => NOTHING_PICKED);
  const [shown, setShown] = useState<(string | null)[]>(() => card.questions.map(firstPreview));
  const show = (i: number, label: string) => setShown((all) => all.map((s, j) => (j === i ? label : s)));
  const answers = card.questions.map((q, i) => answerText(q, picked[i] ?? NOTHING_PICKED));
  const ready = answers.every((a) => a !== null);
  const update = (i: number, next: Picked) =>
    setCardPicks(session, card.requestId, card.questions.map((_, j) => (j === i ? next : picked[j] ?? NOTHING_PICKED)));
  const submit = () => {
    const sent: Record<string, string> = {};
    const notes: Record<string, string> = {};
    card.questions.forEach((q, i) => {
      // By its id where it has one (Codex's): two questions may ask the same words (7b.42).
      const key = q.id ?? q.question;
      sent[key] = answers[i]!;
      const note = picked[i]?.note?.trim();
      if (note) notes[key] = note;
    });
    answer(session, card.requestId, { kind: "answers", answers: sent, notes });
  };
  const count = card.questions.length;
  const engine = useHive((s) => sessionEngine(s, session));
  const asks = `${engine === null ? "Claude" : ENGINE_NAMES[engine]} asks you`;
  return (
    <section className="permission-card question-card" aria-label={asks}>
      <div className="card-head">
        <span className="card-title">{count === 1 ? asks : `${asks} ${count} questions`}</span>
        <span className="card-waited mono">{waited(card.sinceMs, now)}</span>
      </div>
      {card.questions.map((q, i) => {
        const p = picked[i] ?? NOTHING_PICKED;
        const type = q.multiSelect ? "checkbox" : "radio";
        const name = `${card.requestId}-${i}`;
        const previewed = shown[i] ?? null;
        return (
          <fieldset key={name} className={`question${previewed !== null ? " with-preview" : ""}`}>
            <legend>
              {q.header && <span className="question-header mono">{q.header}</span>}
              <span className="question-text">{q.question}</span>
              {q.multiSelect && <span className="question-hint">choose any</span>}
            </legend>
            <div className="question-body">
              <div className="question-options" onKeyDown={q.multiSelect ? moveAmongBoxes : undefined}>
                {q.options.map((o) => (
                  <label key={o.label} className="question-option" onMouseEnter={previewed !== null ? () => show(i, o.label) : undefined}>
                    <input
                      type={type}
                      name={name}
                      checked={p.labels.includes(o.label)}
                      onFocus={previewed !== null ? () => show(i, o.label) : undefined}
                      onChange={() => {
                        update(i, pick(q, p, o.label));
                        if (previewed !== null) show(i, o.label);
                      }}
                    />
                    <span className="option-label">{o.label}</span>
                    {o.description && <span className="option-description">{o.description}</span>}
                  </label>
                ))}
                <div className="question-option other">
                  <input type={type} name={name} aria-label="Other" checked={p.other !== null} onChange={() => update(i, pick(q, p, null))} />
                  <input
                    type="text"
                    className="question-other"
                    placeholder="Other: your own answer"
                    aria-label={`Your own answer to ${q.question}`}
                    value={p.other ?? ""}
                    onChange={(e) => update(i, typeOther(q, p, e.target.value))}
                  />
                </div>
              </div>
              {previewed !== null && <OptionPreviews q={q} label={previewed} />}
            </div>
            {/* A note beside the answer, for the model (item 239); it needs an answer to go with. */}
            {p.note === null ? (
              <button type="button" className="question-add-note" onClick={() => update(i, { ...p, note: "" })}>
                Add a note
              </button>
            ) : (
              <textarea
                className="question-note"
                rows={2}
                placeholder="A note for Claude, sent with your answer"
                aria-label={`Your note on ${q.question}`}
                value={p.note}
                onChange={(e) => update(i, { ...p, note: e.target.value })}
              />
            )}
          </fieldset>
        );
      })}
      <div className="card-actions">
        <button type="button" className="button" onClick={() => answer(session, card.requestId, { kind: "deny", message: SKIPPED })}>
          Skip
        </button>
        <button type="button" className="button accent" disabled={!ready} onClick={submit}>
          Submit
        </button>
      </div>
    </section>
  );
}

export function CardRow({ session, card }: { session: string; card: PermissionCard }) {
  if (card.questions.length > 0) return <QuestionCard session={session} card={card} />;
  return <PermissionRow session={session} card={card} />;
}

/**
 * A session asked the preview to open a page on a host that is not this computer's (Phase 7b.6,
 * decided 2026-10-28): the first visit to each host waits for the user, and an allowed host stays
 * allowed until the session's process ends. Always allow lets the session open any site but your
 * Anthropic account's, kept across restarts until the right panel's Stop (7b.6 review finding 2).
 */
export function SiteRow({ session, card }: { session: string; card: SiteCard }) {
  const answerSite = useHive((s) => s.answerSite);
  const now = useNow(1000);
  const title = card.onPage ? `Let this session read and use ${card.host}?` : `Open ${card.host} in the preview?`;
  return (
    <section className="permission-card" aria-label={title}>
      <div className="card-head">
        <span className="card-title">{title}</span>
        <span className="card-waited mono">{waited(card.sinceMs, now)}</span>
      </div>
      <pre className="card-subject mono">{card.url}</pre>
      <div className="card-why mono">
        {card.onPage
          ? `The session asked to read or use this page, open in your preview. Allowed, it may read and use every page of ${card.host}, signed in as you are and with any secrets they show, until its process ends;`
          : `The session asked to open a page that is not on this computer. Allowed, it may open ${card.host} until its process ends;`}{" "}
        always allowed, any site but your Anthropic account's, for this session, until you stop it in the right panel.
      </div>
      <div className="card-actions">
        <button type="button" className="button" onClick={() => answerSite(session, card.requestId, "deny")}>
          Don't allow
        </button>
        <button
          type="button"
          className="button"
          title="Any site but your Anthropic account's, for this session, kept when Hive restarts"
          onClick={() => answerSite(session, card.requestId, "always")}
        >
          Always allow
        </button>
        <button type="button" className="button accent" onClick={() => answerSite(session, card.requestId, "allow")}>
          Allow {card.host}
        </button>
      </div>
    </section>
  );
}

/** What an agent may do, as its card and tab say it (item 264). */
export const AGENT_MODES: Record<AgentMode, string> = {
  readOnly: "read only (Read, Glob, Grep, and no MCP server, yours or Hive's)",
  edits: "edits (also Edit and Write, accepted without asking; no MCP server)",
  everything: "every tool (its permission requests ask you in its tab)",
};

/**
 * A session asked to start an agent on another model through Hive's agent tools (Phase 7b.27,
 * item 264; the spec's decision of 2026-11-11, option b): the first start in each session waits
 * for the user. Always allow lets the session's later starts go without asking, kept across
 * restarts.
 */
export function AgentCardRow({ session, card }: { session: string; card: AgentCard }) {
  const answerAgent = useHive((s) => s.answerAgent);
  const server = useHive((s) => s.settings?.localServers.find((k) => k.id === card.model) ?? null);
  const name = server?.name ?? card.model;
  const title = `Start an agent on ${name}?`;
  return (
    <section className="permission-card" aria-label={title}>
      <div className="card-head">
        <span className="card-title">{title}</span>
        {server && <span className="card-waited mono">{server.model}</span>}
      </div>
      <pre className="card-subject mono">{card.task}</pre>
      <div className="card-why mono">
        The session asked to start an agent of its own on {name}, in its folder, allowed {AGENT_MODES[card.mode]}. It runs as a session of its own, in its own tab.
        Always allowed, this session's later agents start without asking, until you take it back.
      </div>
      <div className="card-actions">
        <button type="button" className="button" onClick={() => answerAgent(session, card.requestId, "deny")}>
          Don't allow
        </button>
        <button
          type="button"
          className="button"
          title="This session's later agents too, kept when Hive restarts"
          onClick={() => answerAgent(session, card.requestId, "always")}
        >
          Always allow
        </button>
        <button type="button" className="button accent" onClick={() => answerAgent(session, card.requestId, "allow")}>
          Start it
        </button>
      </div>
    </section>
  );
}

/**
 * Whether the editor a change to `kind` goes to holds unsaved text in `project`: open with changes,
 * kept away with them (its button's star), or a change accepted that it has not taken yet. Accept &
 * Save is offered only while it does not (7b.36, the user's choice of 2026-11-25), so one click
 * never writes text the card did not show; core checks again, by the file, before it writes. A
 * global file (`global`: the global CLAUDE.md, a global skill or agent) is every project's, so any
 * project's editor holding unsaved text counts (review finding 1); the store knows which project,
 * not which file, so any of that editor's unsaved text does.
 */
export function editorHolds(s: HiveStore, project: string, kind: "claudeMd" | "skill" | "agent", global = false): boolean {
  const here = (p: string) => global || p === project;
  const anyHeld = (held: Record<string, boolean>) => Object.entries(held).some(([p, h]) => h && here(p));
  if (kind === "claudeMd") return anyHeld(s.claudeMdHeld) || (s.claudeMdOpen !== null && here(s.claudeMdOpen) && s.claudeMdDirty) || s.claudeMdEdits.some((e) => here(e.project));
  if (kind === "skill") return anyHeld(s.skillsHeld) || (s.skillsOpen !== null && here(s.skillsOpen) && s.skillsDirty) || s.skillEdits.some((e) => here(e.project));
  return anyHeld(s.agentsHeld) || (s.agentsOpen !== null && here(s.agentsOpen) && s.agentsDirty) || s.agentEdits.some((e) => here(e.project));
}

/** Whether a change goes to a file every project shares: the global CLAUDE.md, a global skill or agent. */
function globalFile(change: ProposalCard["change"]): boolean {
  if (change.kind === "claudeMd") return change.file === "global";
  if (change.kind === "skill" || change.kind === "agent") return change.file.scope === "global";
  return false;
}

/**
 * A session proposed a change to its project's notes or wiki link through Hive's project tools
 * (Phase 7b.7, item 43, decided 2026-10-28): the card shows what the change replaces beside what
 * it would be, and nothing is written before Accept. Accept is refused, with nothing written, when
 * the notes changed since the proposal; the session is told either way.
 */
export function ProposalRow({ session, card }: { session: string; card: ProposalCard }) {
  const answerProposal = useHive((s) => s.answerProposal);
  const kind = card.change.kind;
  const savable = kind === "claudeMd" || kind === "skill" || kind === "agent" ? kind : null;
  const held = useHive((s) => savable !== null && editorHolds(s, card.project, savable, globalFile(card.change)));
  // Accept & Save is named on the card only while it is offered (review finding 6).
  const saveNow = savable !== null && !held ? " Accept & Save writes the file now." : "";
  const runCard = useHive((s) => s.runCard);
  const typed = useHive((s) => s.typedCards[card.requestId] === true);
  const now = useNow(1000);
  const change = card.change;
  // A line to try before accepting it (item 147). It came from the session and has been through
  // none of the CLI's permission rules, so Run only types it, whatever the project's "Run presses
  // Enter" says, and the user presses Enter in the terminal (the user, 2026-11-01).
  const toRun = change.kind === "command" ? change.after?.command : undefined;
  const runShell = change.kind === "command" ? (change.after?.shell ?? undefined) : undefined;
  // Once: the line is typed, and Typed says so. The store keeps it, so it outlasts a switch of
  // tabs, and a shell that does not start gives it back.
  const title = proposalTitle(change);
  const none = change.kind === "notes" ? "No notes" : change.kind === "link" || change.kind === "repo" ? "No link" : change.kind === "claudeMd" || change.kind === "skill" || change.kind === "agent" ? "Nothing yet" : "No such command";
  // A command shows its name, the line Run in terminal would type and what it is for, each
  // labelled, so the line stands out from the prose around it.
  const side = (label: string, value: ProjectCommand | string | null) => (
    <figure className="proposal-side">
      <figcaption>{label}</figcaption>
      {value !== null && typeof value !== "string" ? (
        <dl className="card-subject proposal-command" aria-label={label}>
          <dt>Name</dt>
          <dd>{value.name}</dd>
          <dt>Command</dt>
          <dd className="mono">{value.command}</dd>
          {value.section && (
            <>
              <dt>Section</dt>
              <dd>{value.section}</dd>
            </>
          )}
          {value.shell && (
            <>
              <dt>Shell</dt>
              <dd>{value.shell}</dd>
            </>
          )}
          {value.description && (
            <>
              <dt>Description</dt>
              <dd>{value.description}</dd>
            </>
          )}
        </dl>
      ) : (
        <pre className="card-subject mono" aria-label={label}>
          {value || none}
        </pre>
      )}
    </figure>
  );
  return (
    <section className="permission-card" aria-label={title}>
      <div className="card-head">
        <span className="card-title">{title}</span>
        <span className="card-waited mono">{waited(card.sinceMs, now)}</span>
      </div>
      {/* What the session says the change does, in a sentence (item 191). */}
      {card.summary && <p className="proposal-summary">{card.summary}</p>}
      {change.kind === "phase" ? (
        // A session's ask to make a phase active (7b.35): what it holds, and what is active now.
        <dl className="card-subject proposal-command" aria-label="The phase">
          <dt>Phase</dt>
          <dd>{change.name}</dd>
          <dt>Open items</dt>
          <dd>{change.open}</dd>
          <dt>Active now</dt>
          <dd>{change.active.length > 0 ? `${change.active.join(", ")}, which stay active` : "None"}</dd>
        </dl>
      ) : change.kind === "agent" ? (
        // An agent is Markdown, shown as a skill's file is (item 206).
        <ProposalDiff before={change.before} after={change.after} markdown />
      ) : change.kind === "claudeMd" || change.kind === "skill" ? (
        // Side by side with the changes marked, formatted or raw (item 188).
        <ProposalDiff before={change.before} after={change.after} markdown={change.kind === "claudeMd" || /\.(md|markdown)$/i.test(change.file.path)} />
      ) : (
        <div className="proposal-sides">
          {side("Now", change.before)}
          {side("Proposed", change.after)}
        </div>
      )}
      <div className="card-why mono">
        {change.kind === "claudeMd"
          ? `The session proposed this. Accept puts it in the CLAUDE.md editor, unsaved: the file changes only when you save it.${saveNow}`
          : change.kind === "skill"
            ? `The session proposed this. Accept puts it in the skills editor, unsaved: the file changes only when you save it.${saveNow}${/\.(md|markdown)$/i.test(change.file.path) ? "" : " A skill can run this file, so read it closely."}`
            : change.kind === "agent"
              ? `The session proposed this. Accept puts it in the agents editor, unsaved: the file is written only when you save it.${saveNow}`
              : change.kind === "phase"
                ? "The session asked through Hive's task tools. Only you make a phase active: nothing changes until you accept."
                : "The session proposed this through Hive's project tools. Nothing changes until you accept."}
      </div>
      <div className="card-actions">
        {toRun !== undefined && (
          <Tip text="Type this line in the project's terminal, to try it. You press Enter">
            <button
              type="button"
              className="button"
              disabled={typed}
              onClick={() => runCard(card.project, toRun, card.requestId, runShell)}
            >
              {typed ? "Typed" : "Run"}
            </button>
          </Tip>
        )}
        <button type="button" className="button" onClick={() => answerProposal(session, card.requestId, false)}>
          Decline
        </button>
        <button type="button" className="button accent" onClick={() => answerProposal(session, card.requestId, true)}>
          Accept
        </button>
        {savable !== null && !held && (
          <Tip text="Accept, and write the file now: no Save in the editor">
            <button type="button" className="button" onClick={() => answerProposal(session, card.requestId, true, true)}>
              Accept & Save
            </button>
          </Tip>
        )}
      </div>
      {savable !== null && held && <p className="card-why">Accept & Save is off: the editor holds unsaved changes. Accept puts this beside them.</p>}
    </section>
  );
}

/** What a field starts at: the server's default, or empty. */
function startValue(field: ElicitField): ElicitValue {
  const kind = field.kind;
  switch (kind.kind) {
    case "text":
      return { kind: "text", value: kind.default ?? "" };
    case "number":
      return { kind: "text", value: kind.default === null ? "" : String(kind.default) };
    case "boolean":
      return { kind: "boolean", value: kind.default ?? false };
    case "choice":
      return { kind: "text", value: kind.default ?? "" };
    case "choices":
      return { kind: "choices", value: kind.default };
  }
}

/**
 * One of the user's MCP servers asked the user something through the CLI (MCP elicitation,
 * 7b.35): the server's message and its form. Accept sends what is filled in, which core checks
 * against the form first (a refusal shows as a notice, and the card stays to put right);
 * Decline says no.
 */
export function ElicitationRow({ session, card }: { session: string; card: ElicitationCard }) {
  const answerElicitation = useHive((s) => s.answerElicitation);
  const now = useNow(1000);
  const [values, setValues] = useState<Record<string, ElicitValue>>(() => Object.fromEntries(card.fields.map((f) => [f.name, startValue(f)])));
  const set = (name: string, value: ElicitValue) => setValues((was) => ({ ...was, [name]: value }));
  const accept = () => {
    const sent = card.fields.map((field) => {
      const value = values[field.name]!;
      // A number is typed as text and sent as one; an empty one is left out.
      if (field.kind.kind === "number" && value.kind === "text") {
        return value.value.trim() === "" ? null : { name: field.name, value: { kind: "number", value: Number(value.value) } as ElicitValue };
      }
      return { name: field.name, value };
    });
    answerElicitation(session, card.requestId, { kind: "accept", values: sent.filter((v) => v !== null) });
  };
  const title = `${card.server} asks`;
  return (
    <section className="permission-card" aria-label={title}>
      <div className="card-head">
        <span className="card-title">{title}</span>
        <span className="card-waited mono">{waited(card.sinceMs, now)}</span>
      </div>
      <p className="proposal-summary">{card.message}</p>
      <form
        className="elicit-form"
        aria-label={`${card.server}'s form`}
        onSubmit={(e) => {
          e.preventDefault();
          accept();
        }}
      >
        {card.fields.map((field) => {
          const value = values[field.name]!;
          const label = `${field.title}${field.required ? " (required)" : ""}`;
          const kind = field.kind;
          return (
            <div className="elicit-field" key={field.name}>
              {kind.kind === "boolean" ? (
                <label>
                  <input type="checkbox" checked={value.kind === "boolean" && value.value} onChange={(e) => set(field.name, { kind: "boolean", value: e.target.checked })} />
                  {label}
                </label>
              ) : kind.kind === "choices" ? (
                <fieldset>
                  <legend>{label}</legend>
                  {kind.options.map((option) => {
                    const chosen = value.kind === "choices" ? value.value : [];
                    return (
                      <label key={option.value}>
                        <input
                          type="checkbox"
                          checked={chosen.includes(option.value)}
                          onChange={(e) => set(field.name, { kind: "choices", value: e.target.checked ? [...chosen, option.value] : chosen.filter((c) => c !== option.value) })}
                        />
                        {option.label}
                      </label>
                    );
                  })}
                </fieldset>
              ) : (
                <label>
                  {label}
                  {kind.kind === "choice" ? (
                    <select value={value.kind === "text" ? value.value : ""} onChange={(e) => set(field.name, { kind: "text", value: e.target.value })}>
                      <option value="">Choose…</option>
                      {kind.options.map((option) => (
                        <option key={option.value} value={option.value}>
                          {option.label}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <input
                      type={kind.kind === "number" ? "number" : kind.format === "email" ? "email" : kind.format === "date" ? "date" : "text"}
                      value={value.kind === "text" ? value.value : ""}
                      onChange={(e) => set(field.name, { kind: "text", value: e.target.value })}
                    />
                  )}
                </label>
              )}
              {field.description && <div className="elicit-description">{field.description}</div>}
            </div>
          );
        })}
      </form>
      <div className="card-why mono">An MCP server you added asked this through Claude Code. What you accept goes to {card.server}.</div>
      <div className="card-actions">
        <button type="button" className="button" onClick={() => answerElicitation(session, card.requestId, { kind: "decline" })}>
          Decline
        </button>
        <button type="button" className="button accent" onClick={accept}>
          Accept
        </button>
      </div>
    </section>
  );
}

function proposalTitle(change: Proposed): string {
  switch (change.kind) {
    case "notes":
      return "Change the project's notes?";
    case "link":
      return change.after === null ? "Remove the project's wiki link?" : "Change the project's wiki link?";
    case "repo":
      return change.after === null ? "Remove the project's repository link?" : "Change the project's repository link?";
    case "command":
      if (change.before === null) return `Add the command ${change.name}?`;
      return change.after === null ? `Remove the command ${change.name}?` : `Change the command ${change.name}?`;
    case "claudeMd":
      return `Change ${change.what} ${change.file === "global" ? "the global" : "this project's"} CLAUDE.md?`;
    case "skill":
      return `Change ${change.what} ${change.file.path} of the ${change.file.scope === "global" ? "global" : "project"} skill ${change.file.skill}?`;
    case "agent":
      return `${change.new ? "Add" : "Change"} the ${change.file.scope === "global" ? "global" : "project"} agent ${change.file.name}?`;
    case "phase":
      return `Make the phase ${change.name} active?`;
  }
}

function PermissionRow({ session, card }: { session: string; card: PermissionCard }) {
  const answer = useHive((s) => s.answer);
  const now = useNow(1000);
  const engine = useHive((s) => sessionEngine(s, session));
  const artifact = artifactCard(card.tool, card.input);
  const title = artifact?.title ?? cardTitle(card.tool, engine);
  const subject = artifact?.subject ?? cardSubject(card.input);
  const command = commandIn(card.tool, card.input);
  return (
    <section className="permission-card" aria-label={title}>
      <div className="card-head">
        <span className="card-title">{title}</span>
        <span className="card-waited mono">{waited(card.sinceMs, now)}</span>
      </div>
      <pre className="card-subject mono">{subject}</pre>
      {card.description && <div className="card-description">{card.description}</div>}
      {/* Only of a command the card holds whole: words on part of one could hide the rest (7b.50). */}
      {command && <Explain shell={command.shell} command={command.command} />}
      <div className="card-why mono">
        {/* Allow rules are Claude Code's; Codex and Antigravity keep none (7b.39, task t517). */}
        {card.title ?? card.tool}
        {engine === null ? " · not covered by your allow rules" : ""}
        {card.blockedPath ? ` · ${card.blockedPath}` : ""}
      </div>
      {/* The rule Always allow adds, on the card, not in the button: a long command overflowed
          the button (7b.39, task t505). */}
      {card.rule && (
        <div className="card-rule">
          Always allow adds the rule <span className="mono">{card.rule}</span>
        </div>
      )}
      <div className="card-actions">
        <button type="button" className="button" onClick={() => answer(session, card.requestId, { kind: "deny", message: null })}>
          Deny
        </button>
        <button type="button" className="button" onClick={() => answer(session, card.requestId, { kind: "allow" })}>
          Allow once
        </button>
        {card.rule && (
          <button type="button" className="button accent" onClick={() => answer(session, card.requestId, { kind: "always" })}>
            Always allow
          </button>
        )}
      </div>
    </section>
  );
}
