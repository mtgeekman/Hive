// The git pane (Phase 7b.25, item 255, decided with the user 2026-11-11, mock-up of the same
// date): the repository holding the project's folder, read and changed through the user's own git
// (core's `git` module). Since 7b.28 (item 265, the user's request of 2026-11-12) it is a pane of
// the room beside the chat, with Agent Instructions, Active agents and Preview, one at a time and
// at their width; the header's Git button opens and closes it, and the terminal has the dock.
//
// It reads the repository when it shows (opened, or its project shown with it open), after each of
// its own acts, when Hive's window gains the focus, and on its refresh button (decided 2026-11-11).
// Fetch, Pull and Push reach origin only on the user's click (pillar 3 amendment 2026-11-11); the
// acts write the repository only on the user's click (pillar 1 amendment 2026-11-11). Pull is
// fast-forward only, Push makes a new branch's upstream on origin, Commit takes only what is staged.
//
// Since 7b.50 the Worktrees menu shows the repository's other worktrees, and picking one has the
// pane show that one, to stage, unstage and commit in; the chat and the terminal stay in the
// project's folder (pillar 1 amendment 2026-12-22).

import { openRowMenu } from "../chat/RowMenu";
import { type CSSProperties, useCallback, useEffect, useRef, useState } from "react";
import { GitGrip } from "../chat/PreviewGrip";
import { useNow } from "../clock";
import { useQuickMenu } from "../chrome/quickMenu";
import { Tip } from "../chrome/Tip";
import { type GitAct, type GitBranch, type GitCommit, type GitCommitDetail, type GitDiff, type GitFile, type GitRemoval, type GitStatus, type GitTag, type GitWorktree, PREVIEW_WIDTH_DEFAULT } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { gitKey, useHive } from "../store";

/** What the pane shows: the changes, the history, or a file's diff opened from either. */
type Shown =
  | { kind: "changes" }
  | { kind: "history" }
  | { kind: "tags" }
  | { kind: "diff"; file: GitFile; staged: boolean }
  | { kind: "commitDiff"; sha: string; file: GitFile };

/** How long ago `ms` was, in a few words. */
export function ago(ms: number, now: number): string {
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.floor(hours / 24)} d ago`;
}

/** A path's folder and its name, the folder drawn faint. */
function PathText({ path }: { path: string }) {
  const cut = path.lastIndexOf("/") + 1;
  return (
    <span className="git-path" title={path}>
      <span className="git-folder">{path.slice(0, cut)}</span>
      {path.slice(cut)}
    </span>
  );
}

/** A file's kind as the list shows it: an untracked file is new. */
function kindLabel(kind: string): string {
  return kind === "?" ? "U" : kind;
}

function Counts({ file }: { file: GitFile }) {
  if (file.kind === "?") return <span className="git-new">new</span>;
  if (file.added === null) return <span className="git-new">binary</span>;
  return (
    <span className="git-counts">
      <span className="git-added">+{file.added}</span>
      <span className="git-removed">−{file.removed}</span>
    </span>
  );
}

/** What git said of the last act, or why it failed. */
type Said = { text: string; failed: boolean };

export function GitPane({ root }: { root: string }) {
  // The other worktree shown, if any; the project's own folder otherwise.
  const [worktree, setWorktree] = useState<string | null>(null);
  // Here, not in the repository's pane, so what git said of a removal outlives the pane removed.
  const [said, setSaid] = useState<Said | null>(null);
  // Each one's unsent commit message, so a look at another worktree loses none.
  const [messages, setMessages] = useState<Record<string, string>>({});
  // Commit… in the header's Git menu means the project's own folder.
  const commitAsked = useHive((s) => s.gitCommitPending !== null);
  if (commitAsked && worktree !== null) {
    setWorktree(null);
    setSaid(null);
  }
  const at = worktree ?? "";
  return (
    <RepoPane
      key={at}
      root={root}
      worktree={worktree}
      onWorktree={setWorktree}
      said={said}
      setSaid={setSaid}
      message={messages[at] ?? ""}
      setMessage={(m) => setMessages((all) => ({ ...all, [at]: m }))}
    />
  );
}

function RepoPane({
  root,
  worktree,
  onWorktree,
  said,
  setSaid,
  message,
  setMessage,
}: {
  root: string;
  worktree: string | null;
  onWorktree: (path: string | null) => void;
  said: Said | null;
  setSaid: (said: Said | null) => void;
  message: string;
  setMessage: (m: string) => void;
}) {
  const key = gitKey(root, worktree);
  // The room's width, which the preview and the agents pane keep too: they take turns there.
  const [dragged, setDragged] = useState<number | null>(null);
  const keptWidth = useHive((s) => s.settings?.previewWidth ?? null);
  const width = dragged ?? keptWidth ?? PREVIEW_WIDTH_DEFAULT;
  const setGitOpen = useHive((s) => s.setGitOpen);
  const now = useNow();
  // The repository as last read, by this pane, the Git button's menu or the dock (7b.36): one
  // read for all three. None until a first read ends.
  const repo = useHive((s) => s.gitRepos[key]);
  const status = repo?.status;
  const readGit = useHive((s) => s.readGit);
  const [shown, setShown] = useState<Shown>({ kind: "changes" });
  // Commit… from the Git button's menu (7b.34): the changes, the cursor in the commit box, once,
  // when the box is there (the repository read); a later read takes no focus.
  const commitAsked = useHive((s) => s.gitCommitPending !== null);
  const gitCommitTaken = useHive((s) => s.gitCommitTaken);
  if (commitAsked && shown.kind !== "changes") setShown({ kind: "changes" });
  useEffect(() => {
    if (!commitAsked || !status) return;
    const box = document.querySelector<HTMLTextAreaElement>(".git-commit textarea");
    if (!box) return;
    box.focus();
    gitCommitTaken();
  }, [commitAsked, status, shown, gitCommitTaken]);
  const [busy, setBusy] = useState<string | null>(null);
  const [branchMenu, setBranchMenu] = useState(false);
  // This pane's own reads of the repository (as it shows, at a focus, after an act, on its
  // refresh) that moved none of `logKey`'s parts. With those parts, it is what the History tab reads
  // its log again on (review finding 7): a read that moved them reads it through them, once (7b.36
  // third round), whoever asked for it; the dock's and the Git button's menu's other reads do not
  // (review finding 8).
  const [reads, setReads] = useState(0);

  const read = useCallback(async () => {
    const was = logKey(useHive.getState().gitRepos[key]?.status);
    const why = await readGit(root, worktree);
    if (why === null) {
      if (logKey(useHive.getState().gitRepos[key]?.status) === was) setReads((n) => n + 1);
      return;
    }
    setSaid({ text: why, failed: true });
    // The commit box will not come: a Commit… ask goes (re-review RR1).
    if (useHive.getState().gitCommitPending !== null) useHive.getState().gitCommitTaken();
  }, [root, worktree, key, readGit, setSaid]);

  // An ask reaching a pane with no repository read (its last read failed) reads again now, so it
  // is taken or dropped at once, not at the window's next focus (third round T1).
  useEffect(() => {
    if (!commitAsked || status) return;
    const soon = setTimeout(() => void read(), 0);
    return () => clearTimeout(soon);
  }, [commitAsked, status, read]);

  // Read as it shows, and when the window gains the focus. Another project's folder is a pane of
  // its own (the chat keys it by the folder); what the store read of it shows at once.
  useEffect(() => {
    const load = () => void read();
    load();
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
  }, [read]);

  /** Runs what the user clicked, says what git said, and reads the repository again. */
  const act = async (what: GitAct, doing: string): Promise<boolean> => {
    setBusy(doing);
    setSaid(null);
    let ok = true;
    try {
      // A worktree is removed, and the gone ones cleared, from the project's own.
      const own = what.kind === "removeWorktree" || what.kind === "pruneWorktrees";
      const text = await ipc().gitAct(root, what, own ? null : worktree);
      if (text.trim()) setSaid({ text: text.trim(), failed: false });
    } catch (e) {
      ok = false;
      setSaid({ text: errorText(e), failed: true });
    }
    setBusy(null);
    if (ok && what.kind === "removeWorktree" && what.path === worktree) onWorktree(null);
    else await read();
    return ok;
  };

  const loading = status === undefined;
  const ahead = status?.ahead ?? 0;
  const behind = status?.behind ?? 0;
  const publish = status !== null && status !== undefined && status.upstream === null && status.branch !== null;

  return (
    <section className="side-pane git-room" aria-label="Git pane" style={{ "--preview-width": `${width / 10}%` } as CSSProperties}>
      <GitGrip width={width} onDrag={setDragged} />
      <aside className="git-pane" aria-label="Git">
        <header className="git-head">
          {status && worktree !== null ? (
            <span className="git-title">{status.branch ?? `detached at ${status.head ?? "?"}`}</span>
          ) : status ? (
            <>
              <span className="git-branch-wrap">
                <button type="button" className="git-branch" aria-haspopup="menu" aria-expanded={branchMenu} disabled={busy !== null} onClick={() => setBranchMenu(!branchMenu)}>
                  {status.branch ?? `detached at ${status.head ?? "?"}`}
                </button>
                {branchMenu && (
                  <BranchMenu
                    root={root}
                    current={status.branch}
                    onPick={async (b) => {
                      setBranchMenu(false);
                      await act({ kind: "switch", branch: b }, `Switching to ${b}…`);
                    }}
                    onMake={async (name) => {
                      setBranchMenu(false);
                      await act({ kind: "createBranch", name }, `Making ${name}…`);
                    }}
                    onClose={() => setBranchMenu(false)}
                  />
                )}
              </span>
              <span className="git-sync" role="group" aria-label="Sync with origin">
                <Tip text="Fetch from origin: how far ahead and behind it you are">
                  <button type="button" aria-label="Fetch from origin" disabled={busy !== null} onClick={() => void act({ kind: "fetch" }, "Fetching…")}>
                    ↻
                  </button>
                </Tip>
                <Tip text="Pull origin's commits; only a fast-forward, never a merge">
                  <button type="button" disabled={busy !== null || status.upstream === null} onClick={() => void act({ kind: "pull" }, "Pulling…")}>
                    ↓ Pull{behind > 0 ? ` ${behind}` : ""}
                  </button>
                </Tip>
                <Tip text={publish ? "Make this branch on origin and push it" : "Push your commits to origin"}>
                  <button type="button" className={ahead > 0 || publish ? "due" : ""} disabled={busy !== null || status.branch === null} onClick={() => void act({ kind: "push" }, "Pushing…")}>
                    {publish ? "↑ Publish branch" : `↑ Push${ahead > 0 ? ` ${ahead}` : ""}`}
                  </button>
                </Tip>
              </span>
              <span className="git-fetched">{status.fetchedMs !== null ? `fetched ${ago(status.fetchedMs, now)}` : "never fetched"}</span>
            </>
          ) : (
            <span className="git-title">Git</span>
          )}
          {status !== null && (
            <WorktreesMenu
              root={root}
              shown={worktree}
              busy={busy !== null}
              onShow={(path) => {
                setSaid(null);
                onWorktree(path);
              }}
              onAct={act}
            />
          )}
          <span className="git-head-end">
            <Tip text="Read the repository again">
              <button type="button" className="git-icon" aria-label="Read the repository again" disabled={busy !== null} onClick={() => void read()}>
                ⟳
              </button>
            </Tip>
            <Tip text="Close git; the header's Git button opens it again">
              <button type="button" className="git-icon" aria-label="Close git" onClick={() => setGitOpen(false)}>
                ×
              </button>
            </Tip>
          </span>
        </header>
        {worktree !== null && (
          <p className="git-tree-note">
            <span>
              Showing the worktree at <span className="git-path">{worktree}</span>. The chat and the terminal stay in the project's folder.
            </span>
            <button
              type="button"
              className="button"
              disabled={busy !== null}
              onClick={() => {
                setSaid(null);
                onWorktree(null);
              }}
            >
              Back to the project
            </button>
          </p>
        )}
        {(busy || said) && (
          <p className={`git-said${said?.failed ? " failed" : ""}`} role={said?.failed ? "alert" : "status"}>
            {busy ?? said?.text}
          </p>
        )}
        {loading ? (
          <p className="git-empty">Reading the repository…</p>
        ) : status === null ? (
          <p className="git-empty">This project's folder is not in a git repository.</p>
        ) : shown.kind === "diff" || shown.kind === "commitDiff" ? (
          <DiffView
            root={root}
            worktree={worktree}
            shown={shown}
            busy={busy !== null}
            onBack={() => setShown({ kind: shown.kind === "diff" ? "changes" : "history" })}
            onStage={async (file, staged) => {
              const paths = staged ? bothPaths(file) : [file.path];
              if (await act(staged ? { kind: "unstage", paths } : { kind: "stage", paths }, staged ? "Unstaging…" : "Staging…")) setShown({ kind: "changes" });
            }}
          />
        ) : (
          <>
            <div className="git-tabs" role="tablist" aria-label="Git">
              <button type="button" role="tab" aria-selected={shown.kind === "changes"} onClick={() => setShown({ kind: "changes" })}>
                Changes {status.staged.length + status.changed.length + status.conflicted.length}
              </button>
              <button type="button" role="tab" aria-selected={shown.kind === "history"} onClick={() => setShown({ kind: "history" })}>
                History
              </button>
              {worktree === null && (
                <button type="button" role="tab" aria-selected={shown.kind === "tags"} onClick={() => setShown({ kind: "tags" })}>
                  Tags
                </button>
              )}
            </div>
            {shown.kind === "changes" ? (
              <Changes
                status={status}
                busy={busy !== null}
                message={message}
                setMessage={setMessage}
                onOpen={(file, staged) => setShown({ kind: "diff", file, staged })}
                onAct={act}
              />
            ) : shown.kind === "tags" ? (
              <Tags root={root} head={status.head} busy={busy !== null} onAct={act} paneReads={`${reads} ${logKey(status)}`} />
            ) : (
              <History root={root} worktree={worktree} reads={`${reads} ${logKey(status)}`} onOpen={(sha, file) => setShown({ kind: "commitDiff", sha, file })} />
            )}
          </>
        )}
      </aside>
    </section>
  );
}

/** The collapsed pane: a strip that still says the branch and how much changed (item 255). */
/**
 * The repository in a few words, for the strip and the collapsed dock: read as it shows and when
 * the window gains the focus (decided 2026-11-11); none for a folder in no repository.
 */
function useGitSummary(root: string): { status: GitStatus | null; count: number; where: string } {
  // The store's one read, which the pane and the Git button's menu share (7b.36); a read that fails
  // leaves the strip as it was.
  const status = useHive((s) => s.gitRepos[root]?.status ?? null);
  const readGit = useHive((s) => s.readGit);
  useEffect(() => {
    const read = () => void readGit(root);
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [root, readGit]);
  const count = status ? status.staged.length + status.changed.length + status.conflicted.length : 0;
  const where = status ? `${status.branch ?? "detached"}${status.ahead ? ` ↑${status.ahead}` : ""}${status.behind ? ` ↓${status.behind}` : ""}` : "";
  return { status, count, where };
}

/**
 * The git pane's word in the collapsed dock's bar (the user's ask, 2026-11-11), so the pane is
 * known to be there: its branch, ahead and behind, and how much changed. A click opens the pane
 * beside the chat (since 7b.28, item 265).
 */
export function GitSummary({ root }: { root: string }) {
  const setGitOpen = useHive((s) => s.setGitOpen);
  const { status, count, where } = useGitSummary(root);
  if (!status) return null;
  return (
    <button
      type="button"
      className="git-summary"
      aria-label={`Open git: ${where}, ${count} ${count === 1 ? "change" : "changes"}`}
      onClick={(e) => {
        e.stopPropagation();
        setGitOpen(true);
      }}
    >
      <span className="git-summary-name">Git</span>
      <span>{where}</span>
      <span className={count > 0 ? "git-summary-count" : "git-summary-clean"}>{count > 0 ? `${count} ${count === 1 ? "change" : "changes"}` : "clean"}</span>
    </button>
  );
}

function BranchMenu({
  root,
  current,
  onPick,
  onMake,
  onClose,
}: {
  root: string;
  current: string | null;
  onPick: (branch: string) => void;
  onMake: (name: string) => void;
  onClose: () => void;
}) {
  const [branches, setBranches] = useState<GitBranch[] | null>(null);
  const [name, setName] = useState("");
  useEffect(() => {
    ipc()
      .gitBranches(root)
      .then(setBranches, () => setBranches([]));
  }, [root]);
  return (
    <div className="git-branch-menu" role="menu" aria-label="Branches" onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), onClose())}>
      {(branches ?? []).map((b) => (
        <button key={b.name} type="button" role="menuitemradio" aria-checked={b.name === current} disabled={b.name === current || b.worktree !== null} title={b.worktree ?? undefined} onClick={() => onPick(b.name)}>
          {b.name}
          {b.worktree !== null && <span className="git-note"> · open in another worktree</span>}
        </button>
      ))}
      <form
        className="git-new-branch"
        onSubmit={(e) => {
          e.preventDefault();
          if (name.trim()) onMake(name.trim());
        }}
      >
        <input aria-label="New branch name" placeholder="New branch" value={name} onChange={(e) => setName(e.target.value)} />
        <button type="submit" className="button" disabled={!name.trim()}>
          Make
        </button>
      </form>
    </div>
  );
}

/** A worktree's name for the menu: its branch, or the commit a detached one is at. */
function treeName(tree: GitWorktree): string {
  return tree.branch ?? `detached at ${tree.head ?? "?"}`;
}

function treeState(tree: GitWorktree): string {
  if (tree.missing) return "folder gone";
  if (tree.changes === null) return "not readable";
  return tree.changes === 0 ? "clean" : `${tree.changes} changed`;
}

/**
 * The repository's worktrees (7b.50): pick one to have the pane show it, remove a clean one after
 * a confirmation that lists what git deletes with it, and clear those whose folder is gone. Read
 * each time it opens, since a session makes and removes them too.
 */
function WorktreesMenu({ root, shown, busy, onShow, onAct }: { root: string; shown: string | null; busy: boolean; onShow: (path: string | null) => void; onAct: (act: GitAct, doing: string) => Promise<boolean> }) {
  const [open, setOpen] = useState(false);
  const [trees, setTrees] = useState<GitWorktree[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [removing, setRemoving] = useState<GitWorktree | null>(null);
  const box = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = (refocus: boolean) => {
    setOpen(false);
    setRemoving(null);
    if (refocus) button.current?.focus();
  };
  // Esc goes back from the confirmation to the list, then closes the menu.
  useQuickMenu(open, box, close, () => {
    if (removing === null) return false;
    setRemoving(null);
    button.current?.focus();
    return true;
  });
  useEffect(() => {
    if (!open) return;
    let current = true;
    ipc()
      .gitWorktrees(root)
      .then(
        (t) => current && (setTrees(t), setProblem(null)),
        (e: unknown) => current && setProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [open, root]);
  const gone = trees?.filter((t) => t.missing && !t.locked).length ?? 0;
  return (
    <span ref={box}>
      <Tip text="The repository's worktrees: see, commit in or remove another one">
        <button ref={button} type="button" className="git-branch" aria-haspopup="menu" aria-expanded={open} disabled={busy} onClick={() => (open ? close(false) : setOpen(true))}>
          Worktrees
        </button>
      </Tip>
      {open && removing ? (
        <RemoveWorktree
          root={root}
          tree={removing}
          onKeep={() => {
            setRemoving(null);
            button.current?.focus();
          }}
          onRemove={(ignored) => {
            close(false);
            void onAct({ kind: "removeWorktree", path: removing.path, ignored }, `Removing ${treeName(removing)}…`);
          }}
        />
      ) : (
        open && (
          <div className="git-branch-menu git-trees" role="group" aria-label="Worktrees">
            {problem ? (
              <p className="git-empty" role="alert">{problem}</p>
            ) : !trees ? (
              <p className="git-empty">Reading the worktrees…</p>
            ) : (
              <ul>
                {trees.map((t) => {
                  const on = t.here ? shown === null : t.path === shown;
                  return (
                    <li key={t.path}>
                      <button
                        type="button"
                        className="git-tree"
                        aria-current={on}
                        disabled={on || t.missing || t.changes === null}
                        onClick={() => {
                          close(false);
                          onShow(t.here ? null : t.path);
                        }}
                      >
                        <span className="git-tree-name">
                          {treeName(t)}
                          <span className="git-note">
                            {t.here ? " · this project" : ""}
                            {t.locked ? " · locked" : ""}
                          </span>
                        </span>
                        <span className={t.changes ? "git-tree-changed" : "git-note"}>{treeState(t)}</span>
                        <span className="git-tree-path" title={t.path}>
                          {t.path}
                        </span>
                      </button>
                      {!t.main && !t.here && !t.missing && !t.locked && (
                        <button type="button" className="button" aria-label={`Remove the worktree ${treeName(t)}`} onClick={() => setRemoving(t)}>
                          Remove…
                        </button>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
            {gone > 0 && (
              <button
                type="button"
                className="git-tree-clear"
                onClick={() => {
                  close(false);
                  void onAct({ kind: "pruneWorktrees" }, "Clearing…");
                }}
              >
                Clear {gone} whose folder is gone
              </button>
            )}
          </div>
        )
      )}
    </span>
  );
}

/** Asks before a worktree is removed, naming what git deletes without a word; or says why it may not go. */
function RemoveWorktree({ root, tree, onKeep, onRemove }: { root: string; tree: GitWorktree; onKeep: () => void; onRemove: (ignored: string[]) => void }) {
  const [removal, setRemoval] = useState<GitRemoval | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    ipc()
      .gitRemoval(root, tree.path)
      .then(
        (r) => current && setRemoval(r),
        (e: unknown) => current && setProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [root, tree.path]);
  return (
    <div className="git-branch-menu git-trees git-tree-remove" role="alertdialog" aria-label="Remove a worktree">
      <p>
        Remove the worktree at <span className="git-path">{tree.path}</span>?
      </p>
      {problem ? (
        <p role="alert" className="git-tree-warn">
          {problem}
        </p>
      ) : !removal ? (
        <p className="git-note">Looking at what is in it…</p>
      ) : (
        <>
          <p className="git-note">The folder is deleted for good, not to the Recycle Bin.{tree.branch ? ` The branch ${tree.branch} is kept.` : ""}</p>
          {removal.running !== 0 && (
            <p className="git-tree-warn">
              {removal.running === null
                ? "Hive can't tell whether a session is running in this folder."
                : `${removal.running} ${removal.running === 1 ? "session is" : "sessions are"} running in this folder.`}
            </p>
          )}
          {removal.ignored.length > 0 && (
            <>
              <p>These ignored files are deleted with it:</p>
              <ul className="git-tree-ignored" aria-label="Ignored files deleted with it">
                {removal.ignored.map((path) => (
                  <li key={path}>{path}</li>
                ))}
              </ul>
            </>
          )}
        </>
      )}
      <div className="git-tree-buttons">
        <button type="button" className="button" autoFocus onClick={onKeep}>
          {problem ? "Back" : "Keep it"}
        </button>
        {!problem && (
          <button type="button" className="button danger" disabled={!removal} onClick={() => removal && onRemove(removal.ignored)}>
            Remove
          </button>
        )}
      </div>
    </div>
  );
}

function FileRow({ file, staged, busy, onOpen, onAct }: { file: GitFile; staged: boolean; busy: boolean; onOpen: () => void; onAct: (() => void) | null }) {
  const name = file.path.slice(file.path.lastIndexOf("/") + 1);
  return (
    <div
      className={`git-file kind-${file.kind === "?" ? "new" : file.kind}`}
      onContextMenu={(e) =>
        // Its own menu (7b.45, t550): stage or unstage it, and see its diff.
        openRowMenu(e, "File", [...(onAct && !busy ? [{ label: staged ? "Unstage" : "Stage", act: onAct }] : []), { label: "Show diff", act: onOpen }])
      }
    >
      <button type="button" className="git-file-open" onClick={onOpen} aria-label={`${file.path}: see its diff`}>
        <span className="git-kind">{kindLabel(file.kind)}</span>
        <PathText path={file.path} />
        <Counts file={file} />
      </button>
      {onAct && (
        <button type="button" className="git-stage" aria-label={`${staged ? "Unstage" : "Stage"} ${name}`} disabled={busy} onClick={onAct}>
          {staged ? "−" : "+"}
        </button>
      )}
    </div>
  );
}

function Changes({
  status,
  busy,
  message,
  setMessage,
  onOpen,
  onAct,
}: {
  status: GitStatus;
  busy: boolean;
  message: string;
  setMessage: (m: string) => void;
  onOpen: (file: GitFile, staged: boolean) => void;
  onAct: (act: GitAct, doing: string) => Promise<boolean>;
}) {
  const nothing = status.staged.length + status.changed.length + status.conflicted.length === 0;
  const staged = status.staged.length;
  return (
    <>
      <div className="git-list">
        {nothing && <p className="git-empty">Nothing to commit: the working tree matches the last commit.</p>}
        {status.conflicted.length > 0 && (
          <section aria-label="Conflicts">
            <h3 className="git-section">Conflicts · {status.conflicted.length}</h3>
            {status.conflicted.map((f) => (
              <FileRow key={`u${f.path}`} file={f} staged={false} busy={busy} onOpen={() => onOpen(f, false)} onAct={null} />
            ))}
          </section>
        )}
        {staged > 0 && (
          <section aria-label="Staged">
            <h3 className="git-section">
              Staged · {staged}
              <button type="button" disabled={busy} onClick={() => void onAct({ kind: "unstageAll" }, "Unstaging…")}>
                Unstage all
              </button>
            </h3>
            {status.staged.map((f) => (
              <FileRow key={`s${f.path}`} file={f} staged busy={busy} onOpen={() => onOpen(f, true)} onAct={() => void onAct({ kind: "unstage", paths: bothPaths(f) }, "Unstaging…")} />
            ))}
          </section>
        )}
        {status.changed.length > 0 && (
          <section aria-label="Changes">
            <h3 className="git-section">
              Changes · {status.changed.length}
              <button type="button" disabled={busy} onClick={() => void onAct({ kind: "stageAll" }, "Staging…")}>
                Stage all
              </button>
            </h3>
            {status.changed.map((f) => (
              <FileRow key={`c${f.path}`} file={f} staged={false} busy={busy} onOpen={() => onOpen(f, false)} onAct={() => void onAct({ kind: "stage", paths: [f.path] }, "Staging…")} />
            ))}
          </section>
        )}
      </div>
      <form
        className="git-commit"
        onSubmit={async (e) => {
          e.preventDefault();
          if (await onAct({ kind: "commit", message }, "Committing…")) setMessage("");
        }}
      >
        <label>
          <span>Commit message</span>
          <textarea rows={3} value={message} onChange={(e) => setMessage(e.target.value)} />
        </label>
        <div className="git-commit-row">
          <span className="git-note">{staged === 0 ? "Stage a file to commit it." : `Commits the ${staged} staged ${staged === 1 ? "file" : "files"}. Hooks run as from your terminal.`}</span>
          <button type="submit" className="button accent" disabled={busy || staged === 0 || !message.trim()}>
            Commit
          </button>
        </div>
      </form>
    </>
  );
}

/**
 * What a read moving changes the log the History tab shows: the branch and the head (a switch, a
 * pull, a commit; 7b.36 re-review RR1), and the counts against the upstream and the upstream
 * itself, which move the log's `origin/...` labels (a fetch, a push; its third round).
 */
function logKey(status: GitStatus | null | undefined): string {
  return JSON.stringify([status?.branch, status?.head, status?.ahead, status?.behind, status?.upstream]);
}

/**
 * The history, read again at each of the pane's own reads of the repository, and at any read that
 * moves what `logKey` holds (`reads` holds both): a branch switch, a pull or a commit changes it
 * (review finding 7), the Git button's menu's acts included (7b.36 re-review RR1).
 */
function History({ root, worktree, reads, onOpen }: { root: string; worktree: string | null; reads: string; onOpen: (sha: string, file: GitFile) => void }) {
  const [log, setLog] = useState<GitCommit[] | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [detail, setDetail] = useState<GitCommitDetail | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // A commit's own read keeps its failure apart from the log's, so it never hides the list (7b.40).
  const [detailProblem, setDetailProblem] = useState<string | null>(null);
  // A read overtaken by a newer one is dropped, so an older log never lands last (re-review RR4);
  // one that succeeds clears a failed one's alert (RR5).
  useEffect(() => {
    let current = true;
    ipc()
      .gitLog(root, worktree)
      .then(
        (l) => {
          if (!current) return;
          setLog(l);
          setProblem(null);
          // The commit open stays open while the log still has it; else the newest opens.
          setPicked((p) => (p !== null && l.some((c) => c.sha === p) ? p : (l[0]?.sha ?? null)));
        },
        (e: unknown) => current && setProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [root, worktree, reads]);
  // Another commit picked shows none of the last one's failure (7b.40 review finding 8).
  const [shownFor, setShownFor] = useState(picked);
  if (shownFor !== picked) {
    setShownFor(picked);
    setDetailProblem(null);
  }
  // Read again at the pane's reads too, so a refresh retries a commit whose read failed.
  useEffect(() => {
    if (!picked) return;
    let current = true;
    ipc()
      .gitCommitDetail(root, picked, worktree)
      .then(
        (d) => {
          if (!current) return;
          setDetail(d);
          setDetailProblem(null);
        },
        (e: unknown) => current && setDetailProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [root, worktree, picked, reads]);
  if (problem) return <p className="git-empty" role="alert">{problem}</p>;
  if (!log) return <p className="git-empty">Reading the history…</p>;
  if (log.length === 0) return <p className="git-empty">No commits yet.</p>;
  return (
    <div className="git-history">
      <ul className="git-log" aria-label="Commits">
        {log.map((c) => (
          <li key={c.sha}>
            <button type="button" aria-current={c.sha === picked} onClick={() => setPicked(c.sha)}>
              <span className="git-sha">{c.short}</span>
              <span className="git-subject">{c.subject}</span>
            </button>
          </li>
        ))}
      </ul>
      {detailProblem ? (
        <p className="git-empty" role="alert">{detailProblem}</p>
      ) : detail && detail.commit.sha === picked && (
        <div className="git-commit-detail">
          <p className="git-commit-title">{detail.commit.subject}</p>
          <p className="git-note">
            {detail.commit.author} · {new Date(detail.commit.timeMs).toLocaleString()} · {detail.commit.short}
          </p>
          {detail.message.split("\n").slice(1).join("\n").trim() && <p className="git-body">{detail.message.split("\n").slice(1).join("\n").trim()}</p>}
          <p className="git-note">
            {detail.files.length} {detail.files.length === 1 ? "file" : "files"}
          </p>
          {detail.files.map((f) => (
            <FileRow key={f.path} file={f} staged={false} busy={false} onOpen={() => onOpen(detail.commit.sha, f)} onAct={null} />
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * The Tags tab (decided with the user 2026-11-11): the tags, newest first, each with its own Push
 * (that one tag to origin; Push in the header sends no tags), and a form tagging the commit checked
 * out, annotated with a message or lightweight. Whether origin has a tag is not known without asking
 * it, so every tag offers Push; git says when there was nothing to send.
 *
 * The tags are read again at the pane's own reads and any read that moves what `logKey` holds
 * (`paneReads`, as History's), and after a tag is made here: the pane's refresh left the list as it
 * was (the user's report, 2026-11-26).
 */
function Tags({ root, head, busy, onAct, paneReads }: { root: string; head: string | null; busy: boolean; onAct: (act: GitAct, doing: string) => Promise<boolean>; paneReads: string }) {
  const [tags, setTags] = useState<GitTag[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [annotated, setAnnotated] = useState(true);
  const [message, setMessage] = useState("");
  const [reads, setReads] = useState(0);
  useEffect(() => {
    let current = true;
    ipc()
      .gitTags(root)
      .then(
        (t) => {
          if (!current) return;
          setTags(t);
          // A read that works clears the one before's failure (review finding 7).
          setProblem(null);
        },
        (e: unknown) => current && setProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [root, reads, paneReads]);
  const ready = name.trim() !== "" && (!annotated || message.trim() !== "") && head !== null;
  return (
    <div className="git-tags">
      <form
        className="git-tag-form"
        aria-label="New tag"
        onSubmit={async (e) => {
          e.preventDefault();
          const tag = name.trim();
          if (await onAct({ kind: "tag", name: tag, message: annotated ? message : null }, `Tagging ${head} as ${tag}…`)) {
            setName("");
            setMessage("");
          }
          setReads((n) => n + 1);
        }}
      >
        <div className="git-tag-row">
          <input aria-label="Tag name" placeholder="v1.2.3" value={name} onChange={(e) => setName(e.target.value)} />
          <label className="git-check">
            <input type="checkbox" checked={annotated} onChange={(e) => setAnnotated(e.target.checked)} />
            Annotated
          </label>
          <button type="submit" className="button accent" disabled={busy || !ready}>
            Tag {head ?? "HEAD"}
          </button>
        </div>
        {annotated && (
          <label className="git-tag-message">
            <span>Tag message</span>
            <textarea rows={3} value={message} onChange={(e) => setMessage(e.target.value)} />
          </label>
        )}
        {head === null && <span className="git-note">Make a first commit to tag it.</span>}
      </form>
      {problem ? (
        <p className="git-empty" role="alert">{problem}</p>
      ) : !tags ? (
        <p className="git-empty">Reading the tags…</p>
      ) : tags.length === 0 ? (
        <p className="git-empty">No tags yet.</p>
      ) : (
        <ul className="git-tag-list" aria-label="Tags">
          {tags.map((t) => (
            <li key={t.name}>
              <span className="git-tag-name">{t.name}</span>
              <span className="git-sha">{t.commit}</span>
              <span className="git-subject" title={t.subject}>
                {t.annotated ? t.subject : `${t.subject} · lightweight`}
              </span>
              <button type="button" className="button" aria-label={`Push tag ${t.name}`} disabled={busy} onClick={() => void onAct({ kind: "pushTag", name: t.name }, `Pushing ${t.name}…`)}>
                Push
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/**
 * A staged file's paths in the index: a rename's old one too, since taking only the new one out
 * leaves the old one's deletion staged, for the next commit to record (7b.42). A copy has an old
 * path too, the file it was copied from, which is its own entry and stays as it is.
 */
function bothPaths(file: GitFile): string[] {
  const from = renamedFrom(file);
  return from ? [from, file.path] : [file.path];
}

/** A renamed file's old path; none for a copy, whose source is another file. */
function renamedFrom(file: GitFile): string | null {
  return file.kind === "R" ? file.oldPath : null;
}

function DiffView({
  root,
  worktree,
  shown,
  busy,
  onBack,
  onStage,
}: {
  root: string;
  worktree: string | null;
  shown: Extract<Shown, { kind: "diff" } | { kind: "commitDiff" }>;
  busy: boolean;
  onBack: () => void;
  onStage: (file: GitFile, staged: boolean) => void;
}) {
  const [diff, setDiff] = useState<GitDiff | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const file = shown.file;
  useEffect(() => {
    let current = true;
    const asked =
      shown.kind === "diff"
        ? ipc().gitDiff(root, file.path, shown.staged, file.kind === "?", shown.staged ? renamedFrom(file) : null, worktree)
        : ipc().gitCommitDiff(root, shown.sha, file.path, worktree);
    asked.then(
      (d) => current && setDiff(d),
      (e: unknown) => current && setProblem(errorText(e)),
    );
    return () => {
      current = false;
    };
  }, [root, worktree, shown, file]);
  return (
    <div className="git-diff-view">
      <header className="git-diff-head">
        <button type="button" className="git-icon" aria-label={shown.kind === "diff" ? "Back to the changes" : "Back to the history"} onClick={onBack}>
          ‹
        </button>
        <span className="git-kind">{kindLabel(file.kind)}</span>
        <PathText path={file.path} />
        <Counts file={file} />
        {shown.kind === "diff" && file.kind !== "U" && (
          <button type="button" className="button" disabled={busy} onClick={() => onStage(file, shown.staged)}>
            {shown.staged ? "Unstage file" : "Stage file"}
          </button>
        )}
      </header>
      {problem ? (
        <p className="git-empty" role="alert">{problem}</p>
      ) : !diff ? (
        <p className="git-empty">Reading the diff…</p>
      ) : diff.binary ? (
        <p className="git-empty">A binary file: no lines to show.</p>
      ) : (
        <div className="git-diff" role="table" aria-label={`Diff of ${file.path}`}>
          {diff.lines.map((l, i) =>
            l.kind === "hunk" ? (
              <div key={i} className="git-hunk" role="row">
                {l.text}
              </div>
            ) : (
              <div key={i} className={`git-line ${l.kind}`} role="row">
                <span className="git-no">{l.kind === "add" ? l.new : l.old}</span>
                <span className="git-mark">{l.kind === "add" ? "+" : l.kind === "del" ? "−" : " "}</span>
                <span className="git-text">{l.text}</span>
              </div>
            ),
          )}
          {diff.cut && <p className="git-note">The diff is longer than the pane shows; the rest is cut.</p>}
        </div>
      )}
    </div>
  );
}
