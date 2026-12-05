// The compact banner (7b.45, t554, the user's request of 2026-12-04; a user kept missing the right
// panel's Compact and the tab's mark): past the compact mark set in Settings, and with its own
// switch there on, a banner over the session's composer. Compact sends /compact as the Context
// row's does; Compact and Dismiss hide it until the session is under the mark again, as after a
// compaction.

import { useEffect } from "react";
import { useHive } from "../store";
import { compactMark, compactSuggested } from "./compact";

export function CompactBanner({ session }: { session: string }) {
  const at = useHive((s) => (s.settings?.compactBanner ? (s.settings.compactAt ?? null) : null));
  const context = useHive((s) => s.facts[session]?.context ?? null);
  const past = compactSuggested(context, at);
  // Dismiss holds until the session is under the mark; Compact until the context changes, as a
  // compaction changes it, and as the next turn does when the /compact was stopped or failed
  // (7b.46 review finding 3: holding it to the mark hid the banner for good then).
  const held = useHive((s) => s.compactDismissed[session]);
  const dismissed = held === true || (typeof held === "number" && context === held);
  const setDismissed = useHive((s) => s.setCompactDismissed);
  const send = useHive((s) => s.send);
  // As the Context row's Compact: while the session's process runs and no turn does.
  const compactable = useHive((s) => {
    const live = s.live[session];
    return live?.process.kind === "live" && live.turn.kind === "idle";
  });
  // Under the mark again (compacted), a dismissal is over.
  useEffect(() => {
    if (held !== undefined && (!past || !dismissed)) setDismissed(session, false);
  }, [past, held, dismissed, session, setDismissed]);
  if (!past || dismissed || at === null) return null;
  return (
    <div className="composer-notice compact-banner" role="status" aria-label="Compacting suggested">
      {`This session is past ${compactMark(at)} tokens, the mark in Settings: compacting it is suggested.`}
      <button
        type="button"
        className="button accent"
        disabled={!compactable}
        onClick={() => {
          // Hidden as on Dismiss (7b.46, t582): after the /compact turn, until the session's context
          // is read again, it is still past the mark, and the banner offered Compact a second time.
          setDismissed(session, context ?? true);
          void send(session, "/compact", []);
        }}
      >
        Compact
      </button>
      <button type="button" className="button" onClick={() => setDismissed(session, true)}>
        Dismiss
      </button>
    </div>
  );
}
