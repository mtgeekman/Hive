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
 * Highlighted blocks kept, the oldest dropped past this many: a session's rows mount again on
 * every switch into it, and its code blocks with them.
 */
export const HIGHLIGHT_KEPT = 300;
const kept = new Map<string, string>();

/**
 * A code block as HTML, or null when it is shown as plain text. highlight.js escapes the source
 * and wraps it in `<span class="hljs-...">` elements with no attributes from the source, so its
 * output is safe to set as the block's HTML.
 */
export function highlight(code: string, language: string | null): string | null {
  if (language === null || code.length > HIGHLIGHT_MAX || !hljs.getLanguage(language)) return null;
  const key = `${language}\u0000${code}`;
  const known = kept.get(key);
  if (known !== undefined) return known;
  const html = hljs.highlight(code, { language, ignoreIllegals: true }).value;
  kept.set(key, html);
  if (kept.size > HIGHLIGHT_KEPT) kept.delete(kept.keys().next().value!);
  return html;
}

/** The language a fenced block names in its `language-x` class, lowercased. */
export function languageOf(className: string | undefined): string | null {
  const match = /(?:^|\s)language-([\w#+-]+)/.exec(className ?? "");
  return match ? match[1]!.toLowerCase() : null;
}
