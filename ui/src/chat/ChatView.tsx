// The chat view, laid out as the design canvas's Chat artboard: the project rail, then the
// project's header, its session tabs, the conversation and the composer, then the right panel.
// A session with no live process reads from its transcript and resumes on send; one live in
// another window is read-only, with Fork into Hive (spec D9).

import { useEffect, useState } from "react";
import { HeaderMore, useCompactHeader } from "./HeaderMore";
import { useNow } from "../clock";
import type { SessionSummary, Whereabouts } from "../generated/core";
import { freshness, tint } from "../hive/fade";
import { GitButton } from "../terminal/GitMenu";
import { GitPane } from "../terminal/GitPane";
import { agentsPaneOpen, featureOn, gitPaneOpen, previewIsOpen, tasksOn, tasksPaneOpen, useHive } from "../store";
import { countText } from "../tasks/lists";
import { TasksPane } from "./TasksPane";
import { Composer } from "./Composer";
import type { Draft } from "./live";
import { RightPanel } from "./RightPanel";
import { ClaudeMdPane } from "../chrome/ClaudeMd";
import { CleanupDialog } from "../chrome/Cleanup";
import { ContextDialog } from "./ContextDialog";
import { CommandsDialog } from "../chrome/Commands";
import { SkillsPane } from "../chrome/Skills";
import { AgentsPane } from "../chrome/Agents";
import { Tip } from "../chrome/Tip";
import { NotesButtons, NotesPanel } from "../chrome/Notes";
import { PANE_LIMITS } from "./PreviewGrip";
import { PreviewPane } from "./Preview";
import { SearchBar } from "./Search";
import { Sheet } from "./Sheet";
import { GroupTabs } from "./GroupTabs";
import { Tabs } from "./Tabs";
import { foldsIn } from "./folds";
import { Transcript } from "./Transcript";
import { ActiveAgents, useRunningAgents } from "./ActiveAgents";
import { TerminalDock } from "../terminal/TerminalDock";
import { CHAT_NAME, chatSessions, isChat } from "../chats";
import { Spend } from "../chrome/Spend";
import { InboxPane } from "../chrome/Inbox";
import { InstructionsButton } from "../chrome/Instructions";
import { ChatHex } from "./ChatHex";
import { ChatHandoffDialog, FromChatBanner } from "./ChatHandoff";
import "./chat.css";
import "./code.css";
import "./live.css";

/** How often a session live in another window is read for growth while it is in view. */
export const FOLLOW_EVERY_MS = 1000;

/**
 * While a session live in another window (or whose live status is unknown) is in view and Hive
 * has focus, its transcript is read every second, so the read-only view follows it (spec D9; a
 * Phase 5b default). A session Hive runs is followed on the engine's hints instead, including
 * one resumed while its live status is unknown (review A3).
 */
function useFollowElsewhere(session: string | null, where: Whereabouts | undefined) {
  const followSession = useHive((s) => s.followSession);
  const hiveRuns = useHive((s) => {
    const process = session ? s.live[session]?.process.kind : undefined;
    return process !== undefined && process !== "asleep";
  });
  const outside = (where?.kind === "elsewhere" || where?.kind === "unknown") && !hiveRuns;
  useEffect(() => {
    if (!session || !outside) return;
    // Each ask waits for the answer to the one before, which spaces them. Two reads cannot answer
    // out of order either way: the shell reads a session one at a time (`Follows`, item 96).
    let reading = false;
    const timer = setInterval(() => {
      if (reading || !document.hasFocus()) return;
      reading = true;
      void followSession(session).finally(() => {
        reading = false;
      });
    }, FOLLOW_EVERY_MS);
    return () => clearInterval(timer);
  }, [session, outside, followSession]);
}

/** The last part of a folder path, for a project Hive has no tile for yet. */
function folderName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** A tab for a session started in Hive and not yet written. */
export function draftSummary(id: string, draft: Draft, now: number): SessionSummary {
  return {
    id,
    title: draft.start.kind === "fork" ? "Fork" : "New session",
    lastPrompt: null,
    modifiedMs: now,
    live: "notLive",
    // A Codex draft's menu offers what a Codex session's does (7b.28 re-review D).
    ...(draft.engine ? { engine: draft.engine } : {}),
  };
}

/**
 * The line that resumes a Code Mode session in a terminal (7b.33): the CLI refuses to resume one
 * headless, or with Code Mode off, so Hive's own processes cannot (its refusal, 2026-11-16).
 */
export function codeModeResume(session: string): string | null {
  // The id is a transcript's file name, and the line is typed and run: only a plain name goes
  // into it (letters, digits, `.`, `_`, `-`, not starting as an option), and any other id gets
  // no line (7b.42).
  if (!/^[A-Za-z0-9_][A-Za-z0-9._-]*$/.test(session)) return null;
  return `$env:CLAUDE_CODE_EXPERIMENTAL_CODE_MODE = "1"; claude --resume ${session}`;
}

function Banner({ session, project }: { session: string; project: string }) {
  const where = useHive((s) => s.whereabouts[session]);
  const live = useHive((s) => s.live[session]);
  const draft = useHive((s) => s.drafts[session]);
  const fork = useHive((s) => s.fork);
  const codeMode = useHive((s) => s.facts[session]?.codeMode ?? false);
  const shells = useHive((s) => s.shells);
  const runCommand = useHive((s) => s.runCommand);
  // Neither a fork nor a resume of a Code Mode session runs headless (7b.33): one live in another
  // window is left there, and one asleep resumes in the project's terminal.
  if (codeMode && where?.kind === "elsewhere") {
    return (
      <div className="read-only-banner elsewhere code-mode">
        <span className="badge">Code Mode</span>
        This session is live in another window, in Code Mode, which Hive cannot send to or fork.
      </div>
    );
  }
  if (where?.kind === "elsewhere") {
    return (
      <div className="read-only-banner elsewhere">
        <span className="badge">Read only</span>
        This session is live in another window. Sending from Hive too would split it, so fork it to
        go on here.
        <button type="button" className="button accent" onClick={() => fork(session)}>
          Fork into Hive
        </button>
      </div>
    );
  }
  if (draft) {
    return (
      <div className="read-only-banner">
        {draft.start.kind === "fork"
          ? "A fork: the conversation so far is copied into a new session when you send."
          : `A new session in ${draft.cwd}. It is written once you send the first message.`}
      </div>
    );
  }
  if (codeMode && !(live && live.process.kind !== "asleep")) {
    // The line is PowerShell's: PowerShell 7 when it is here, else Windows PowerShell.
    const shell = shells.some((s) => s.id === "pwsh") ? "pwsh" : "powershell";
    const line = codeModeResume(session);
    return (
      <div className="read-only-banner code-mode">
        <span className="badge">Code Mode</span>
        This session ran in Code Mode, which only a terminal with Code Mode on can resume, so Hive
        cannot send to it or fork it.
        {line !== null && (
          <button type="button" className="button accent" onClick={() => runCommand(project, line, true, shell)}>
            Resume in the terminal
          </button>
        )}
      </div>
    );
  }
  if (live && live.process.kind !== "asleep") return null;
  return (
    <div className="read-only-banner">
      <span className="badge">No live process</span>
      This view is read from the transcript on disk; sending a message resumes the session.
    </div>
  );
}

/** No agents: a state read before its list (a live state of an older shape) has none. */
const NO_RUNS: { session: string }[] = [];

/**
 * The sessions agent tools started (7b.32): Hive's record and each live session's own list. Made
 * again only when either object changes, not at each store update (review finding 3: a turn's
 * text updates the store many times a second).
 */
let agentsFrom: { parents: unknown; live: unknown } = { parents: undefined, live: undefined };
let agentsSet: ReadonlySet<string> = new Set();
function agentSessions(s: ReturnType<typeof useHive.getState>): ReadonlySet<string> {
  const parents = s.settings?.agentParents;
  if (parents === agentsFrom.parents && s.live === agentsFrom.live) return agentsSet;
  const next = new Set([...Object.keys(parents ?? {}), ...Object.values(s.live).flatMap((l) => (l.agents ?? NO_RUNS).map((a) => a.session))]);
  agentsFrom = { parents, live: s.live };
  // The same ids keep the same set, so the view does not draw again for nothing.
  if (next.size !== agentsSet.size || [...next].some((id) => !agentsSet.has(id))) agentsSet = next;
  return agentsSet;
}

export function ChatView() {
  const view = useHive((s) => s.view);
  const overview = useHive((s) => s.overview);
  const sessions = useHive((s) => s.sessions);
  const drafts = useHive((s) => s.drafts);
  const folds = useHive((s) => view.kind === "session" && foldsIn(s.settings, view.project, view.session));
  const facts = useHive((s) => (view.kind === "session" ? s.facts[view.session] : undefined));
  const back = useHive((s) => s.back);
  const backTo = useHive((s) => s.backTo);
  const openFocus = useHive((s) => s.openFocus);
  const previewOpen = useHive(previewIsOpen);
  // The git pane and the preview, each a switch in Settings (7b.45, t552).
  const gitOn = useHive((s) => featureOn(s, "git"));
  const previewOn = useHive((s) => featureOn(s, "preview"));
  const claudeMdOpen = useHive((s) => s.claudeMdOpen);
  const skillsOpen = useHive((s) => s.skillsOpen);
  const agentsOpen = useHive((s) => s.agentsOpen);
  const setPreviewOpen = useHive((s) => s.setPreviewOpen);
  const activeAgentsOpen = useHive(agentsPaneOpen);
  const running = useRunningAgents(view.kind === "session" ? view.session : null);
  const gitOpen = useHive(gitPaneOpen);
  const setGitOpen = useHive((s) => s.setGitOpen);
  const tasksOpen = useHive(tasksPaneOpen);
  const tasksShown = useHive(tasksOn);
  const setTasksOpen = useHive((s) => s.setTasksOpen);
  const openTasks = useHive((s) => (view.kind === "session" ? (s.taskCounts[view.project] ?? null) : null));
  // A header too narrow for its buttons folds some into More (item 248).
  const [head, setHead] = useState<HTMLDivElement | null>(null);
  const [actions, setActions] = useState<HTMLDivElement | null>(null);
  const shownProject = view.kind === "session" ? view.project : "";
  const linked = useHive((s) => `${s.notes?.[shownProject]?.link ? "wiki" : ""}${s.notes?.[shownProject]?.repo ? "repo" : ""}`);
  const compact = useCompactHeader(head, actions, `${shownProject}|${linked}`);
  const setActiveAgentsOpen = useHive((s) => s.setActiveAgentsOpen);
  // The sessions agent tools started, which the session tabs leave out (7b.32, the user's report
  // of 2026-11-14): Hive's record, for those of earlier runs, and each live session's own list.
  const agents = useHive(agentSessions);
  const checkWhereabouts = useHive((s) => s.checkWhereabouts);
  const sheet = useHive((s) => s.sheet);
  const now = useNow();
  const session = view.kind === "session" ? view.session : null;
  const revision = overview?.revision;
  const whereabouts = useHive((s) => (session ? s.whereabouts[session] : undefined));
  useFollowElsewhere(session, whereabouts);

  // Where the session is live, again whenever a new listing may have changed it.
  useEffect(() => {
    if (session) checkWhereabouts(session);
  }, [session, revision, checkWhereabouts]);

  if (view.kind !== "session") return null;
  // A chat (7b.40) belongs to no project: every chat folder's sessions are its tabs, and it has no
  // project folder, so no files, git, terminal, notes or Focus.
  const chat = isChat(overview, view.project);
  const chats = chat ? chatSessions(overview) : [];
  const tile = chat ? undefined : overview?.tiles.find((t) => t.key === view.project);
  const draft = drafts[view.session];
  const listed = chat ? chats : (tile?.sessions ?? []);
  const summary = listed.find((s) => s.id === view.session) ?? (draft ? draftSummary(view.session, draft, now) : undefined);
  const state = sessions[view.session];
  const root = chat ? null : (tile?.path ?? draft?.cwd ?? null);
  const colors = tile ? tint(tile.hue, freshness(tile.lastActiveMs, now)) : null;
  const tabs = [
    ...Object.entries(drafts)
      .filter(([, d]) => (chat ? isChat(overview, d.project) : d.project === view.project))
      .map(([id, d]) => draftSummary(id, d, now)),
    // An agent is watched from its parent's Active agents pane; one opened on purpose keeps its tab.
    ...listed.filter((s) => s.id === view.session || !agents.has(s.id)),
  ];
  const count = listed.length;
  const where = chat
    ? [overview?.chat.folder ?? view.project, `${count} ${count === 1 ? "chat" : "chats"}`].join(" · ")
    : [root ?? view.project, facts?.branch, `${count} ${count === 1 ? "session" : "sessions"}`]
        .filter((part): part is string => !!part)
        .join(" · ");
  const name = chat ? CHAT_NAME : (tile?.name ?? folderName(view.project));

  return (
    <div className="chat-view" style={PANE_LIMITS}>
      {/* The rail and the right panel run the window's height; the terminal opens under the
          conversation and the pane beside it (item 242, decided 2026-11-06). */}
      <div className="chat-center">
        {/* The project's header runs across the chat and the pane beside it, so its buttons fold
            into More only when the window itself is narrow (7b.32, the user's request of
            2026-11-14: switching panes through More was clicks the header can save). */}
        <div className="project-head" ref={setHead}>
          {chat ? (
            <ChatHex className="project-hex" />
          ) : (
            <span className="project-hex hex" style={colors ? { background: colors.rim } : undefined} aria-hidden="true">
              <span className="hex" style={colors ? { background: colors.fill } : undefined} />
            </span>
          )}
          <div className="project-titles">
            <h1>{name}</h1>
            <span className="mono project-where">{where}</span>
          </div>
          <div className="project-actions" ref={setActions}>
            {chat ? (
              <>
                <Spend key="chat" projects={overview?.chat.folders.map((f) => f.key) ?? []} whose="the chats'" what="the chats have" />
                <InstructionsButton project={view.project} />
                {previewOn && (
                  <Tip text="A browser beside the chat">
                    <button type="button" className="button" aria-pressed={previewOpen} onClick={() => setPreviewOpen(!previewOpen)}>
                      Preview
                    </button>
                  </Tip>
                )}
              </>
            ) : (
              <NotesButtons project={view.project} compact={compact} />
            )}
            {!chat && compact && <HeaderMore project={view.project} canFocus={tile !== undefined} running={running} />}
            {!chat && !compact && (
              <>
            <Tip text="The session's subagents, running or lately ended, beside the chat">
              <button type="button" className="button" aria-pressed={activeAgentsOpen} onClick={() => setActiveAgentsOpen(!activeAgentsOpen)}>
                Active agents{running > 0 && <span className="count-badge" aria-label={`${running} running`}> {running}</span>}
              </button>
            </Tip>
            {tasksShown && (
              <Tip text="The project's task list: what is next, in phases, beside the session">
                <button type="button" className="button" aria-pressed={tasksOpen} onClick={() => setTasksOpen(!tasksOpen)}>
                  Tasks
                  {openTasks && (
                    <span className="count-badge" aria-label={countText(openTasks).long}>
                      {" "}
                      {countText(openTasks).short}
                    </span>
                  )}
                </button>
              </Tip>
            )}
            {gitOn && <GitButton root={tile?.path ?? null} open={gitOpen} onToggle={() => setGitOpen(!gitOpen)} />}
            {previewOn && (
              <Tip text="A browser beside the session">
                <button type="button" className="button" aria-pressed={previewOpen} onClick={() => setPreviewOpen(!previewOpen)}>
                  Preview
                </button>
              </Tip>
            )}
            {tile && (
              <Tip text="This project's sessions and side jobs on one view">
                <button type="button" className="button" onClick={() => openFocus(view.project)}>
                  Focus project
                </button>
              </Tip>
            )}
              </>
            )}
            <button type="button" className="button" onClick={back}>
              {backTo === "focus" ? "Back to Focus" : "Back to the hive"} <kbd>Esc</kbd>
            </button>
          </div>
        </div>
        <div className="chat-row">
          <section className="chat-main" aria-label="Chat">
            {chat ? (
              <Tabs project={view.project} sessions={tabs} current={view.session} root={overview?.chat.folder ?? null} />
            ) : (
              (root || tabs.length > 0) && <Tabs project={view.project} sessions={tabs} current={view.session} root={root} />
            )}
            {!chat && <GroupTabs project={view.project} current={view.session} />}
            <Banner session={view.session} project={view.project} />
            {!chat && <FromChatBanner session={view.session} />}
            {state?.error && <div className="chat-error">{state.error}</div>}
            {state?.loading && state.items.length === 0 && <p className="chat-opening">Opening…</p>}
            <div className="chat-body">
              <Transcript key={view.session} session={view.session} root={root} folds={folds} />
              {sheet?.session === view.session && <Sheet sheet={sheet} root={root} />}
              {!chat && <NotesPanel project={view.project} name={name} />}
              <ContextDialog session={view.session} />
              <CleanupDialog project={view.project} sessions={chat ? (overview?.chat.folders.find((f) => f.key === view.project)?.sessions ?? []) : (tile?.sessions ?? [])} />
              {!chat && <CommandsDialog project={view.project} name={name} />}
              {chat && <ChatHandoffDialog />}
            </div>
            <SearchBar session={view.session} />
            <Composer key={`composer:${view.session}`} session={view.session} />
          </section>
          {/* The two share the room beside the conversation; the preview's tabs stay to come back to. */}
          {claudeMdOpen === view.project ? <ClaudeMdPane project={view.project} session={view.session} name={name} /> : skillsOpen === view.project ? <SkillsPane project={view.project} name={name} /> : agentsOpen === view.project ? <AgentsPane project={view.project} name={name} /> : chat ? previewOpen && <PreviewPane project={view.project} /> : activeAgentsOpen ? <ActiveAgents key={view.session} session={view.session} project={view.project} root={root} /> : gitOpen && tile?.path ? <GitPane key={tile.path} root={tile.path} /> : tasksOpen ? <TasksPane key={view.project} project={view.project} /> : previewOpen && <PreviewPane project={view.project} />}
        </div>
        {!chat && <TerminalDock key={view.project} project={view.project} />}
      </div>
      {/* Open, it takes the right panel's place, which the stylesheet hides. */}
      <InboxPane />
      <RightPanel key={view.session} session={view.session} project={view.project} summary={summary} root={root} />
    </div>
  );
}
