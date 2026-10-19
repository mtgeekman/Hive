// The chat view (Phase 5a: read-only), laid out as the design canvas's Chat artboard: the project
// rail, then the project's header, its session tabs and the conversation, then the right panel.
// Phase 5b adds the composer and makes the conversation live.

import { useNow } from "../clock";
import { freshness, tint } from "../hive/fade";
import { useHive } from "../store";
import { RightPanel } from "./RightPanel";
import { Rail } from "./Rail";
import { Tabs } from "./Tabs";
import { Transcript } from "./Transcript";
import "./chat.css";
import "./code.css";

export function ChatView() {
  const view = useHive((s) => s.view);
  const overview = useHive((s) => s.overview);
  const sessions = useHive((s) => s.sessions);
  const facts = useHive((s) => (view.kind === "session" ? s.facts[view.session] : undefined));
  const back = useHive((s) => s.back);
  const now = useNow();
  if (view.kind !== "session") return null;
  const tile = overview?.tiles.find((t) => t.key === view.project);
  const summary = tile?.sessions.find((s) => s.id === view.session);
  const state = sessions[view.session];
  const root = tile?.path ?? null;
  const colors = tile ? tint(tile.hue, freshness(tile.lastActiveMs, now)) : null;
  const where = [tile?.path ?? view.project, facts?.branch, tile ? `${tile.sessions.length} ${tile.sessions.length === 1 ? "session" : "sessions"}` : null]
    .filter((part): part is string => !!part)
    .join(" · ");

  return (
    <div className="chat-view">
      <Rail current={view.project} />
      <section className="chat-main" aria-label="Chat">
        <div className="project-head">
          <span className="project-hex hex" style={colors ? { background: colors.rim } : undefined} aria-hidden="true">
            <span className="hex" style={colors ? { background: colors.fill } : undefined} />
          </span>
          <div className="project-titles">
            <h1>{tile?.name ?? view.project}</h1>
            <span className="mono project-where">{where}</span>
          </div>
          <div className="project-actions">
            <button type="button" className="button" onClick={back}>
              Back to the hive <kbd>Esc</kbd>
            </button>
          </div>
        </div>
        {tile && <Tabs project={view.project} sessions={tile.sessions} current={view.session} />}
        <div className="read-only-banner">
          <span className="badge">Read only</span>
          {summary && summary.live !== "notLive"
            ? "This session is open outside Hive. This view is read from the transcript on disk."
            : "No live process. This view is read from the transcript on disk."}
        </div>
        {state?.error && <div className="chat-error">{state.error}</div>}
        {state?.loading && state.items.length === 0 && <p className="chat-opening">Opening…</p>}
        <Transcript key={view.session} session={view.session} root={root} />
      </section>
      <RightPanel key={view.session} session={view.session} summary={summary} root={root} />
    </div>
  );
}
