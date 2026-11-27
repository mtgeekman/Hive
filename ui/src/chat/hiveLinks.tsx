// hive:// links in the chat (Phase 7b.24, item 244, decided 2026-11-07): a link to a session shows
// that session's name, with the link after it in parentheses, and a click opens it in Hive at the
// line it names. The scheme is Hive's own: react-markdown's default filter would drop it, and GFM
// makes only http, www and mail addresses into links, so a bare one is made a link here.

import { holders } from "../chats";
import { defaultUrlTransform } from "react-markdown";
import { isHiveLink, useHive } from "../store";
import { sessionName } from "./Tabs";

/** A hive:// session link anywhere in a text, up to a space, a bracket or a quote. */
const BARE = /hive:\/\/session\/[A-Za-z0-9-]+\/?(?:\?[^\s()<>[\]"'`]*)?/gi;

/** The session a hive:// link names, lowercased as core reads it; null for any other link. */
export function linkedSession(url: string): string | null {
  const m = /^hive:\/\/session\/([A-Za-z0-9-]+)/i.exec(url);
  return m ? m[1]!.toLowerCase() : null;
}

/** react-markdown's own filter for every other link; Hive's own scheme is let through. */
export function urlTransform(url: string): string {
  return isHiveLink(url) ? url : defaultUrlTransform(url);
}

type Node = { type: string; value?: string; url?: string; children?: Node[] };

/** `text` cut at each bare hive:// link, each made a link of itself. */
function split(text: string): Node[] {
  const out: Node[] = [];
  let at = 0;
  for (const m of text.matchAll(BARE)) {
    const start = m.index;
    // A sentence's stop after a link is the sentence's, not the link's (review finding 7).
    const url = m[0].replace(/[.,;:!?]+$/, "");
    if (start > at) out.push({ type: "text", value: text.slice(at, start) });
    out.push({ type: "link", url, children: [{ type: "text", value: url }] });
    at = start + url.length;
  }
  if (at < text.length) out.push({ type: "text", value: text.slice(at) });
  return out;
}

function walk(node: Node) {
  if (!node.children || node.type === "link" || node.type === "linkReference") return;
  const out: Node[] = [];
  for (const child of node.children) {
    if (child.type === "text" && child.value !== undefined && /hive:\/\//i.test(child.value)) out.push(...split(child.value));
    else {
      walk(child);
      out.push(child);
    }
  }
  node.children = out;
}

/** A remark plugin: bare hive:// links become links. Code is left as it is written. */
export function remarkHiveLinks() {
  return (tree: Node) => walk(tree);
}

/** A hive:// link as the chat shows it: the session's name, then the link in parentheses. */
export function HiveLinkText({ href }: { href: string }) {
  const session = linkedSession(href);
  const summary = useHive((s) => (session === null ? undefined : holders(s.overview).flatMap((t) => t.sessions).find((x) => x.id === session)));
  const name = summary ? sessionName(summary) : session !== null ? `session ${session.slice(0, 8)}` : href;
  return (
    <>
      <span className="hive-link-name">{name}</span> <span className="hive-link-raw mono">({href})</span>
    </>
  );
}
