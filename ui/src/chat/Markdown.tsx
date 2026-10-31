// Reply text as markdown (P2: react-markdown with remark-gfm, decided at the Phase 5 open). It
// renders React elements, never raw HTML: HTML inside a transcript shows as text. Links open in
// the user's browser through the shell, or in the preview pane when the settings page says so,
// and a right click offers both (Phase 7b.6); an image is shown as a link, never fetched (pillar 3).

import type { Element, ElementContent } from "hast";
import { memo, type MouseEvent, useState } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { useHive } from "../store";
import { highlight, languageOf } from "./code";

/** The text inside a hast element, in order. */
function textOf(nodes: ElementContent[]): string {
  let out = "";
  for (const node of nodes) {
    if (node.type === "text") out += node.value;
    else if (node.type === "element") out += textOf(node.children);
  }
  return out;
}

export function CodeBlock({ code, language }: { code: string; language: string | null }) {
  const [copied, setCopied] = useState(false);
  const html = highlight(code, language);
  const copy = () => {
    void navigator.clipboard?.writeText(code).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });
  };
  return (
    <div className="code-block">
      <div className="code-head">
        <span className="mono">{language ?? "text"}</span>
        <button type="button" className="code-copy" onClick={copy}>
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre>
        {html === null ? (
          <code>{code}</code>
        ) : (
          <code className="hljs" dangerouslySetInnerHTML={{ __html: html }} />
        )}
      </pre>
    </div>
  );
}

/**
 * A plain click: the browser, or the preview pane when the settings page says so (Phase 7b.6); a
 * published artifact's link opens in the preview whatever the page says (Phase 7b.10).
 */
function open(href: string | undefined) {
  if (href) useHive.getState().followLink(href);
}

/** A right click: the link's menu, where the pointer is, in place of WebView2's own. */
function menu(href: string | undefined, e: MouseEvent) {
  if (!href) return;
  e.preventDefault();
  useHive.getState().openLinkMenu(href, e.clientX, e.clientY);
}

const components: Components = {
  pre({ node }) {
    const code = node?.children.find((c): c is Element => c.type === "element" && c.tagName === "code");
    if (!code) return null;
    const className = Array.isArray(code.properties.className)
      ? code.properties.className.join(" ")
      : String(code.properties.className ?? "");
    return <CodeBlock code={textOf(code.children).replace(/\n$/, "")} language={languageOf(className)} />;
  },
  a({ href, children }) {
    return (
      <a
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          open(href);
        }}
        onContextMenu={(e) => menu(href, e)}
      >
        {children}
      </a>
    );
  },
  img({ src, alt }) {
    const href = typeof src === "string" ? src : undefined;
    return (
      <a
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          open(href);
        }}
        onContextMenu={(e) => menu(href, e)}
      >
        {alt || href || "image"}
      </a>
    );
  },
};

const plugins = [remarkGfm];

/** One reply text block; parsed again only when its text changes. */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  return (
    <div className="markdown">
      <ReactMarkdown remarkPlugins={plugins} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
