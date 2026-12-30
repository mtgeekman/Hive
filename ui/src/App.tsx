import { isNewChatKey } from "./chat/ChatHex";
import { useEffect } from "react";
import { working } from "./chat/live";
import { HandoffDialog } from "./chat/Handoff";
import { Banners } from "./chrome/Banners";
import { Header } from "./chrome/Header";
import { InboxPane } from "./chrome/Inbox";
import { SettingsPage } from "./chrome/Settings";
import { FocusView } from "./focus/FocusView";
import { setKey } from "./focus/sets";
import { HiveView } from "./hive/HiveView";
import { ipc, type CloseAsked } from "./ipc";
import { Palette } from "./palette/Palette";
import { ChatView } from "./chat/ChatView";
import { ImageViewer } from "./chat/Images";
import { LinkMenu } from "./chat/LinkMenu";
import { Rail } from "./chat/Rail";
import { LinkCard } from "./chrome/LinkCard";
import { ProjectDialog } from "./chrome/ProjectDialog";
import { RemoveAgyDialog } from "./chat/RemoveAgy";
import { RowMenu } from "./chat/RowMenu";
import { useNoBrowserMenu } from "./browserMenu";
import { type HiveStore, inboxOpen, projectName, useHive } from "./store";
import { matches, terminalKey } from "./terminal/shortcut";
import { TerminalDock } from "./terminal/TerminalDock";
import "./shell.css";

/** Whether a key comes from a text box inside a side pane beside the chat (`.side-pane`). */
function inSidePaneBox(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement) || target.closest(".side-pane") === null) return false;
  // A box one types in: not a checkbox, a radio button or the like (re-review RR3).
  const typed = target instanceof HTMLInputElement && !["checkbox", "radio", "button", "submit", "reset", "range", "color", "file", "image"].includes(target.type);
  return target instanceof HTMLTextAreaElement || typed || target.isContentEditable;
}

/**
 * Whether a key event comes from the terminal's screen, which takes every key; the dock's own
 * buttons do not (review R14).
 */
function fromTerminal(e: KeyboardEvent): boolean {
  return e.target instanceof Element && e.target.closest(".terminal-screen") !== null;
}

/** The close dialog's reason: what closing Hive now would stop. */
function closeText(asked: CloseAsked, state: HiveStore): string {
  const running = runningText(asked, state);
  if (!asked.unsaved) return running ?? "";
  // Core says so for the skills and the agents editors too.
  const unsaved = "A CLAUDE.md, a skill or an agent has unsaved changes, which closing Hive loses.";
  return running === null ? unsaved : `${running} ${unsaved}`;
}

/** What closing Hive would stop that is running; none when nothing is. */
function runningText(asked: CloseAsked, state: HiveStore): string | null {
  const names = asked.terminals.map((p) => projectName(state, p));
  const terminals =
    names.length === 1 ? `the terminal of ${names[0]}` : `the terminals of ${names.join(", ")}`;
  // Closing ends a terminal's console programs; a window started from it (an editor, a browser)
  // stays open, though it counts as running there (review R6). Remote Control runs in a
  // session's process, so its remote session ends with it (Phase 7b.4).
  const remote = asked.remote ? " Remote Control is on for a session: its remote session ends too." : "";
  if (asked.sessions && names.length > 0) {
    return `A session is working or waiting on you, and a command is running in ${terminals}. Closing Hive stops the session and ends the console programs running there.${remote}`;
  }
  if (names.length > 0) return `A command is running in ${terminals}. Closing Hive ends the console programs running there.${remote}`;
  if (asked.sessions) return `A session is working or waiting on you. Closing Hive stops every session it runs.${remote}`;
  if (asked.remote) return "Remote Control is on for a session. Closing Hive ends its remote session.";
  return null;
}

/**
 * The window: header, banners, the view, and under the chat and the Focus view the terminal dock.
 * The Hive view stays mounted while a session shows, so going back keeps its pan and zoom and
 * costs nothing (pillar 2). The Focus view mounts only while it shows, so it does no work behind
 * another view (review RV5): its selection is in the store, opening it reads its project from
 * what core holds, and it reads again when what should show changes.
 */
export function App() {
  // The browser's right-click menu only where it helps (7b.45).
  useNoBrowserMenu();
  const start = useHive((s) => s.start);
  const view = useHive((s) => s.view);
  const paletteOpen = useHive((s) => s.paletteOpen);
  const setPaletteOpen = useHive((s) => s.setPaletteOpen);
  const back = useHive((s) => s.back);
  const closeAsked = useHive((s) => s.closeAsked);
  const answerClose = useHive((s) => s.answerClose);
  const reason = useHive((s) => (s.closeAsked ? closeText(s.closeAsked, s) : ""));
  const toggleDock = useHive((s) => s.toggleDock);
  const settingsOpen = useHive((s) => s.settingsOpen);

  useEffect(() => start(), [start]);

  // Told from the frame the question is drawn in, not as the event comes: a page that runs and
  // draws nothing must have the shell ask instead (7b.53). A minimized window draws no frame.
  // Never cancelled, since an answer given before the frame came still means it was seen; one that
  // does not get through has the shell ask, which is right too.
  useEffect(() => {
    if (closeAsked === null) return;
    const shown = () => void ipc().closeShown().catch(() => undefined);
    if (document.hidden) shown();
    else requestAnimationFrame(shown);
  }, [closeAsked]);

  // Tauri's own drop handling is off so a file reaches the composer (7b.9, item 53). A file
  // dropped anywhere else must not take the whole window to it. The drag's first moment over an
  // element is a dragenter with no dragover, and a release then counts as not cancelled.
  useEffect(() => {
    const refuse = (e: DragEvent) => {
      if (e.target instanceof Element && e.target.closest(".composer-area")) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
    };
    window.addEventListener("dragenter", refuse);
    window.addEventListener("dragover", refuse);
    window.addEventListener("drop", refuse);
    return () => {
      window.removeEventListener("dragenter", refuse);
      window.removeEventListener("dragover", refuse);
      window.removeEventListener("drop", refuse);
    };
  }, []);

  // The settings page belongs to the view it opened over: a view changed under it (a session
  // picked with Ctrl K, a link to a session) closes it (review RV7).
  useEffect(() => {
    useHive.getState().setSettingsOpen(false);
    // So is a link's menu: what it offers depends on the view (Phase 7b.6).
    useHive.getState().closeLinkMenu();
    // And the list of the user's messages: left open, it would take the next Esc in another view
    // (Phase 7b.7 review F7).
    useHive.getState().closeMessages();
    // And a chat's message on its way to a project (7b.40 review finding 1).
    useHive.getState().closeChatHandoff();
  }, [view]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (matches(e, terminalKey(useHive.getState().settings))) {
        // The dock is under the chat and the Focus view only. Its key is a setting (Phase 7b.6,
        // item 35): another program's system-wide hotkey can take Ctrl+`.
        if (view.kind !== "hive") {
          e.preventDefault();
          toggleDock();
        }
      } else if (e.key === "Escape" && useHive.getState().closeAsked) {
        // What sits over the whole window takes Esc first, even with focus left in the terminal
        // under it: the close dialog, then the image (7b.3 review RV10, re-review RR1).
        useHive.getState().answerClose(false);
      } else if (e.key === "Escape" && useHive.getState().image) {
        useHive.getState().closeImage();
      } else if (e.key === "Escape" && useHive.getState().settingsOpen && !paletteOpen) {
        // The settings page covers the window, the terminal under it too (Phase 7b.5); the Hive
        // view's own keys are off while it shows.
        useHive.getState().setSettingsOpen(false);
      } else if (fromTerminal(e)) {
        // The terminal takes Ctrl+K, Esc and the rest (PSReadLine uses both).
      } else if (isNewChatKey(e)) {
        // A new chat, from any view (7b.40); never with the settings page over the window.
        e.preventDefault();
        if (!useHive.getState().settingsOpen) useHive.getState().newChat();
      } else if (e.ctrlKey && (e.key === "k" || e.key === "K")) {
        e.preventDefault();
        setPaletteOpen(true);
      } else if (e.ctrlKey && !e.altKey && (e.key === "f" || e.key === "F")) {
        // Never WebView2's own find bar, which cannot find rows not drawn; a session's search
        // finds them all (Phase 7b.4).
        e.preventDefault();
        if (view.kind === "session" && !paletteOpen) useHive.getState().openSearch(view.session);
      } else if (e.key === "Escape" && useHive.getState().linkCard !== null && !paletteOpen && !e.defaultPrevented) {
        // A hive:// link's card sits over every view (item 244).
        useHive.getState().closeLinkCard();
      } else if (e.key === "Escape" && useHive.getState().handoff !== null && !paletteOpen && !e.defaultPrevented) {
        // Continue on another model's dialog sits over every view (item 262).
        useHive.getState().closeHandoff();
      } else if (e.key === "Escape" && useHive.getState().projectDialog !== null && !paletteOpen && !e.defaultPrevented) {
        // A project's Rename or Place dialog sits over every view.
        useHive.getState().closeProjectDialog();
      } else if (e.key === "Escape" && useHive.getState().contextList !== null && !paletteOpen && !e.defaultPrevented) {
        // A context list's dialog sits over the window, opened from the right panel.
        useHive.getState().closeContextList();
      } else if (e.key === "Escape" && useHive.getState().agyRemoving !== null && !paletteOpen && !e.defaultPrevented) {
        // Remove from Hive's question sits over the window: it goes before a turn stops, wherever
        // the focus is (reviews of 32e00f5 and b91e3de).
        useHive.getState().closeAgyRemove();
      } else if (e.key === "Escape" && useHive.getState().cleanup !== null && !paletteOpen && !e.defaultPrevented) {
        // Over the window, and over a pane beside a session: it goes first.
        useHive.getState().closeCleanup();
      } else if (e.key === "Escape" && useHive.getState().chatHandoff !== null && !paletteOpen && !e.defaultPrevented) {
        // Start in project's picker or the notes dialog sits over the chat, wherever the focus
        // is: it goes before a turn stops (7b.40 review finding 1).
        useHive.getState().closeChatHandoff();
      } else if (e.key === "Escape" && useHive.getState().commandsOpen !== null && !paletteOpen && !e.defaultPrevented) {
        // The commands dialog sits over the window too (Phase 7b.8, item 48).
        useHive.getState().closeCommands();
      } else if (e.key === "Escape" && inSidePaneBox(e.target) && !paletteOpen && !e.defaultPrevented) {
        // Typed in a side pane's text box (an editor, the commit message), Esc does nothing: it
        // neither stops a turn nor leaves the session from inside one (7b.36 review finding 5, the
        // user's choice of 2026-11-25).
      } else if (e.key === "Escape" && view.kind !== "session" && useHive.getState().claudeMdOpen !== null && !paletteOpen && !e.defaultPrevented) {
        // The CLAUDE.md dialog of the Focus view goes first, asking when it holds changes. Beside a
        // session the Agent Instructions room is a side pane, which Esc leaves be as it does the
        // others (7b.36, the user's choice of 2026-11-25).
        useHive.getState().closeClaudeMd(false);
      } else if (e.key === "Escape" && useHive.getState().messagesOpen !== null && !paletteOpen && !e.defaultPrevented) {
        // The list of the user's messages pops up over the composer: it goes first (Phase 7b.7).
        useHive.getState().closeMessages();
      } else if (e.key === "Escape" && useHive.getState().notesOpen !== null && !paletteOpen && !e.defaultPrevented) {
        // A project's notes panel sits over the sheet: it goes first.
        useHive.getState().closeNotes();
      } else if (e.key === "Escape" && useHive.getState().search !== null && !paletteOpen && !e.defaultPrevented) {
        // Then the search bar, before the sheet and before Esc can stop a turn.
        useHive.getState().closeSearch();
      } else if (e.key === "Escape" && view.kind === "session" && useHive.getState().sheet?.session === view.session && !paletteOpen && !e.defaultPrevented) {
        // The sheet over the conversation goes first.
        useHive.getState().closeSheet();
      } else if (e.key === "Escape" && inboxOpen(useHive.getState()) && !paletteOpen && !e.defaultPrevented) {
        // The Messages pane is over the right panel, wherever the focus is: it goes before a turn
        // stops (7b.52).
        useHive.getState().setInboxOpen(false);
      } else if (e.key === "Escape" && view.kind === "session" && !paletteOpen && !e.defaultPrevented) {
        // While the session in view works, Esc stops its turn (the canvas's "Esc to
        // interrupt"); otherwise it goes back to the hive (decided at the 5b open).
        const hive = useHive.getState();
        if (working(hive.live[view.session])) hive.interrupt(view.session);
        else back();
      } else if (e.key === "Escape" && view.kind === "focus" && !paletteOpen && !e.defaultPrevented) {
        back();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [view, paletteOpen, setPaletteOpen, back, toggleDock]);

  return (
    <div className="app">
      <Header />
      <Banners />
      {/* One rail for the Hive view and the chat, kept across switches between them: built again
          with each, it was about a third of a switch's elements (7b.40, the switch's budget). The
          Focus view has none, so it is hidden there. */}
      <div className="workspace">
        <Rail home={view.kind === "hive"} current={view.kind === "session" ? view.project : null} hidden={view.kind === "focus"} />
        <div className="view" hidden={view.kind !== "hive"}>
          <div className="hive-home">
            <div className="hive-main">
              <HiveView active={view.kind === "hive" && !settingsOpen} />
            </div>
          </div>
        </div>
        {view.kind === "focus" && (
          <div className="view">
            <FocusView key={view.set ? setKey(view.set) : view.project} project={view.project} set={view.set} />
          </div>
        )}
        {view.kind === "session" && (
          <div className="view">
            <ChatView />
          </div>
        )}
        {/* A session's view draws its own, over its right panel. */}
        {view.kind !== "session" && <InboxPane />}
      </div>
      {/* The chat draws its own, under the conversation (item 242). */}
      {view.kind === "focus" && <TerminalDock key={view.project} project={view.project} />}
      <LinkMenu />
      <RowMenu />
      {paletteOpen && <Palette />}
      {settingsOpen && <SettingsPage />}
      <ImageViewer />
      <ProjectDialog />
      <RemoveAgyDialog />
      <HandoffDialog />
      <LinkCard />
      {closeAsked && (
        <div className="dialog-backdrop">
          <div className="dialog" role="alertdialog" aria-modal="true" aria-labelledby="close-title">
            <h2 id="close-title">Close Hive?</h2>
            <p>{reason}</p>
            <div className="dialog-actions">
              <button type="button" className="button" autoFocus onClick={() => answerClose(false)}>
                Keep Hive open
              </button>
              <button type="button" className="button danger" onClick={() => answerClose(true)}>
                Close Hive
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
