// What is attached to a message before the transcript has it: in the composer, and on a sent
// message until its row arrives. An image shows as itself, not as "image.png" (item 171), and text
// as a small card of its first lines (item 172). A PDF keeps its name.

import type { OutgoingAttachment } from "../generated/core";

/** An attachment ready to send, with what the composer shows for it. */
export type Attached = { name: string; attachment: OutgoingAttachment };

/** How much of a text its card shows; a stylesheet clips what does not fit. */
const CARD_LINES = 6;
const CARD_CHARS = 400;

/** The first lines of a text, for its card. */
export function firstLines(text: string): string {
  return text.split("\n", CARD_LINES).join("\n").slice(0, CARD_CHARS);
}

/** What a composer's message shows for one attachment; the caller adds a way to remove it. */
export function AttachedPreview({ attached }: { attached: Attached }) {
  const { name, attachment } = attached;
  if (attachment.kind === "image") {
    return <img className="attached-image" src={`data:${attachment.mediaType};base64,${attachment.data}`} alt={name} title={name} />;
  }
  if (attachment.kind === "text") {
    return (
      <span className="attached-text" title={name}>
        <span className="attached-lines mono" aria-hidden="true">
          {firstLines(attachment.text)}
        </span>
        <span className="attached-foot">
          <span className="attached-name">{name}</span>
          <span className="attached-size">{attachment.text.length.toLocaleString("en-US")} characters</span>
        </span>
      </span>
    );
  }
  return <>{name}</>;
}

/** The class an attachment's box takes: the plain chip for a name, a card for the others. */
export function attachedClass(attached: Attached): string {
  return attached.attachment.kind === "pdf" ? "attachment" : "attachment attached-card";
}

/** How much sent messages keep of what they attached, in characters, across every session. */
export const SENT_KEPT_CHARS = 20_000_000;

/** By the message's uuid, which its sent row carries: by its text, two sent with none shared one (item 225). */
type Sent = { session: string; uuid: string; attached: Attached[]; chars: number };

/** Oldest first. */
let sent: Sent[] = [];

function charsOf({ attachment }: Attached): number {
  if (attachment.kind === "text") return attachment.text.length;
  return attachment.data.length;
}

/**
 * Keeps what a message attached for its sent row. Core tells the row only how many, since its state
 * goes to the page on every change and must not carry the images; the transcript's row takes over.
 */
export function rememberSent(session: string, uuid: string, attached: Attached[]) {
  if (attached.length === 0) return;
  sent.push({ session, uuid, attached, chars: attached.reduce((all, one) => all + charsOf(one), 0) });
  let total = sent.reduce((all, one) => all + one.chars, 0);
  // The newest stays whatever its size: its row is about to show.
  while (total > SENT_KEPT_CHARS && sent.length > 1) total -= sent.shift()!.chars;
}

/** What a sent message attached, if this window kept it. */
export function sentAttached(session: string, uuid: string): Attached[] | null {
  return sent.find((m) => m.session === session && m.uuid === uuid)?.attached ?? null;
}

/** Forgets what sent rows keep, for a test's fresh start. */
export function forgetSent() {
  sent = [];
}
