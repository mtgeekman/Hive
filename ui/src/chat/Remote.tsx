// Remote Control in the right panel (Phase 7b.4, enhancement remote-control): a switch on the
// session's running process (Hive's own; a session run elsewhere takes no control requests from
// Hive), where it stands as the CLI says, and the session's link on claude.ai, opened in the
// browser. The CLI makes the connection; Hive sends a control request and opens a link. It ends
// with the process, which the warm pool therefore never stops while it is on.

import type { LiveState } from "../generated/core";
import { useHive } from "../store";

/** Where Remote Control stands, in words. */
function standing(live: LiveState | undefined): string {
  const remote = live?.remote;
  if (!remote) return live?.process.kind === "live" ? "Off" : "Off · needs the session running in Hive";
  switch (remote.state) {
    case "starting":
      return "Turning on…";
    // The bridge is ready before it reaches claude.ai, and connected once it has, well before a
    // device opens the link (p35: 0.4 s after the reply, 76 s before the message).
    case "ready":
      return "Connecting to claude.ai…";
    case "connected":
      // The link comes with the CLI's reply, which can come after the bridge's word, come late, or
      // say none Hive can read, so this promises none.
      return remote.url ? "On · open the link on another device" : "On · the CLI has given no link";
    case "failed":
      // Lost: the CLI may connect again (re-review RR1).
      return remote.detail ? `Lost · ${remote.detail}` : "Lost";
    default:
      return `On · ${remote.state}`;
  }
}

export function RemoteFact({ session, live }: { session: string; live: LiveState | undefined }) {
  const setRemoteControl = useHive((s) => s.setRemoteControl);
  const openLink = useHive((s) => s.openLink);
  const remote = live?.remote;
  const on = remote !== undefined;
  const running = live?.process.kind === "live";
  return (
    <>
      <dt>Remote</dt>
      <dd className="remote-fact">
        <button
          type="button"
          role="switch"
          className={`switch${on ? " on" : ""}`}
          aria-checked={on}
          aria-label="Remote Control"
          title={on ? "Turn Remote Control off" : "Go on with this session from claude.ai or your phone"}
          disabled={!running}
          onClick={() => void setRemoteControl(session, !on)}
        >
          <span className="switch-knob" aria-hidden="true" />
        </button>
        <span className="remote-state">{standing(live)}</span>
        {remote?.url && (
          <button type="button" className="panel-link" title={remote.url} onClick={() => openLink(remote.url!)}>
            Open link
          </button>
        )}
      </dd>
    </>
  );
}
