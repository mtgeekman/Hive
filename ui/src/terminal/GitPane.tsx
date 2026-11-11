// The git pane beside a project's terminal (Phase 7b.25, item 255, decided with the user
// 2026-11-11, mock-up of the same date): the repository holding the project's folder, read and
// changed through the user's own git (core's `git` module). The terminal stays on the left; the
// pane folds to a strip on the right that still says the branch and how much changed.
//
// It reads the repository when it shows (opened, or its project shown with it open), after each of
// its own acts, when Hive's window gains the focus, and on its refresh button (decided 2026-11-11).
// Fetch, Pull and Push reach origin only on the user's click (pillar 3 amendment 2026-11-11); the
// acts write the repository only on the user's click (pillar 1 amendment 2026-11-11). Pull is
// fast-forward only, Push makes a new branch's upstream on origin, Commit takes only what is staged.

import { type PointerEvent as ReactPointerEvent, useCallback, useEffect, useRef, useState } from "react";
import { useNow } from "../clock";
import { Tip } from "../chrome/Tip";
import type { GitAct, GitCommit, GitCommitDetail, GitDiff, GitFile, GitStatus, GitTag } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { GIT_WIDTH_DEFAULT, useHive } from "../store";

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

export function GitPane({ project, root }: { project: string; root: string }) {
  const width = useHive((s) => s.gitWidth);
  const setGitWidth = useHive((s) => s.setGitWidth);
  const setGitHidden = useHive((s) => s.setGitHidden);
  const now = useNow();
  const [status, setStatus] = useState<GitStatus | null | undefined>(undefined);
  const [shown, setShown] = useState<Shown>({ kind: "changes" });
  const [busy, setBusy] = useState<string | null>(null);
  const [said, setSaid] = useState<{ text: string; failed: boolean } | null>(null);
  const [message, setMessage] = useState("");
  const [branchMenu, setBranchMenu] = useState(false);
  // Each read of the repository, which the History tab reads its log again on (review finding 7).
  const [reads, setReads] = useState(0);

  const read = useCallback(async () => {
    try {
      setStatus(await ipc().gitStatus(root));
      setReads((n) => n + 1);
    } catch (e) {
      setSaid({ text: errorText(e), failed: true });
    }
  }, [root]);

  // Read as it shows, and when the window gains the focus. Another project's folder is a pane of
  // its own (the dock keys it by the folder), so nothing read here carries over.
  useEffect(() => {
    let current = true;
    const load = () => {
      ipc()
        .gitStatus(root)
        .then(
          (s) => {
            if (!current) return;
            setStatus(s);
            setReads((n) => n + 1);
          },
          (e: unknown) => current && setSaid({ text: errorText(e), failed: true }),
        );
    };
    load();
    window.addEventListener("focus", load);
    return () => {
      current = false;
      window.removeEventListener("focus", load);
    };
  }, [root]);

  /** Runs what the user clicked, says what git said, and reads the repository again. */
  const act = async (what: GitAct, doing: string): Promise<boolean> => {
    setBusy(doing);
    setSaid(null);
    let ok = true;
    try {
      const text = await ipc().gitAct(root, what);
      if (text.trim()) setSaid({ text: text.trim(), failed: false });
    } catch (e) {
      ok = false;
      setSaid({ text: errorText(e), failed: true });
    }
    setBusy(null);
    await read();
    return ok;
  };

  // The divider between the terminal and the pane.
  const drag = useRef<{ x: number; width: number; pointer: number } | null>(null);
  const onGripDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    drag.current = { x: e.clientX, width, pointer: e.pointerId };
  };
  const onGripMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (d?.pointer !== e.pointerId) return;
    if (e.buttons === 0) {
      drag.current = null;
      return;
    }
    setGitWidth(d.width + (d.x - e.clientX));
  };
  const onGripUp = () => {
    drag.current = null;
  };

  const loading = status === undefined;
  const ahead = status?.ahead ?? 0;
  const behind = status?.behind ?? 0;
  const publish = status !== null && status !== undefined && status.upstream === null && status.branch !== null;

  return (
    <>
      <div
        className="git-grip"
        role="separator"
        aria-orientation="vertical"
        aria-label="Git pane width"
        aria-valuenow={width}
        tabIndex={0}
        onPointerDown={onGripDown}
        onPointerMove={onGripMove}
        onPointerUp={onGripUp}
        onDoubleClick={() => setGitWidth(GIT_WIDTH_DEFAULT)}
        onKeyDown={(e) => {
          if (e.key === "ArrowLeft") setGitWidth(width + 20);
          else if (e.key === "ArrowRight") setGitWidth(width - 20);
        }}
      />
      <aside className="git-pane" aria-label="Git" style={{ width }}>
        <header className="git-head">
          {status ? (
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
          <span className="git-head-end">
            <Tip text="Read the repository again">
              <button type="button" className="git-icon" aria-label="Read the repository again" disabled={busy !== null} onClick={() => void read()}>
                ⟳
              </button>
            </Tip>
            <Tip text="Hide git; the terminal takes the dock">
              <button type="button" className="git-icon" aria-label="Hide git" onClick={() => setGitHidden(project, true)}>
                ›
              </button>
            </Tip>
          </span>
        </header>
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
            shown={shown}
            busy={busy !== null}
            onBack={() => setShown({ kind: shown.kind === "diff" ? "changes" : "history" })}
            onStage={async (file, staged) => {
              const paths = [file.path];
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
              <button type="button" role="tab" aria-selected={shown.kind === "tags"} onClick={() => setShown({ kind: "tags" })}>
                Tags
              </button>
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
              <Tags root={root} head={status.head} busy={busy !== null} onAct={act} />
            ) : (
              <History root={root} reads={reads} onOpen={(sha, file) => setShown({ kind: "commitDiff", sha, file })} />
            )}
          </>
        )}
      </aside>
    </>
  );
}

/** The collapsed pane: a strip that still says the branch and how much changed (item 255). */
/**
 * The repository in a few words, for the strip and the collapsed dock: read as it shows and when
 * the window gains the focus (decided 2026-11-11); none for a folder in no repository.
 */
function useGitSummary(root: string): { status: GitStatus | null; count: number; where: string } {
  const [status, setStatus] = useState<GitStatus | null>(null);
  useEffect(() => {
    let current = true;
    const read = () =>
      ipc()
        .gitStatus(root)
        .then((s) => current && setStatus(s), () => undefined);
    void read();
    window.addEventListener("focus", read);
    return () => {
      current = false;
      window.removeEventListener("focus", read);
    };
  }, [root]);
  const count = status ? status.staged.length + status.changed.length + status.conflicted.length : 0;
  const where = status ? `${status.branch ?? "detached"}${status.ahead ? ` ↑${status.ahead}` : ""}${status.behind ? ` ↓${status.behind}` : ""}` : "";
  return { status, count, where };
}

/**
 * The git pane's word in the collapsed dock's bar (the user's ask, 2026-11-11), so the pane is
 * known to be there: its branch, ahead and behind, and how much changed. A click opens the dock
 * with the pane shown.
 */
export function GitSummary({ project, root }: { project: string; root: string }) {
  const setGitHidden = useHive((s) => s.setGitHidden);
  const setDockOpen = useHive((s) => s.setDockOpen);
  const { status, count, where } = useGitSummary(root);
  if (!status) return null;
  return (
    <button
      type="button"
      className="git-summary"
      aria-label={`Open git: ${where}, ${count} ${count === 1 ? "change" : "changes"}`}
      onClick={(e) => {
        e.stopPropagation();
        setGitHidden(project, false);
        setDockOpen(true);
      }}
    >
      <span className="git-summary-name">Git</span>
      <span>{where}</span>
      <span className={count > 0 ? "git-summary-count" : "git-summary-clean"}>{count > 0 ? `${count} ${count === 1 ? "change" : "changes"}` : "clean"}</span>
    </button>
  );
}

export function GitStrip({ project, root }: { project: string; root: string }) {
  const setGitHidden = useHive((s) => s.setGitHidden);
  const { status, count, where } = useGitSummary(root);
  return (
    <div className="git-strip">
      <Tip text="Show git">
        <button type="button" className="git-strip-open" aria-label={`Show git${status ? `: ${where}, ${count} ${count === 1 ? "change" : "changes"}` : ""}`} onClick={() => setGitHidden(project, false)}>
          ‹{count > 0 && <span className="git-badge">{count}</span>}
        </button>
      </Tip>
      {status && <span className="git-strip-where">{where}</span>}
    </div>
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
  const [branches, setBranches] = useState<string[] | null>(null);
  const [name, setName] = useState("");
  useEffect(() => {
    ipc()
      .gitBranches(root)
      .then(setBranches, () => setBranches([]));
  }, [root]);
  return (
    <div className="git-branch-menu" role="menu" aria-label="Branches" onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), onClose())}>
      {(branches ?? []).map((b) => (
        <button key={b} type="button" role="menuitemradio" aria-checked={b === current} disabled={b === current} onClick={() => onPick(b)}>
          {b}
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

function FileRow({ file, staged, busy, onOpen, onAct }: { file: GitFile; staged: boolean; busy: boolean; onOpen: () => void; onAct: (() => void) | null }) {
  const name = file.path.slice(file.path.lastIndexOf("/") + 1);
  return (
    <div className={`git-file kind-${file.kind === "?" ? "new" : file.kind}`}>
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
              <FileRow key={`s${f.path}`} file={f} staged busy={busy} onOpen={() => onOpen(f, true)} onAct={() => void onAct({ kind: "unstage", paths: [f.path] }, "Unstaging…")} />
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

/** The history, read again at each read of the repository (`reads`): a branch switch, a pull or a commit changes it (review finding 7). */
function History({ root, reads, onOpen }: { root: string; reads: number; onOpen: (sha: string, file: GitFile) => void }) {
  const [log, setLog] = useState<GitCommit[] | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [detail, setDetail] = useState<GitCommitDetail | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // A read overtaken by a newer one is dropped, so an older log never lands last (re-review RR4);
  // one that succeeds clears a failed one's alert (RR5).
  useEffect(() => {
    let current = true;
    ipc()
      .gitLog(root)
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
  }, [root, reads]);
  useEffect(() => {
    if (!picked) return;
    let current = true;
    ipc()
      .gitCommitDetail(root, picked)
      .then(
        (d) => current && setDetail(d),
        (e: unknown) => current && setProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [root, picked]);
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
      {detail && detail.commit.sha === picked && (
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
 */
function Tags({ root, head, busy, onAct }: { root: string; head: string | null; busy: boolean; onAct: (act: GitAct, doing: string) => Promise<boolean> }) {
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
        (t) => current && setTags(t),
        (e: unknown) => current && setProblem(errorText(e)),
      );
    return () => {
      current = false;
    };
  }, [root, reads]);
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

function DiffView({
  root,
  shown,
  busy,
  onBack,
  onStage,
}: {
  root: string;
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
      shown.kind === "diff" ? ipc().gitDiff(root, file.path, shown.staged, file.kind === "?") : ipc().gitCommitDiff(root, shown.sha, file.path);
    asked.then(
      (d) => current && setDiff(d),
      (e: unknown) => current && setProblem(errorText(e)),
    );
    return () => {
      current = false;
    };
  }, [root, shown, file]);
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
