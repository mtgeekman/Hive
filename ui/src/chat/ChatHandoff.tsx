// A chat's message on its way to a project (7b.40, decided with the user 2026-11-27): each of a
// chat's replies has a menu with Start in project (a new session there, the message in its box,
// unsent) and Save to project notes (a dialog with the notes and the message after them, saved
// as the notes panel saves). Both pick the project in one picker. Hive sends nothing itself.

import { useMemo, useState } from "react";
import { holders, isChatSession } from "../chats";
import type { Item } from "../generated/core";
import { useHive } from "../store";
import { prefill } from "./Composer";

/** A reply's words, as the user reads them: its text blocks, thinking and tool calls left out. */
export function replyText(item: Item): string {
  if (item.body.kind !== "reply") return "";
  return item.body.blocks
    .flatMap((b) => (b.kind === "text" ? [b.text.trim()] : []))
    .filter(Boolean)
    .join("\n\n");
}

/** A chat reply's menu: Start in project and Save to project notes. Nothing for a project's reply. */
export function ReplyMenu({ session, item }: { session: string; item: Item }) {
  const chat = useHive((s) => isChatSession(s.overview, s.drafts, session));
  const open = useHive((s) => s.openChatHandoff);
  const [shown, setShown] = useState(false);
  const text = replyText(item);
  if (!chat || text === "") return null;
  const pick = (action: "start" | "notes") => {
    setShown(false);
    open(action, session, text);
  };
  return (
    <span
      className="reply-menu"
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setShown(false);
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape" && shown) {
          e.preventDefault();
          e.stopPropagation();
          setShown(false);
        }
      }}
    >
      <button type="button" className="reply-menu-button" aria-label="Message actions" aria-haspopup="menu" aria-expanded={shown} onClick={() => setShown(!shown)}>
        ...
      </button>
      {shown && (
        <div className="menu reply-menu-list" role="menu" aria-label="Message actions">
          <button type="button" role="menuitem" onClick={() => pick("start")}>
            Start in project...
          </button>
          <button type="button" role="menuitem" onClick={() => pick("notes")}>
            Save to project notes...
          </button>
        </div>
      )}
    </span>
  );
}

/** The project picker, then the notes dialog, while a chat's message is on its way. */
export function ChatHandoffDialog() {
  const asked = useHive((s) => s.chatHandoff);
  if (!asked) return null;
  return asked.project === null ? <ProjectPicker key={`${asked.action}${asked.from}`} /> : <NotesAppend key={asked.project} project={asked.project} />;
}

function ProjectPicker() {
  const asked = useHive((s) => s.chatHandoff)!;
  const tiles = useHive((s) => s.overview?.tiles);
  const pickChatHandoff = useHive((s) => s.pickChatHandoff);
  const pickChatHandoffFolder = useHive((s) => s.pickChatHandoffFolder);
  const close = useHive((s) => s.closeChatHandoff);
  const [filter, setFilter] = useState("");
  const [chosen, setChosen] = useState<string | null>(null);
  const shown = useMemo(() => {
    const q = filter.trim().toLowerCase();
    return (tiles ?? []).filter((t) => q === "" || t.name.toLowerCase().includes(q) || (t.path ?? "").toLowerCase().includes(q));
  }, [tiles, filter]);
  const current = chosen !== null && shown.some((t) => t.key === chosen) ? chosen : (shown[0]?.key ?? null);
  const start = asked.action === "start";
  const go = () => {
    if (current === null) return;
    const text = asked.text;
    const id = pickChatHandoff(current);
    if (id !== null) prefill(id, text);
  };
  const title = start ? "Start in project" : "Save to project notes";
  return (
    <div className="chat-handoff-backdrop" onPointerDown={(e) => e.target === e.currentTarget && close()}>
      <div
        className="chat-handoff"
        role="dialog"
        aria-label={title}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            close();
          }
        }}
      >
        <h2>{title}</h2>
        <p className="chat-handoff-note">
          {start
            ? "A new session opens there with this message in its box. Nothing is sent until you press Send."
            : "The project's notes open with this message after them, to read over before you save."}
        </p>
        <input
          className="text-input"
          aria-label="Filter projects"
          placeholder="Filter projects"
          autoFocus
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              go();
            }
          }}
        />
        <ul className="chat-handoff-list" role="listbox" aria-label="Projects">
          {shown.map((t) => (
            <li key={t.key} role="option" aria-selected={t.key === current} className={t.key === current ? "chosen" : undefined} onClick={() => setChosen(t.key)} onDoubleClick={go}>
              <span className="chat-handoff-name">{t.name}</span>
              <span className="chat-handoff-path mono">{t.path ?? t.key}</span>
            </li>
          ))}
          {shown.length === 0 && <li className="chat-handoff-none">No project matches</li>}
        </ul>
        <div className="chat-handoff-actions">
          {/* A folder that is no project yet, as Add project picks one (7b.39). */}
          {start && (
            <button
              type="button"
              className="button chat-handoff-new"
              onClick={() => {
                const text = asked.text;
                void pickChatHandoffFolder((id) => prefill(id, text));
              }}
            >
              New project...
            </button>
          )}
          <button type="button" className="button" onClick={close}>
            Cancel
          </button>
          <button type="button" className="button accent" disabled={current === null} onClick={go}>
            {start ? "Open session" : "Open notes"}
          </button>
        </div>
      </div>
    </div>
  );
}

/** The project's notes with the chat's message after them, saved as the notes panel saves. */
function NotesAppend({ project }: { project: string }) {
  const asked = useHive((s) => s.chatHandoff)!;
  const notes = useHive((s) => s.notes);
  const failed = useHive((s) => s.notesFailed);
  const name = useHive((s) => s.overview?.tiles.find((t) => t.key === project)?.name ?? project);
  const saveNotes = useHive((s) => s.saveNotes);
  const close = useHive((s) => s.closeChatHandoff);
  const kept = notes?.[project];
  const [text, setText] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const shown = text ?? [kept?.text.trimEnd(), asked.text].filter(Boolean).join("\n\n");
  return (
    <div className="chat-handoff-backdrop" onPointerDown={(e) => e.target === e.currentTarget && close()}>
      <div
        className="chat-handoff notes"
        role="dialog"
        aria-label={`Save to ${name}'s notes`}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            close();
          }
        }}
      >
        <h2>Save to {name}&apos;s notes</h2>
        {notes === null && failed !== null ? (
          // Read and refused: they stay closed to saving, as the notes panel keeps them (7b.42).
          <p className="chat-handoff-problem" role="alert">
            Hive could not read the notes: {failed}
          </p>
        ) : notes === null ? (
          <p className="chat-handoff-note">Reading the notes...</p>
        ) : (
          <>
            <p className="chat-handoff-note">The notes as they are, then the message. Change anything before you save; Cancel keeps the notes as they were.</p>
            <textarea className="chat-handoff-text" aria-label={`${name}'s notes`} value={shown} onChange={(e) => setText(e.target.value)} />
          </>
        )}
        {problem !== null && (
          <p className="chat-handoff-problem" role="alert">
            {problem}
          </p>
        )}
        <div className="chat-handoff-actions">
          <button type="button" className="button" onClick={close}>
            Cancel
          </button>
          <button
            type="button"
            className="button accent"
            disabled={notes === null || saving}
            onClick={() => {
              setSaving(true);
              void saveNotes(project, shown, kept?.link ?? "").then((why) => {
                setSaving(false);
                if (why === null) close();
                else setProblem(why);
              });
            }}
          >
            Save
          </button>
        </div>
      </div>
    </div>
  );
}

/** Over a session Start in project began: where its message came from, until it is sent. */
export function FromChatBanner({ session }: { session: string }) {
  const from = useHive((s) => (s.drafts[session] ? s.fromChat[session] : undefined));
  const chatKey = useHive((s) => (from ? (holders(s.overview).find((h) => h.chat && h.sessions.some((one) => one.id === from))?.key ?? s.drafts[from]?.project ?? null) : null));
  const title = useHive((s) => (from ? (holders(s.overview).flatMap((h) => h.sessions).find((one) => one.id === from)?.title ?? null) : null));
  const openSession = useHive((s) => s.openSession);
  if (!from) return null;
  return (
    <div className="from-chat" role="note">
      <span>From the chat{title ? ` "${title}"` : ""}. The message is in the box below: read it over, change it if you like, then Send.</span>
      {chatKey && (
        <button type="button" className="button" onClick={() => openSession(chatKey, from)}>
          Open the chat
        </button>
      )}
    </div>
  );
}
