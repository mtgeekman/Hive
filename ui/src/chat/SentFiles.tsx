// Files a session sent the user through Claude Code's SendUserFile (7b.52, the user's request of
// 2026-12-27). Core looks at each path when the card is drawn (`sent_files`): a picture shows in
// the chat, a page opens in the preview pane, text opens in Hive's own viewer, and anything else
// only shows in its folder. Hive keeps no copy, so a file since deleted says so. Nothing but a
// picture opens before a click, and nothing is ever run.

import { useEffect, useState } from "react";
import { Tip } from "../chrome/Tip";
import type { SentFile, SentNow } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { useHive } from "../store";
import { sentThumbnail } from "./thumbnails";

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

/** A file's size as a person reads it: "900 bytes", "48 KB", "1.9 MB". */
export function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** A file core has not answered for yet: a picture by its name keeps a tile's room meanwhile. */
function guess(file: SentFile): SentNow {
  return { kind: /\.(png|jpe?g|gif|webp)$/i.test(file.path) ? "picture" : "other", size: file.size, modified: null, problem: null };
}

function ShowInFolder({ path }: { path: string }) {
  const show = () => {
    ipc()
      .revealSent(path)
      .catch((e: unknown) => useHive.setState({ error: errorText(e) }));
  };
  return (
    <button type="button" className="panel-more" aria-label={`Show ${fileName(path)} in its folder`} onClick={show}>
      Show in folder
    </button>
  );
}

function Name({ path }: { path: string }) {
  return (
    <Tip text={path}>
      <span className="sent-name">{fileName(path)}</span>
    </Tip>
  );
}

function Picture({ path, now, ready }: { path: string; now: SentNow; ready: boolean }) {
  const openImage = useHive((s) => s.openImage);
  const [made, setMade] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const { modified } = now;
  useEffect(() => {
    if (!ready) return;
    let current = true;
    sentThumbnail(path, modified).then(
      (src) => {
        if (current) setMade(src);
      },
      (e: unknown) => {
        if (current) setProblem(errorText(e));
      },
    );
    return () => {
      current = false;
    };
  }, [path, modified, ready]);
  const name = fileName(path);
  return (
    <div className="sent-tile">
      <button type="button" className="sent-picture" aria-label={`Open ${name}`} title={problem ?? undefined} onClick={() => openImage({ sent: path, as: "picture", label: name })}>
        {made ? <img src={made} alt={name} /> : <span className="thumb-note">{problem ? "Picture could not be shown" : "Picture…"}</span>}
      </button>
      <div className="sent-line">
        <Name path={path} />
        <span className="tool-meta">{now.size !== null && sizeText(now.size)}</span>
        <ShowInFolder path={path} />
      </div>
    </div>
  );
}

function Line({ path, now, ready }: { path: string; now: SentNow; ready: boolean }) {
  const openImage = useHive((s) => s.openImage);
  const openInPreview = useHive((s) => s.openInPreview);
  // No preview pane here (the Focus view, or the preview switched off): only its folder.
  const pane = useHive((s) => now.kind === "page" && s.canPreview(path));
  const name = fileName(path);
  const open = now.kind === "text" ? () => openImage({ sent: path, as: "text", label: name }) : pane ? () => openInPreview(path) : null;
  return (
    <div className="sent-line">
      <Name path={path} />
      <span className="tool-meta">{now.problem ?? (now.size !== null && sizeText(now.size))}</span>
      {ready && now.problem === null && (
        <>
          {open && (
            <button type="button" className="panel-more" aria-label={`Open ${name}`} onClick={open}>
              Open
            </button>
          )}
          <ShowInFolder path={path} />
        </>
      )}
    </div>
  );
}

export function SentFiles({ files }: { files: SentFile[] }) {
  const [looked, setLooked] = useState<SentNow[] | null>(null);
  // By its paths, not the list: a row read again hands over a new list of the same files.
  const asked = files.map((f) => f.path).join("\n");
  useEffect(() => {
    let current = true;
    const paths = asked.split("\n");
    ipc()
      .sentFiles(paths)
      .then(
        (now) => {
          if (current) setLooked(now);
        },
        (e: unknown) => {
          if (current) setLooked(paths.map(() => ({ kind: "other", size: null, modified: null, problem: errorText(e) })));
        },
      );
    return () => {
      current = false;
    };
  }, [asked]);
  const shown = files.map((file, i) => ({ path: file.path, now: looked?.[i] ?? guess(file), key: `${i}:${file.path}` }));
  const pictures = shown.filter((f) => f.now.kind === "picture");
  const rest = shown.filter((f) => f.now.kind !== "picture");
  const ready = looked !== null;
  return (
    <>
      {pictures.length > 0 && (
        <div className="sent-pictures">
          {pictures.map((f) => (
            <Picture key={f.key} path={f.path} now={f.now} ready={ready} />
          ))}
        </div>
      )}
      {rest.map((f) => (
        <Line key={f.key} path={f.path} now={f.now} ready={ready} />
      ))}
    </>
  );
}
