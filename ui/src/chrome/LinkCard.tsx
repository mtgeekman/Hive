// A hive:// link Hive could not open where it points (Phase 7b.24, item 244, decided 2026-11-07):
// its session is not on this disk (another machine's, or gone), its line is not in it, or it is no
// link of Hive's. The card says which, never nothing; for a session elsewhere it names the machine
// when the link does, and copies the session's id.

import { useHive } from "../store";
import { CopyButton } from "./CopyButton";

export function LinkCard() {
  const card = useHive((s) => s.linkCard);
  const close = useHive((s) => s.closeLinkCard);
  if (card === null) return null;
  return (
    <div className="dialog-backdrop">
      <section className="dialog commands-dialog project-dialog link-card" role="dialog" aria-modal="true" aria-label="A hive:// link">
        <div className="commands-head">
          <h2>{card.kind === "refused" ? "Not a link Hive can open" : card.kind === "noLine" ? "The line is not there" : "Not on this machine"}</h2>
          <button type="button" className="button commands-close" onClick={close}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
        {card.kind === "elsewhere" && (
          <>
            <p>
              {card.machine !== null ? (
                <>
                  This session is on <strong>{card.machine}</strong>, not this machine.
                </>
              ) : (
                "This session is not on this machine: it is another machine's, or it has been deleted."
              )}
            </p>
            <div className="link-card-id">
              <code className="mono">{card.session}</code>
              <CopyButton text={card.session} label="Copy id" className="button" ariaLabel="Copy the session's id" />
            </div>
          </>
        )}
        {card.kind === "noLine" && <p>The session is open, but the line this link points at is not in it any more, so it shows its end.</p>}
        {card.kind === "refused" && (
          <>
            <p>{card.why}</p>
            <code className="mono link-card-text">{card.text}</code>
          </>
        )}
      </section>
    </div>
  );
}
