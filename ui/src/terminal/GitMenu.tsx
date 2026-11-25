// The Git button in a project's header, with an arrow joined to it (7b.34, the user's item and
// choice of 2026-11-19): the button opens and closes the git pane as before; the arrow opens a menu
// of Fetch, Pull and Push, each a run of the user's own git as the pane's buttons are, and
// Commit…, which opens the pane on its commit box. The menu reads the repository when it opens,
// so Pull and Push carry how far behind and ahead the branch is, and says what git said, staying
// open until the user closes it (Esc, the arrow again, or a click outside).

import { useEffect, useRef, useState } from "react";
import { Tip } from "../chrome/Tip";
import type { GitAct, GitStatus } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { useHive } from "../store";

export function GitButton({ root, open, onToggle }: { root: string | null; open: boolean; onToggle: () => void }) {
  return (
    <span className="split-button">
      <Tip text="The project's git: changes, history, branches and tags, beside the session">
        <button type="button" className="button split-main" aria-pressed={open} onClick={onToggle}>
          Git
        </button>
      </Tip>
      {/* Keyed by the folder: a menu open as the project changes closes, holding nothing of the
          last one's (review finding 7). */}
      {root !== null && <GitQuick key={root} root={root} />}
    </span>
  );
}

function GitQuick({ root }: { root: string }) {
  const askGitCommit = useHive((s) => s.askGitCommit);
  const setQuickMenu = useHive((s) => s.setQuickMenu);
  const [open, setOpen] = useState(false);
  // The store's one read, which the git pane and the dock share (7b.36), shown only once this
  // opening's own read is in, so Pull and Push carry counts read as the menu opened.
  const readGit = useHive((s) => s.readGit);
  const [fresh, setFresh] = useState(false);
  const stored = useHive((s) => s.gitRepos[root]?.status);
  const status: GitStatus | null | undefined = fresh ? stored : undefined;
  // A read that failed says why; null status is git's own word that this is no repository
  // (review finding 8).
  const [failed, setFailed] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [said, setSaid] = useState<{ text: string; failed: boolean } | null>(null);
  const box = useRef<HTMLSpanElement>(null);
  const arrow = useRef<HTMLButtonElement>(null);

  /** Reads the repository; answers why it could not, if it could not. */
  const read = async (): Promise<string | null> => {
    const why = await readGit(root);
    if (why === null) setFresh(true);
    setFailed(why);
    return why;
  };

  const show = () => {
    setOpen(true);
    setFresh(false);
    setFailed(null);
    setSaid(null);
    void read();
  };

  // A quick menu, as the Commands arrow's: the preview page gives way, and other Esc guards
  // know it is open (review finding 2).
  useEffect(() => {
    setQuickMenu(open);
    return () => setQuickMenu(false);
  }, [open, setQuickMenu]);

  const close = (focus: boolean) => {
    setOpen(false);
    if (focus) arrow.current?.focus();
  };

  // A press outside closes it, and Esc closes it wherever the focus is, before anything under it
  // (review finding 1: with the focus on the arrow, Esc stopped the turn).
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      arrow.current?.focus();
    };
    // The focus gone elsewhere (the palette, a dialog, the message box) closes it, so what has the
    // focus gets the next Esc, the topmost thing first (re-review RR2).
    const left = (e: FocusEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    document.addEventListener("focusin", left);
    window.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("focusin", left);
      window.removeEventListener("keydown", key, true);
    };
  }, [open]);

  const act = async (what: GitAct, doing: string) => {
    setBusy(doing);
    setSaid(null);
    let said: { text: string; failed: boolean };
    try {
      const text = await ipc().gitAct(root, what);
      said = { text: text.trim() || "Done.", failed: false };
    } catch (e) {
      said = { text: errorText(e), failed: true };
    }
    // The counts read again; a read that fails says they are not fresh (re-review RR4).
    const unread = await read();
    setSaid(unread === null ? said : { text: `${said.text}\nThe repository could not be read again: ${unread}`, failed: true });
    setBusy(null);
  };

  const ready = status !== undefined && status !== null;
  const ahead = status?.ahead ?? 0;
  const behind = status?.behind ?? 0;
  const publish = ready && status.upstream === null && status.branch !== null;

  return (
    <span className="quick-commands" ref={box}>
      <Tip text="Fetch, pull, push or commit">
        <button
          ref={arrow}
          type="button"
          className="button split-arrow"
          aria-label="Git actions"
          aria-haspopup="menu"
          aria-expanded={open}
          onClick={() => (open ? close(false) : show())}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && !open) {
              e.preventDefault();
              show();
            }
          }}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path d="M2 3.5l3 3 3-3" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </button>
      </Tip>
      {open && (
        <div className="command-menu quick-menu git-quick" role="menu" aria-label="Git actions">
          {status === null ? (
            <div className="quick-none" role="none">
              Not in a git repository
            </div>
          ) : (
            <>
              <button type="button" role="menuitem" autoFocus disabled={!ready || busy !== null} onClick={() => void act({ kind: "fetch" }, "Fetching…")}>
                ⟳ Fetch
              </button>
              <button type="button" role="menuitem" disabled={!ready || busy !== null || status.upstream === null} onClick={() => void act({ kind: "pull" }, "Pulling…")}>
                ↓ Pull{behind > 0 ? ` ${behind}` : ""}
              </button>
              <button type="button" role="menuitem" disabled={!ready || busy !== null || status.branch === null} onClick={() => void act({ kind: "push" }, "Pushing…")}>
                {publish ? "↑ Publish branch" : `↑ Push${ahead > 0 ? ` ${ahead}` : ""}`}
              </button>
              <button
                type="button"
                role="menuitem"
                className="git-quick-commit"
                disabled={!ready}
                onClick={() => {
                  close(false);
                  askGitCommit();
                }}
              >
                Commit…
              </button>
            </>
          )}
          {(busy !== null || said !== null || status === undefined || failed !== null) && (
            <div className={`git-quick-said${said?.failed || (failed !== null && busy === null && said === null) ? " failed" : ""}`} role="status">
              {busy ?? said?.text ?? failed ?? "Reading the repository…"}
            </div>
          )}
        </div>
      )}
    </span>
  );
}
