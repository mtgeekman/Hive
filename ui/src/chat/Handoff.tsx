// Continue on another model (Phase 7b.26, item 262, the user's idea, 2026-11-11): a session's
// engine and server are fixed for its life, so switching is a new session. Hive asks the session
// itself for a handoff in one turn, shows the reply to edit beside a picker of Claude's models and
// the local servers, and Start opens a new session in the same folder on the model picked, with
// the handoff as its first message. Nothing is carried but that text.

import { useState } from "react";
import type { Item, LiveState, LocalServer } from "../generated/core";
import { useHive } from "../store";
import { localChoice } from "./live";

export { HANDOFF_CHOICE, HANDOFF_PROMPT } from "./live";

const NO_SERVERS: LocalServer[] = [];

/** The handoff: the text of the last reply after the prompt sent as `uuid`, once there is one. */
export function handoffReply(items: Item[], uuid: string): string | null {
  const at = items.findIndex((i) => i.id === `line:${uuid}`);
  if (at < 0) return null;
  let text: string | null = null;
  for (const item of items.slice(at + 1)) {
    if (item.body.kind !== "reply") continue;
    const said = item.body.blocks
      .flatMap((b) => (b.kind === "text" ? [b.text] : []))
      .join("\n\n")
      .trim();
    if (said !== "") text = said;
  }
  return text;
}

export function HandoffDialog() {
  const handoff = useHive((s) => s.handoff);
  if (!handoff) return null;
  return <Dialog key={handoff.uuid} from={handoff.from} uuid={handoff.uuid} failed={handoff.error} turnsBefore={handoff.turns} />;
}

/**
 * Why no handoff will come, though the request went (review finding 6): the session refused it
 * (live elsewhere, its state unknown), or its turn ended with no text (an API error, a Stop, a
 * process that died). A reply that lands after this still opens the editor.
 */
export function noHandoff(live: LiveState | undefined, turnsBefore: number): string | null {
  if (!live || live.turn.kind === "working") return null;
  if (live.refused !== null) return live.notice ?? "The session did not take the request.";
  if (live.turns > turnsBefore) return "The session's turn ended without a handoff. Close this and ask again, or ask it yourself.";
  return null;
}

function Dialog({ from, uuid, failed, turnsBefore }: { from: string; uuid: string; failed: string | null; turnsBefore: number }) {
  const close = useHive((s) => s.closeHandoff);
  const continueOn = useHive((s) => s.continueOn);
  const items = useHive((s) => s.sessions[from]?.items);
  const working = useHive((s) => s.live[from]?.turn.kind === "working");
  const models = useHive((s) => s.live[from]?.info?.models);
  const servers = useHive((s) => s.settings?.localServers) ?? NO_SERVERS;
  // The reply as written, until the user edits it.
  const [edited, setText] = useState<string | null>(null);
  const [model, setModel] = useState("");
  const [starting, setStarting] = useState(false);
  const text = edited ?? (items && !working ? handoffReply(items, uuid) : null);
  const ready = text !== null;
  const ended = useHive((s) => noHandoff(s.live[from], turnsBefore));
  return (
    <div className="dialog-backdrop">
      <section className="dialog commands-dialog handoff-dialog" role="dialog" aria-modal="true" aria-label="Continue on another model">
        <div className="commands-head">
          <h2>Continue on another model</h2>
          <button type="button" className="button commands-close" onClick={close}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
        {failed && !ready ? (
          <p className="settings-note warn" role="alert">
            {failed}
          </p>
        ) : ended && !ready ? (
          <p className="settings-note warn" role="alert">
            {ended}
          </p>
        ) : !ready ? (
          <p className="claude-md-note" role="status">
            The session is writing its handoff...
          </p>
        ) : (
          <form
            className="project-form"
            onSubmit={(e) => {
              e.preventDefault();
              if (text.trim() === "" || starting) return;
              setStarting(true);
              void continueOn(from, text, model).then((ok) => {
                setStarting(false);
                if (ok) close();
              });
            }}
          >
            <p className="claude-md-note">The new session starts in this session's folder with this as its first message. Change it as you like.</p>
            <textarea autoFocus className="field handoff-text" aria-label="Handoff" rows={14} value={text} onChange={(e) => setText(e.target.value)} />
            <label className="settings-row">
              <span>Continue on</span>
              <select aria-label="Continue on" value={model} onChange={(e) => setModel(e.target.value)}>
                <option value="">The CLI's default</option>
                <optgroup label="Claude">
                  {(models ?? []).map((m) => (
                    <option key={m.value} value={m.value}>
                      {m.label}
                    </option>
                  ))}
                </optgroup>
                {servers.length > 0 && (
                  <optgroup label="Local">
                    {servers.map((s) => (
                      <option key={s.id} value={localChoice(s.id)}>
                        {s.name}
                      </option>
                    ))}
                  </optgroup>
                )}
              </select>
            </label>
            <div className="card-actions">
              <button type="button" className="button" onClick={close}>
                Cancel
              </button>
              <button type="submit" className="button accent" disabled={text.trim() === "" || starting}>
                Start the new session
              </button>
            </div>
          </form>
        )}
      </section>
    </div>
  );
}
