// What the preview tools run in a tab's page (Phase 7b.6, item 34): the shell evaluates this
// object and calls one of its functions with the call's arguments, and the function answers a
// value WebView2 hands back as JSON. A failure is answered as { error }, since WebView2 drops a
// script's exceptions. Every call first asks `gate` in the same script, so the page cannot change
// between the check and the act (7b.6 review findings 2 and 8). Only the session's own run_script
// code runs as given, and only on a local page (`start` checks); everything else here is Hive's.
({
  // The gate and run_script's local check run in the page's own world, after its scripts: a
  // hostile page can replace any built-in method (RegExp's test, String's replace, Array's some).
  // So they use only what a page cannot reach: `===`, a string's length and its characters by
  // index, an array literal's own items, and `location`, which no page can replace (7b.6
  // re-review RR1).

  /** `s` without its trailing dots. */
  undotted(s) {
    let end = s.length;
    while (end > 0 && s[end - 1] === ".") end--;
    let out = "";
    for (let i = 0; i < end; i++) out += s[i];
    return out;
  },

  /** Whether `s` ends with `tail`. */
  endsIn(s, tail) {
    if (s.length < tail.length) return false;
    for (let i = 1; i <= tail.length; i++) if (s[s.length - i] !== tail[tail.length - i]) return false;
    return true;
  },

  /** Whether a document is on this machine: localhost, a name under .localhost, 127.0.0.1 or
   * [::1], or a file on this machine's drives (item 251), as core's `preview_tools::is_local`
   * reads an address. A file on a network share is on its server. */
  isLocal(protocol, hostname) {
    if (protocol === "file:") return hostname === "" || hostname === "localhost";
    const h = this.undotted(hostname);
    const web = protocol === "http:" || protocol === "https:";
    return web && (h === "localhost" || this.endsIn(h, ".localhost") || h === "127.0.0.1" || h === "[::1]");
  },

  /** Whether `hostname` is one of the sites in `closed`, or a name under one, as core's
   * `preview_tools::is_closed` reads a host. */
  isClosed(hostname, closed) {
    const h = this.undotted(hostname);
    for (let i = 0; i < closed.length; i++) if (h === closed[i] || this.endsIn(h, "." + closed[i])) return true;
    return false;
  },

  /** Whether a session may act on a document at `protocol` and `hostname`: one that is no site's
   * (a blank page, the browser's own error page), never one on a site in `closed`, and otherwise
   * one on this machine or on a host the user allowed it (`hosts`, null for any host). */
  allows(protocol, hostname, hosts, closed) {
    // A file is on this machine, or on its share's server, which the user allows as a web host.
    const file = protocol === "file:";
    if (protocol !== "http:" && protocol !== "https:" && !file) return true;
    if (file && this.isLocal(protocol, hostname)) return true;
    if (this.isClosed(hostname, closed)) return false;
    if (hosts === null || this.isLocal(protocol, hostname)) return true;
    const h = this.undotted(hostname);
    for (let i = 0; i < hosts.length; i++) if (this.undotted(hosts[i]) === h) return true;
    return false;
  },

  /** The protocol, hostname and host of an origin such as `https://claude.ai:8443`, read by its
   * characters alone; `null` when it names no place (a blank page's is the word `null`). */
  placeIn(origin) {
    let at = 0;
    while (at < origin.length && origin[at] !== ":") at++;
    if (origin[at + 1] !== "/" || origin[at + 2] !== "/") return null;
    let protocol = "";
    for (let i = 0; i <= at; i++) protocol += origin[i];
    let host = "";
    let hostname = "";
    let bracket = false;
    let named = true;
    for (let i = at + 3; i < origin.length; i++) {
      const c = origin[i];
      if (c === "[") bracket = true;
      if (c === "]") bracket = false;
      if (c === ":" && !bracket) named = false;
      host += c;
      if (named) hostname += c;
    }
    return { protocol, hostname, host };
  },

  /** Where this document is for the gate: its own address, or, for one with no host of its own (a
   * `blob:` page, or a blank one a site opened), the origin that made it (7b.10 re-review 9). */
  place() {
    if (location.protocol === "http:" || location.protocol === "https:" || location.protocol === "file:") return location;
    return this.placeIn(location.origin) || location;
  },

  /** `null` when the session may act on this page, else the host it may not (review finding 2). */
  gate(hosts, closed) {
    const at = this.place();
    return this.allows(at.protocol, at.hostname, hosts, closed) ? null : { blocked: at.host };
  },

  /** The element a click or a typing names: a ref from read, a CSS selector, or a point. */
  find(t) {
    if (t.ref != null) {
      const el = window.__hiveRefs && window.__hiveRefs.get(t.ref);
      if (!el || !el.isConnected) throw new Error("ref " + t.ref + " is gone: read the page again");
      return el;
    }
    if (t.selector != null) {
      let el;
      try {
        el = document.querySelector(t.selector);
      } catch (e) {
        throw new Error("not a CSS selector: " + t.selector);
      }
      if (!el) throw new Error("nothing matches " + t.selector);
      return el;
    }
    const el = document.elementFromPoint(t.x, t.y);
    if (!el) throw new Error("nothing is at " + t.x + ", " + t.y);
    return el;
  },

  /** An element's name as read lists it; never a field's value. */
  name(el) {
    const tag = el.tagName;
    const field = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
    const button = tag === "INPUT" && /^(button|submit|reset)$/i.test(el.type);
    const picks = [
      el.getAttribute("aria-label"),
      el.labels && el.labels[0] && el.labels[0].innerText,
      button ? el.value : null,
      field ? null : el.innerText,
      el.getAttribute("placeholder"),
      el.getAttribute("title"),
      el.getAttribute("alt"),
      el.getAttribute("name"),
    ];
    for (const p of picks) if (p && p.trim()) return p.replace(/\s+/g, " ").trim().slice(0, 80);
    return "";
  },

  describe(el) {
    return el.tagName.toLowerCase() + (el.id ? "#" + el.id : "") + ' "' + this.name(el) + '"';
  },

  /** The page's address, title and text, and its links, buttons and fields with a ref each; or,
   * with `selector`, those of the first element it matches (7b.35). A ref keeps naming its element
   * from read to read until the page loads again (7b.35): a read of one part, or one after the
   * page changed, never makes an earlier ref name another element.
   *
   * `how` (7b.47, t679) reads it as markdown (`format: "markdown"`), as an outline of its
   * headings, each with a section id and its size (`outline`), or as one section's markdown
   * (`section`, an id from an outline), with the links, buttons and fields of that section only.
   * A section id lasts until the page loads again, as a ref does. */
  read(max, selector, how) {
    how = how || {};
    const shown = (el) => {
      if (!el.getClientRects().length) return false;
      const style = getComputedStyle(el);
      return style.visibility !== "hidden" && style.display !== "none";
    };
    let root = how.format === "markdown" || how.outline || how.section != null ? this.mainOf() : document.body;
    if (selector != null) {
      try {
        root = document.querySelector(selector);
      } catch (e) {
        return { error: "not a CSS selector: " + selector };
      }
      if (!root) return { error: "nothing matches " + selector };
    }
    // A section is read within the part its outline was read from, which the outline kept, so it
    // ends where the outline's did; one outside the main content whose part has gone, within the
    // whole page (7b.47 review).
    const parts = (window.__hiveHeadParts = window.__hiveHeadParts || new Map());
    const head = how.section != null && window.__hiveHeads ? window.__hiveHeads.get(how.section) : null;
    if (selector == null && head && head.isConnected) {
      const kept = parts.get(how.section);
      if (kept && kept.isConnected && kept.contains(head)) root = kept;
      else if (!root.contains(head)) root = document.body;
    }
    // A ref's element by its number, and its number by its element, held weakly: one that left
    // the page is let go, and its number never comes back (7b.35 review finding 3, re-review RR4:
    // only what is on the page is held).
    const refs = (window.__hiveRefs = window.__hiveRefs || new Map());
    const known = (window.__hiveRefOf = window.__hiveRefOf || new WeakMap());
    for (const [ref, el] of refs) if (!el.isConnected) refs.delete(ref);
    const refOf = (el) => {
      const at = known.get(el);
      if (at !== undefined && refs.get(at) === el) return at;
      const ref = (window.__hiveNextRef = (window.__hiveNextRef || 0) + 1);
      refs.set(ref, el);
      known.set(el, ref);
      return ref;
    };
    // As markdown, an outline or one section (7b.47, t679).
    let md = null;
    let part = null;
    if (how.format === "markdown" || how.outline || how.section != null) {
      // Known before this read, its heading since gone: the converter lets go of such ids.
      const known = how.section != null && !!window.__hiveHeads && window.__hiveHeads.has(how.section);
      md = this.markdown(root);
      for (const [id] of parts) if (!window.__hiveHeads.has(id)) parts.delete(id);
      for (const h of md.heads) parts.set(h.id, root);
      if (how.section != null) {
        part = md.heads.find((h) => h.id === how.section);
        if (!part) {
          return {
            error: known
              ? "section " + how.section + " is no longer on the page: read the outline again"
              : "no section " + how.section + " on this page: read the outline for the sections' ids",
          };
        }
      }
    }
    const items = [];
    const all = root && !how.outline
      ? root.querySelectorAll(
          'a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=link], [role=checkbox], [role=tab], [role=menuitem], [contenteditable=""], [contenteditable=true]',
        )
      : [];
    for (const el of all) {
      if (items.length >= 300) break;
      if (!shown(el)) continue;
      if (part && !this.inSection(el, part)) continue;
      const ref = refOf(el);
      const tag = el.tagName.toLowerCase();
      const type = (el.type || "").toLowerCase();
      let kind = el.getAttribute("role") || { a: "link", textarea: "field", select: "select" }[tag] || tag;
      if (tag === "input") {
        kind = /^(checkbox|radio)$/.test(type) ? type : /^(button|submit|reset)$/.test(type) ? "button" : "field " + (type || "text");
      }
      let line = "[" + ref + "] " + kind + ' "' + this.name(el) + '"';
      if (tag === "a") line += " -> " + el.getAttribute("href");
      if (tag === "select" && el.selectedOptions[0]) line += ' = "' + el.selectedOptions[0].text.slice(0, 80) + '"';
      else if ((tag === "input" || tag === "textarea") && !/^(button|submit|reset|checkbox|radio)$/.test(type)) {
        if (type === "password") line += " (password)";
        else if (el.value) line += ' = "' + String(el.value).slice(0, 80) + '"';
      }
      if (type === "checkbox" || type === "radio") line += el.checked ? " (checked)" : " (not checked)";
      if (el.disabled) line += " (disabled)";
      items.push(line);
    }
    // Only as much text as the read needs goes back, with the whole text's length (review
    // finding 6), both in characters as core counts them, never cutting one in two (re-review
    // RR2: a string's own length and slice count halves of an emoji).
    let text = (root ? root.innerText : "").replace(/\n{3,}/g, "\n\n").trim();
    if (how.outline) text = this.outline(md.heads);
    else if (part) text = Array.from(md.text).slice(part.start, part.end).join("").trim();
    else if (md) text = md.text;
    let length = 0;
    let end = 0;
    for (const ch of text) {
      if (length < max) end += ch.length;
      length++;
    }
    const answer = { url: location.href, title: document.title, text: text.slice(0, end), length, items };
    if (part) answer.section = { id: part.id, text: part.text };
    return answer;
  },

  /** The part of the page a markdown read starts from: its main content where it says which
   * (`main`, `[role=main]`, an only `article`), else the body, so menus and footers stay out. */
  mainOf() {
    const main = document.querySelector("main, [role=main]");
    if (main) return main;
    const articles = document.querySelectorAll("article");
    return articles.length === 1 ? articles[0] : document.body;
  },

  /** Whether `el` comes after a section's heading and before the heading that ends it. */
  inSection(el, part) {
    const after = part.el.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING;
    return !!after && (!part.until || !!(part.until.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_PRECEDING));
  },

  /** An outline's lines: each heading indented by its level, with its id and its size. */
  outline(heads) {
    if (!heads.length) return "This part of the page has no headings: read it whole, or by a CSS selector.";
    return heads
      .map((h) => "  ".repeat(h.level - 1) + "#".repeat(h.level) + " " + h.text + "  [" + h.id + ", " + (h.end - h.start).toLocaleString("en-US") + " characters]")
      .join("\n");
  },

  /**
   * `root` as markdown (7b.47, t679): headings, paragraphs, links with their addresses, emphasis,
   * code and code blocks, lists, tables, quotes, rules and images; hidden elements, scripts,
   * styles and form controls (the read's list holds those) left out. Each heading gets a section
   * id kept until the page loads again; `heads` lists them in order, each with where its section
   * starts and ends in the text, in characters as core counts them, up to the next heading of
   * its level or higher.
   */
  markdown(root) {
    const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "SVG", "CANVAS", "IFRAME", "OBJECT", "HEAD", "INPUT", "SELECT", "TEXTAREA", "BUTTON"]);
    const BLOCK = /^(ADDRESS|ARTICLE|ASIDE|BLOCKQUOTE|DETAILS|DIALOG|DD|DIV|DL|DT|FIELDSET|FIGCAPTION|FIGURE|FOOTER|FORM|H[1-6]|HEADER|HR|LI|MAIN|NAV|OL|P|PRE|SECTION|SUMMARY|TABLE|UL)$/;
    const shown = (el) => {
      const style = getComputedStyle(el);
      // An element of display: contents has no box, but what it holds does (7b.47 review).
      if (style.display === "contents") return style.visibility !== "hidden";
      if (!el.getClientRects().length) return false;
      return style.visibility !== "hidden" && style.display !== "none";
    };
    const skipped = (node) => node.nodeType === 1 && (SKIP.has(node.tagName.toUpperCase()) || !shown(node));
    const abs = (href) => {
      try {
        return new URL(href, location.href).href;
      } catch (e) {
        return href;
      }
    };
    const found = [];
    const inline = (node) => {
      if (node.nodeType === 3) return node.nodeValue.replace(/\s+/g, " ");
      if (node.nodeType !== 1 || skipped(node)) return "";
      const tag = node.tagName.toUpperCase();
      const kids = () => Array.from(node.childNodes).map(inline).join("");
      if (tag === "BR") return "\n";
      if (tag === "A") {
        const t = kids().trim();
        const href = node.getAttribute("href");
        if (!t) return "";
        return !href || /^javascript:/i.test(href) || href[0] === "#" ? t : "[" + t + "](" + abs(href) + ")";
      }
      if (tag === "CODE" || tag === "KBD" || tag === "SAMP") {
        const t = node.textContent;
        return t.includes("`") ? "`` " + t + " ``" : "`" + t + "`";
      }
      if (tag === "STRONG" || tag === "B") {
        const t = kids().trim();
        return t ? "**" + t + "**" : "";
      }
      if (tag === "EM" || tag === "I") {
        const t = kids().trim();
        return t ? "*" + t + "*" : "";
      }
      if (tag === "IMG") {
        const src = node.getAttribute("src");
        const alt = node.getAttribute("alt") || "";
        return src ? "![" + alt + "](" + abs(src) + ")" : alt;
      }
      return kids();
    };
    // The page's own U+0001 and U+0002 go, since those mark where a heading starts (below).
    const bare = (t) => t.replace(/[\x01\x02]/g, "");
    const tidy = (t) => bare(t).replace(/[ \t]+\n/g, "\n").replace(/\n[ \t]+/g, "\n").replace(/[ \t]{2,}/g, " ").trim();
    // A line of the page's text that markdown would read as a heading ("# of users", a line of ===
    // or --- under text) is escaped: only the page's headings are headings (7b.47 close).
    const plain = (t) => t.replace(/^( {0,3})(#{1,6}(?:[ \t]|$)|=+[ \t]*$|-+[ \t]*$)/gm, "$1\\$2");
    const blocks = (el, out) => {
      let run = "";
      const flush = () => {
        const t = plain(tidy(run));
        if (t) out.push(t);
        run = "";
      };
      for (const node of el.childNodes) {
        if (skipped(node)) continue;
        if (node.nodeType === 1 && BLOCK.test(node.tagName.toUpperCase())) {
          flush();
          block(node, out);
        } else run += inline(node);
      }
      flush();
    };
    const list = (el, out) => {
      const ordered = el.tagName.toUpperCase() === "OL";
      let n = Number(el.getAttribute("start")) || 1;
      const lines = [];
      for (const li of el.children) {
        if (li.tagName.toUpperCase() !== "LI" || skipped(li)) continue;
        const inner = [];
        blocks(li, inner);
        // The item's blocks join line to line, where a rule of --- under its text would make that
        // text a heading: *** is a rule only (7b.47 close re-review).
        for (let i = 0; i < inner.length; i++) if (inner[i] === "---") inner[i] = "***";
        const mark = ordered ? n++ + ". " : "- ";
        const pad = " ".repeat(mark.length);
        lines.push(
          inner
            .join("\n")
            .split("\n")
            .map((line, i) => (i === 0 ? mark : pad) + line)
            .join("\n"),
        );
      }
      if (lines.length) out.push(lines.join("\n"));
    };
    const table = (el, out) => {
      const rows = Array.from(el.rows)
        .filter((r) => !skipped(r))
        .map((r) => Array.from(r.cells).map((c) => tidy(inline(c)).replace(/\s*\n\s*/g, " ").replace(/\|/g, "\\|")));
      if (!rows.length) return;
      const width = Math.max(...rows.map((r) => r.length));
      const full = rows.map((r) => r.concat(Array(width - r.length).fill("")));
      const line = (r) => "| " + r.join(" | ") + " |";
      out.push([line(full[0]), "|" + " --- |".repeat(width), ...full.slice(1).map(line)].join("\n"));
    };
    const block = (el, out) => {
      const tag = el.tagName.toUpperCase();
      if (/^H[1-6]$/.test(tag)) {
        const t = tidy(inline(el)).replace(/\n+/g, " ");
        if (!t) return;
        // A mark where the heading's line starts, found and taken out once the text is whole.
        found.push({ el, level: Number(tag[1]), text: t });
        out.push("\u0001" + (found.length - 1) + "\u0002" + "#".repeat(Number(tag[1])) + " " + t);
        return;
      }
      if (tag === "HR") return void out.push("---");
      if (tag === "PRE") {
        const code = bare(el.textContent).replace(/\n$/, "");
        const inner = el.querySelector("code");
        const lang = ((inner && inner.className) || "").match(/language-(\S+)/);
        const fence = code.includes("```") ? "````" : "```";
        return void out.push(fence + (lang ? lang[1] : "") + "\n" + code + "\n" + fence);
      }
      if (tag === "UL" || tag === "OL") return list(el, out);
      if (tag === "TABLE") return table(el, out);
      if (tag === "BLOCKQUOTE") {
        const inner = [];
        blocks(el, inner);
        if (inner.length) out.push(inner.join("\n\n").split("\n").map((line) => "> " + line).join("\n"));
        return;
      }
      blocks(el, out);
    };
    const out = [];
    if (root) {
      if (root.nodeType === 1 && BLOCK.test(root.tagName.toUpperCase()) && root !== document.body) block(root, out);
      else blocks(root, out);
    }
    // The marks out, each heading's start counted in characters as core counts them.
    const marked = out.join("\n\n");
    let text = "";
    let at = 0;
    const starts = [];
    for (let i = 0; i < marked.length; ) {
      if (marked[i] === "\u0001") {
        const close = marked.indexOf("\u0002", i);
        starts[Number(marked.slice(i + 1, close))] = at;
        i = close + 1;
        continue;
      }
      const cp = marked.codePointAt(i);
      const ch = String.fromCodePoint(cp);
      text += ch;
      at++;
      i += ch.length;
    }
    const ids = (window.__hiveHeads = window.__hiveHeads || new Map());
    const idOf = (window.__hiveHeadOf = window.__hiveHeadOf || new WeakMap());
    for (const [id, el] of ids) if (!el.isConnected) ids.delete(id);
    const heads = found.map((h, i) => {
      let id = idOf.get(h.el);
      if (id === undefined || ids.get(id) !== h.el) {
        id = "s" + (window.__hiveNextHead = (window.__hiveNextHead || 0) + 1);
        ids.set(id, h.el);
        idOf.set(h.el, id);
      }
      return { id, el: h.el, level: h.level, text: h.text, start: starts[i] };
    });
    heads.forEach((h, i) => {
      const next = heads.slice(i + 1).find((o) => o.level <= h.level);
      h.end = next ? next.start : at;
      h.until = next ? next.el : null;
    });
    return { text, heads };
  },

  /** The page as markdown for the user's own Markdown view (7b.47, t679): its main content as a
   * markdown read gives it to a session, and its headings in order. At most `max` characters. */
  markdownView(max) {
    const md = this.markdown(this.mainOf());
    const chars = Array.from(md.text);
    return {
      url: location.href,
      title: document.title,
      markdown: chars.slice(0, max).join(""),
      cut: chars.length > max,
      heads: md.heads.map((h) => ({ id: h.id, level: h.level, text: h.text })),
    };
  },

  /** A click, as a pointer's: down, up, then the element's own click. */
  click(t) {
    try {
      const el = this.find(t);
      if (t.x == null) el.scrollIntoView({ block: "center", inline: "center" });
      const r = el.getBoundingClientRect();
      const x = t.x != null ? t.x : r.left + r.width / 2;
      const y = t.y != null ? t.y : r.top + r.height / 2;
      const init = { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, button: 0, view: window };
      el.dispatchEvent(new PointerEvent("pointerdown", { ...init, pointerId: 1, isPrimary: true }));
      el.dispatchEvent(new MouseEvent("mousedown", init));
      if (typeof el.focus === "function") el.focus();
      el.dispatchEvent(new PointerEvent("pointerup", { ...init, pointerId: 1, isPrimary: true }));
      el.dispatchEvent(new MouseEvent("mouseup", init));
      el.click();
      return { ok: "Clicked " + this.describe(el) };
    } catch (e) {
      return { error: String((e && e.message) || e) };
    }
  },

  /** Text put into a field as typing would, through the value's own setter so a framework's
   * listeners see it; then, asked, its form submitted, or Enter pressed where it has none. */
  type(t, text, submit) {
    try {
      const el = this.find(t);
      el.scrollIntoView({ block: "center" });
      if (typeof el.focus === "function") el.focus();
      const tag = el.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA") {
        const proto = tag === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
        Object.getOwnPropertyDescriptor(proto, "value").set.call(el, text);
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      } else if (tag === "SELECT") {
        el.value = text;
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
      } else if (el.isContentEditable) {
        el.textContent = text;
        el.dispatchEvent(new InputEvent("input", { bubbles: true, data: text, inputType: "insertText" }));
      } else {
        throw new Error(this.describe(el) + " is not a field");
      }
      let said = "Typed into " + this.describe(el);
      if (submit) {
        const form = el.form || el.closest("form");
        if (form) {
          if (form.requestSubmit) form.requestSubmit();
          else form.submit();
          said += ", and submitted its form";
        } else {
          for (const type of ["keydown", "keypress", "keyup"]) {
            el.dispatchEvent(new KeyboardEvent(type, { key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true, cancelable: true }));
          }
          said += ", and pressed Enter (it has no form)";
        }
      }
      return { ok: said };
    } catch (e) {
      return { error: String((e && e.message) || e) };
    }
  },

  /** What the page wrote to its console since it loaded, as the keeper Hive adds at its start
   * holds it. */
  console(errorsOnly) {
    const kept = window.__hiveConsole;
    if (!kept) return { ok: null };
    return { ok: kept.filter((r) => !errorsOnly || r.level === "error").map((r) => r.level + ": " + r.text) };
  },

  /** Starts the session's script as job `id`: its last expression's value, a promise waited
   * for. Only on a local page (decided 2026-10-28), checked here, in the document the script
   * would run in (review finding 8). */
  start(id, code) {
    if (!this.isLocal(location.protocol, location.hostname)) {
      return { error: "run_script runs only on a local page (localhost and the like, or a file on this machine); this page is on " + location.host + "." };
    }
    const jobs = (window.__hiveJobs = window.__hiveJobs || {});
    const settle = (out) => {
      jobs[id] = Object.assign({ done: true }, out);
    };
    const value = (v) => {
      if (v === undefined) return null;
      try {
        return JSON.parse(JSON.stringify(v));
      } catch (e) {
        return String(v);
      }
    };
    jobs[id] = { done: false };
    try {
      const result = (0, eval)(code);
      Promise.resolve(result).then(
        (v) => settle({ value: value(v) }),
        (e) => settle({ error: String((e && e.stack) || e) }),
      );
    } catch (e) {
      settle({ error: String((e && e.stack) || e) });
    }
    return { ok: true };
  },

  /** Job `id` once it has settled, taken; `null` while it runs. */
  poll(id) {
    const jobs = window.__hiveJobs || {};
    const job = jobs[id];
    if (!job || !job.done) return null;
    delete jobs[id];
    return job;
  },

  /** The page's address, title and size. */
  where() {
    return { url: location.href, title: document.title, width: innerWidth, height: innerHeight };
  },
})
