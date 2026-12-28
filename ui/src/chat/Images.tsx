// Images in the conversation (Phase 7b.3): a tool result's images and a prompt's attached images
// show as small thumbnails in their rows (see `thumbnails.ts` for how each is made and kept); a
// click opens one whole over the window. The whole image is read when it opens and let go when
// it closes; Esc closes it, after the close dialog and before anything else.

import { useEffect, useState } from "react";
import type { AttachmentRef, FileShown } from "../generated/core";
import { errorText, ipc } from "../ipc";
import { sourceKey, useHive, type ViewedImage } from "../store";
import { languageOfFile } from "./code";
import { CodeBlock, Markdown } from "./Markdown";
import { thumbnail } from "./thumbnails";

/** An image's name in its row: "Image 1 of 2 (png)". */
export function imageLabel(image: AttachmentRef, index: number, count: number): string {
  const type = image.mediaType?.replace("image/", "");
  return `Image ${index + 1} of ${count}${type ? ` (${type})` : ""}`;
}

/** One image, small; a click opens it whole. */
export function Thumbnail({ session, image, label }: { session: string; image: AttachmentRef; label: string }) {
  const openImage = useHive((s) => s.openImage);
  const [made, setMade] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    thumbnail(session, image).then(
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
  }, [session, image]);
  return (
    <button
      type="button"
      className="thumb"
      aria-label={`Open ${label.charAt(0).toLowerCase()}${label.slice(1)}`}
      title={problem ?? undefined}
      onClick={() => openImage({ session, image, label })}
    >
      {made ? <img src={made} alt={label} /> : <span className="thumb-note">{problem ? "Image could not be shown" : "Image…"}</span>}
    </button>
  );
}

/** A tool result's images, small, in a row. */
export function Thumbnails({ session, images }: { session: string; images: AttachmentRef[] }) {
  return (
    <div className="thumbs">
      {images.map((image, i) => (
        <Thumbnail key={sourceKey(session, image.source)} session={session} image={image} label={imageLabel(image, i, images.length)} />
      ))}
    </div>
  );
}

/** The image opened whole over the window, if one is. */
export function ImageViewer() {
  const viewed = useHive((s) => s.image);
  return viewed ? <Viewer key={"sent" in viewed ? viewed.sent : sourceKey(viewed.session, viewed.image.source)} viewed={viewed} /> : null;
}

type Whole = { src: string } | { file: FileShown };

async function wholeOf(viewed: ViewedImage): Promise<Whole> {
  if ("sent" in viewed) return viewed.as === "picture" ? { src: await ipc().sentPicture(viewed.sent) } : { file: await ipc().sentText(viewed.sent) };
  const payload = await ipc().payload(viewed.session, viewed.image.source);
  if (payload.kind !== "data") throw new Error("the transcript holds no image there");
  return { src: `data:${payload.mediaType ?? viewed.image.mediaType ?? "image/png"};base64,${payload.base64}` };
}

/** A sent text file: Markdown formatted, anything else as its text. */
function SentText({ path, file }: { path: string; file: FileShown }) {
  const language = languageOfFile(path);
  return (
    <div className="sent-text" tabIndex={0} role="region" aria-label="The file's text">
      {file.fullLen > new TextEncoder().encode(file.text).length && (
        <p className="sheet-note">Only the start of this file is shown, of {file.fullLen.toLocaleString()} bytes.</p>
      )}
      {language === "markdown" ? <Markdown text={file.text} frontMatter /> : <CodeBlock code={file.text} language={language} />}
    </div>
  );
}

/** One image whole: read when it opens, and let go when it closes. */
function Viewer({ viewed }: { viewed: ViewedImage }) {
  const close = useHive((s) => s.closeImage);
  const [whole, setWhole] = useState<Whole | { problem: string } | null>(null);
  const what = "sent" in viewed && viewed.as === "text" ? "file" : "image";
  useEffect(() => {
    let current = true;
    wholeOf(viewed).then(
      (read) => {
        if (current) setWhole(read);
      },
      (e: unknown) => {
        if (current) setWhole({ problem: errorText(e) });
      },
    );
    return () => {
      current = false;
    };
  }, [viewed]);
  return (
    <div className="image-backdrop" onClick={close}>
      <div className="image-viewer" role="dialog" aria-modal="true" aria-label={viewed.label} onClick={(e) => e.stopPropagation()}>
        <div className="image-head">
          <span className="image-label">{viewed.label}</span>
          <button type="button" className="button" autoFocus onClick={close}>
            Close <kbd>Esc</kbd>
          </button>
        </div>
        {whole === null ? (
          <p className="sheet-empty">Reading the {what}{"…"}</p>
        ) : "src" in whole ? (
          <img className="image-whole" src={whole.src} alt={viewed.label} />
        ) : "file" in whole ? (
          <SentText path={viewed.label} file={whole.file} />
        ) : (
          <p className="tool-error">Hive could not read the {what}: {whole.problem}</p>
        )}
      </div>
    </div>
  );
}
