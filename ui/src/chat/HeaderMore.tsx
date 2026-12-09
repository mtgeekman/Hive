// The chat header's More menu (Phase 7b.24, item 248, decided 2026-11-07). At 1500 px with a pane
// beside the chat the header is about 600 px wide, and its buttons need about 760, so they fell
// under the project's name and still ran past the edge (measured in the real layout). When the
// buttons do not fit beside the name, Wiki, Repo, Agent Instructions, Active agents, Git (7b.28), Preview and
// Focus project go into More; Notes, Commands and Back stay. A wide header shows them all, as before.
// Since 7b.32 the header runs across the chat and the pane beside it, so a pane no longer
// narrows it, and More shows only when the window itself is narrow (the user's choice, 2026-11-14).

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useInstructions } from "../chrome/Instructions";
import { useQuickMenu } from "../chrome/quickMenu";
import { repoPages } from "../chrome/repoPages";
import { Tip } from "../chrome/Tip";
import { agentsPaneOpen, featureOn, gitPaneOpen, previewIsOpen, tasksOn, tasksPaneOpen, useHive } from "../store";
import { countText } from "../tasks/lists";

/** What the header keeps beside its buttons: its padding, the hex, two gaps and a short name. */
export const TITLE_ROOM = 48 + 26 + 2 * 16 + 120;

/** Whether buttons `full` wide fit in a header `width` wide beside the project's name. */
export function buttonsFit(width: number, full: number): boolean {
  return full + TITLE_ROOM <= width;
}

/**
 * Whether the header is too narrow for all its buttons: measured as it changes size. Their full
 * width is read while they all show, and kept for when they do not. The elements come as they are
 * drawn (callback refs): the chat view draws no header until a session shows. `buttons` names what
 * sets which buttons there are (the project, whether it has Wiki and Repo): a change measures them
 * anew, before paint, as those fold out of sight and change no folded width.
 */
export function useCompactHeader(h: HTMLElement | null, a: HTMLElement | null, buttons: string): boolean {
  const [compact, setCompact] = useState(false);
  // Another project's buttons are measured anew: its Wiki, Repo and Spend are its own (review 6).
  const [measured, setMeasured] = useState(buttons);
  if (measured !== buttons) {
    setMeasured(buttons);
    setCompact(false);
  }
  const now = useRef(compact);
  const full = useRef(0);
  // The folded buttons' width: a change in it while folded is a button that shows folded too (the
  // Spend chip), so all of them now need as much more or less (re-review RR2). Told so, not by
  // unfolding to look, which painted every button past the edge for a frame (third round).
  const folded = useRef<number | null>(null);
  useLayoutEffect(() => {
    now.current = compact;
  });
  // Before paint, so a project's first frame does not show every button past the edge (RR3).
  useLayoutEffect(() => {
    if (!h || !a || typeof ResizeObserver === "undefined") return;
    const check = () => {
      if (!now.current) {
        full.current = a.scrollWidth;
        folded.current = null;
      } else if (folded.current === null) {
        folded.current = a.scrollWidth;
      } else if (a.scrollWidth !== folded.current) {
        full.current += a.scrollWidth - folded.current;
        folded.current = a.scrollWidth;
      }
      setCompact(!buttonsFit(h.clientWidth, full.current));
    };
    const watch = new ResizeObserver(check);
    watch.observe(h);
    // The buttons too: a Spend chip, or Wiki and Repo, change their width with the header's the
    // same (review finding 6).
    watch.observe(a);
    check();
    return () => watch.disconnect();
  }, [h, a, measured]);
  return compact;
}

/** The buttons a narrow header folds away, as a menu; Esc closes it and stops no turn. */
export function HeaderMore({ project, canFocus, running = 0 }: { project: string; canFocus: boolean; running?: number }) {
  // Off in Settings, a feature's entries go (7b.45, t552).
  const link = useHive((s) => (featureOn(s, "notes") ? (s.notes?.[project]?.link ?? null) : null));
  const repo = useHive((s) => (featureOn(s, "notes") ? (s.notes?.[project]?.repo ?? null) : null));
  const repoGitlab = useHive((s) => s.notes?.[project]?.repoGitlab ?? false);
  const gitOn = useHive((s) => featureOn(s, "git"));
  const previewOn = useHive((s) => featureOn(s, "preview"));
  const previewOpen = useHive(previewIsOpen);
  const activeAgentsOpen = useHive(agentsPaneOpen);
  const gitOpen = useHive(gitPaneOpen);
  const tasksOpen = useHive(tasksPaneOpen);
  const tasksShown = useHive(tasksOn);
  const openTasks = useHive((s) => s.taskCounts[project] ?? null);
  const instructions = useInstructions(project);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  // Opened, the keyboard starts on its first item.
  useEffect(() => {
    if (open) box.current?.querySelector<HTMLButtonElement>("[role^=menuitem]")?.focus();
  }, [open]);
  // A quick menu as the Commands and Git arrows' (7b.36): Esc closes it and stops no turn, and a
  // press outside or the focus going elsewhere closes it (7b.34 re-review RR2).
  useQuickMenu(open, box, (refocus) => {
    setOpen(false);
    if (refocus) button.current?.focus();
  });
  const act = (f: () => void) => () => {
    setOpen(false);
    f();
  };
  const s = useHive.getState;
  const move = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const items = [...(box.current?.querySelectorAll<HTMLButtonElement>("[role^=menuitem]") ?? [])];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    items[(i + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
    e.preventDefault();
  };
  return (
    <span className="header-more" ref={box}>
      <Tip text="The rest of this header's buttons">
        <button ref={button} type="button" className="button" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
          More ▾
        </button>
      </Tip>
      {open && (
        <div className="header-more-list" role="menu" aria-label="More" onKeyDown={move}>
          {link && (
            <button type="button" role="menuitem" onClick={act(() => s().openLink(link))}>
              Wiki
            </button>
          )}
          {repo && (
            <button type="button" role="menuitem" onClick={act(() => s().openLink(repo))}>
              Repo
            </button>
          )}
          {/* The Repo arrow's pages (7b.47, t634), each under Repo. */}
          {repo &&
            repoPages(repo, repoGitlab).map((page) => (
              <button key={page.label} type="button" role="menuitem" className="header-more-sub" aria-label={`Repo: ${page.label}`} title={page.url} onClick={act(() => s().openLink(page.url))}>
                {page.label}
              </button>
            ))}
          <button type="button" role="menuitemcheckbox" aria-checked={instructions.showing !== null} onClick={act(instructions.toggle)}>
            Agent Instructions{instructions.held ? " *" : ""}
          </button>
          <button type="button" role="menuitemcheckbox" aria-checked={activeAgentsOpen} onClick={act(() => s().setActiveAgentsOpen(!activeAgentsOpen))}>
            Active agents{running > 0 ? ` (${running} running)` : ""}
          </button>
          {tasksShown && (
            <button type="button" role="menuitemcheckbox" aria-checked={tasksOpen} onClick={act(() => s().setTasksOpen(!tasksOpen))}>
              Tasks{openTasks ? ` (${countText(openTasks).short})` : ""}
            </button>
          )}
          {gitOn && (
            <button type="button" role="menuitemcheckbox" aria-checked={gitOpen} onClick={act(() => s().setGitOpen(!gitOpen))}>
              Git
            </button>
          )}
          {previewOn && (
            <button type="button" role="menuitemcheckbox" aria-checked={previewOpen} onClick={act(() => s().setPreviewOpen(!previewOpen))}>
              Preview
            </button>
          )}
          {canFocus && (
            <button type="button" role="menuitem" onClick={act(() => s().openFocus(project))}>
              Focus project
            </button>
          )}
        </div>
      )}
    </span>
  );
}
