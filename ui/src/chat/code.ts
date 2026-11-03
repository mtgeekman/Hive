// Code highlighting (P2: highlight.js, decided at the Phase 5 open). Only the languages below are
// bundled; a block in any other language, or one too long to highlight cheaply, shows as plain
// text. Nothing guesses a block's language.

import hljs from "highlight.js/lib/core";
import bash from "highlight.js/lib/languages/bash";
import c from "highlight.js/lib/languages/c";
import cpp from "highlight.js/lib/languages/cpp";
import csharp from "highlight.js/lib/languages/csharp";
import css from "highlight.js/lib/languages/css";
import diff from "highlight.js/lib/languages/diff";
import go from "highlight.js/lib/languages/go";
import ini from "highlight.js/lib/languages/ini";
import java from "highlight.js/lib/languages/java";
import javascript from "highlight.js/lib/languages/javascript";
import json from "highlight.js/lib/languages/json";
import kotlin from "highlight.js/lib/languages/kotlin";
import markdown from "highlight.js/lib/languages/markdown";
import powershell from "highlight.js/lib/languages/powershell";
import python from "highlight.js/lib/languages/python";
import rust from "highlight.js/lib/languages/rust";
import sql from "highlight.js/lib/languages/sql";
import typescript from "highlight.js/lib/languages/typescript";
import xml from "highlight.js/lib/languages/xml";
import yaml from "highlight.js/lib/languages/yaml";

const LANGUAGES = {
  bash,
  c,
  cpp,
  csharp,
  css,
  diff,
  go,
  ini,
  java,
  javascript,
  json,
  kotlin,
  markdown,
  powershell,
  python,
  rust,
  sql,
  typescript,
  xml,
  yaml,
};

for (const [name, language] of Object.entries(LANGUAGES)) hljs.registerLanguage(name, language);
// Names models write that the language files do not alias.
hljs.registerAliases(["jsx"], { languageName: "javascript" });
hljs.registerAliases(["tsx"], { languageName: "typescript" });
hljs.registerAliases(["toml"], { languageName: "ini" });
hljs.registerAliases(["shell", "console", "sh", "zsh"], { languageName: "bash" });
hljs.registerAliases(["ps1", "pwsh"], { languageName: "powershell" });

/** Blocks longer than this, in characters, are shown unhighlighted. */
export const HIGHLIGHT_MAX = 50_000;

/**
 * Blocks with a line longer than this, in characters, are shown unhighlighted: highlight.js is
 * quadratic on one long token (a base64 blob, a minified line: 20,000 characters took 232 ms,
 * 50,000 about 1.5 s), while ordinary code of 50,000 characters takes 23 to 47 ms.
 */
export const HIGHLIGHT_LINE_MAX = 1_000;

function longestLine(code: string): number {
  let longest = 0;
  let start = 0;
  for (;;) {
    const end = code.indexOf("\n", start);
    const stop = end < 0 ? code.length : end;
    longest = Math.max(longest, stop - start);
    if (end < 0) return longest;
    start = end + 1;
  }
}

/**
 * Characters of highlighted blocks kept (each block's source and HTML), the least recently
 * shown dropped first past it: a session's rows mount again on every switch into it, and its
 * code blocks with them. A count would not bound it, since one block may hold 50,000
 * characters.
 */
export const HIGHLIGHT_KEPT_CHARS = 4_000_000;
const kept = new Map<string, string>();
let keptChars = 0;

function highlightable(code: string, language: string | null): language is string {
  if (language === null || code.length > HIGHLIGHT_MAX || !hljs.getLanguage(language)) return false;
  return longestLine(code) <= HIGHLIGHT_LINE_MAX;
}

/**
 * As [`highlight`], keeping nothing: an editor's text is new at each key, and whole copies of it
 * would push out the code blocks of the chat. The caller holds on to what it needs.
 */
export function highlightOnce(code: string, language: string | null): string | null {
  if (!highlightable(code, language)) return null;
  return hljs.highlight(code, { language, ignoreIllegals: true }).value;
}

/**
 * A code block as HTML, or null when it is shown as plain text. highlight.js escapes the source
 * and wraps it in `<span class="hljs-...">` elements with no attributes from the source, so its
 * output is safe to set as the block's HTML.
 */
export function highlight(code: string, language: string | null): string | null {
  if (!highlightable(code, language)) return null;
  const key = `${language}\u0000${code}`;
  const known = kept.get(key);
  if (known !== undefined) {
    // Shown again: now the most recent.
    kept.delete(key);
    kept.set(key, known);
    return known;
  }
  const html = hljs.highlight(code, { language, ignoreIllegals: true }).value;
  kept.set(key, html);
  keptChars += key.length + html.length;
  while (keptChars > HIGHLIGHT_KEPT_CHARS && kept.size > 1) {
    const [oldest, oldHtml] = kept.entries().next().value!;
    kept.delete(oldest);
    keptChars -= oldest.length + oldHtml.length;
  }
  return html;
}

/** The bundled language of a file's extension, where it is not the extension itself. */
const EXTENSIONS: Record<string, string> = {
  py: "python",
  pyw: "python",
  sh: "bash",
  bash: "bash",
  zsh: "bash",
  ps1: "powershell",
  psm1: "powershell",
  js: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  jsx: "javascript",
  ts: "typescript",
  tsx: "typescript",
  json: "json",
  yaml: "yaml",
  yml: "yaml",
  toml: "ini",
  ini: "ini",
  xml: "xml",
  html: "xml",
  svg: "xml",
  css: "css",
  sql: "sql",
  rs: "rust",
  go: "go",
  c: "c",
  h: "c",
  cpp: "cpp",
  hpp: "cpp",
  cs: "csharp",
  java: "java",
  kt: "kotlin",
  md: "markdown",
  markdown: "markdown",
  diff: "diff",
};

/** The language to highlight a file in, by its name's extension; null when none is bundled. */
export function languageOfFile(path: string): string | null {
  const name = path.slice(path.lastIndexOf("/") + 1);
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return null;
  return EXTENSIONS[name.slice(dot + 1).toLowerCase()] ?? null;
}

/** The language a fenced block names in its `language-x` class, lowercased. */
export function languageOf(className: string | undefined): string | null {
  const match = /(?:^|\s)language-([\w#+-]+)/.exec(className ?? "");
  return match ? match[1]!.toLowerCase() : null;
}
