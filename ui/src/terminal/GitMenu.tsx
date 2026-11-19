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
      {root !== null && <GitQuick root={root} />}
    </span>
  );
}

function GitQuick({ root }: { root: string }) {
  const askGitCommit = useHive((s) => s.askGitCommit);
  const [open, setOpen] = useState(false);
  const [status, setStatus] = useState<GitStatus | null | undefined>(undefined);
  const [busy, setBusy] = useState<string | null>(null);
  const [said, setSaid] = useState<{ text: string; failed: boolean } | null>(null);
  const box = useRef<HTMLSpanElement>(null);
  const arrow = useRef<HTMLButtonElement>(null);

  const read = async () => {
    try {
      setStatus(await ipc().gitStatus(root));
    } catch (e) {
      setStatus(null);
      setSaid({ text: errorText(e), failed: true });
    }
  };

  const show = () => {
    setOpen(true);
    setStatus(undefined);
    setSaid(null);
    void read();
  };

  const close = (focus: boolean) => {
    setOpen(false);
    if (focus) arrow.current?.focus();
  };

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [open]);

  const act = async (what: GitAct, doing: string) => {
    setBusy(doing);
    setSaid(null);
    try {
      const text = await ipc().gitAct(root, what);
      setSaid({ text: text.trim() || "Done.", failed: false });
    } catch (e) {
      setSaid({ text: errorText(e), failed: true });
    }
    setBusy(null);
    await read();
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
        <div
          className="command-menu quick-menu git-quick"
          role="menu"
          aria-label="Git actions"
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            // The menu's Esc, before the window's, which would stop a turn or leave the session.
            e.preventDefault();
            e.stopPropagation();
            close(true);
          }}
        >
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
          {(busy !== null || said !== null || status === undefined) && (
            <div className={`git-quick-said${said?.failed ? " failed" : ""}`} role="status">
              {busy ?? (status === undefined ? "Reading the repository…" : said?.text)}
            </div>
          )}
        </div>
      )}
    </span>
  );
}
