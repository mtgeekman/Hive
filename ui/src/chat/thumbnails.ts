// Image thumbnails (Phase 7b.3): an image in a tool result or attached to a prompt shows small in
// its row. Each is read whole from the transcript once, when its row first shows, and shrunk by
// the browser's own decoder to fit a small box; only the small copy is kept, so a session of a
// hundred screenshots (137 in the user's largest, 2026-10-24) holds a few megabytes, not the
// images' tens.

import type { AttachmentRef } from "../generated/core";
import { ipc } from "../ipc";
import { sourceKey } from "../store";

/** The most thumbnails kept, the least recently asked for going first; each is a few kilobytes. */
export const THUMBS_KEPT = 300;
/** The box a thumbnail fits, in CSS pixels; drawn at the screen's pixel ratio. */
export const THUMB_BOX = { width: 120, height: 80 };
/** The same for a picture a session sent the user, which shows larger (`.sent-picture`). */
export const SENT_BOX = { width: 320, height: 200 };

/**
 * Shrinks an image (base64, as the transcript holds it) to fit `width` by `height` device pixels,
 * to a data URL. The browser decodes it; jsdom cannot, so the tests replace this.
 */
export type Shrink = (base64: string, mediaType: string, width: number, height: number) => Promise<string>;

let shrink: Shrink = shrinkInBrowser;
const kept = new Map<string, Promise<string>>();

/** Replaces how images are shrunk (tests). */
export function setShrink(next: Shrink) {
  shrink = next;
}

/** Forgets every thumbnail kept (tests). */
export function clearThumbnails() {
  kept.clear();
}

/** The thumbnail of `image` in session `session`: made once, then kept while it is asked for. */
export function thumbnail(session: string, image: AttachmentRef): Promise<string> {
  return keep(sourceKey(session, image.source), async () => {
    const payload = await ipc().payload(session, image.source);
    if (payload.kind !== "data") throw new Error("the transcript holds no image there");
    return fitted(payload.base64, payload.mediaType ?? image.mediaType ?? "image/png", THUMB_BOX);
  });
}

/** A picture a session sent (7b.52), small: read from its file, and again once that changed (`modified`). */
export function sentThumbnail(path: string, modified: number | null): Promise<string> {
  return keep(`sent|${path}|${modified}`, async () => {
    const [, type, base64] = /^data:([^;]+);base64,(.*)$/s.exec(await ipc().sentPicture(path)) ?? [];
    if (type === undefined || base64 === undefined) throw new Error("that file holds no picture");
    return fitted(base64, type, SENT_BOX);
  });
}

function fitted(base64: string, type: string, box: { width: number; height: number }): Promise<string> {
  const ratio = window.devicePixelRatio || 1;
  return shrink(base64, type, Math.round(box.width * ratio), Math.round(box.height * ratio));
}

function keep(key: string, make: () => Promise<string>): Promise<string> {
  const known = kept.get(key);
  if (known) {
    kept.delete(key);
    kept.set(key, known);
    return known;
  }
  const made = make();
  kept.set(key, made);
  // One that could not be made is asked for again next time, not remembered as failed.
  made.catch(() => {
    if (kept.get(key) === made) kept.delete(key);
  });
  while (kept.size > THUMBS_KEPT) kept.delete(kept.keys().next().value!);
  return made;
}

async function shrinkInBrowser(base64: string, mediaType: string, width: number, height: number): Promise<string> {
  const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
  const bitmap = await createImageBitmap(new Blob([bytes], { type: mediaType }));
  try {
    const scale = Math.min(1, width / bitmap.width, height / bitmap.height);
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(bitmap.width * scale));
    canvas.height = Math.max(1, Math.round(bitmap.height * scale));
    const context = canvas.getContext("2d");
    if (!context) throw new Error("this window cannot draw images");
    context.imageSmoothingQuality = "high";
    context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    return canvas.toDataURL("image/webp", 0.85);
  } finally {
    bitmap.close();
  }
}
