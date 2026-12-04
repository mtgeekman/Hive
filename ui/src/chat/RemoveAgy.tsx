// Remove from Hive's question (the user's choice of 2026-12-04, option A): before an Antigravity
// session leaves Hive's list, with its agents, its copies of the rows going to the Recycle Bin.
// Held in the store, as the other dialogs over the window are, so the window's Esc order closes it
// before a turn stops, wherever the focus is (reviews of 32e00f5 and b91e3de).

import { useHive } from "../store";
import { holders } from "../chats";

export function RemoveAgyDialog() {
  const asked = useHive((s) => s.agyRemoving);
  const name = useHive((s) => {
    if (!asked) return null;
    const tile = holders(s.overview).find((t) => t.key === asked.project);
    return tile?.sessions.find((x) => x.id === asked.session)?.title ?? null;
  });
  const close = useHive((s) => s.closeAgyRemove);
  const removeAgy = useHive((s) => s.removeAgy);
  if (!asked) return null;
  return (
    <div className="dialog-backdrop">
      <section className="dialog task-delete-dialog" role="alertdialog" aria-modal="true" aria-labelledby="agy-remove-title">
        <h2 id="agy-remove-title">Remove “{name ?? asked.session}” from Hive?</h2>
        <p>
          Hive stops listing this Antigravity session and the agents it started, and its copies of their rows go to the Recycle Bin. Antigravity keeps its own record of the
          conversations, which Hive does not touch.
        </p>
        <div className="task-delete-actions">
          <button type="button" className="button" autoFocus onClick={close}>
            Cancel
          </button>
          <button
            type="button"
            className="button task-danger"
            onClick={() => {
              close();
              void removeAgy(asked.project, asked.session);
            }}
          >
            Remove
          </button>
        </div>
      </section>
    </div>
  );
}
