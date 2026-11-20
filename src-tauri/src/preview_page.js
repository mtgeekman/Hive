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
   * page changed, never makes an earlier ref name another element. */
  read(max, selector) {
    const shown = (el) => {
      if (!el.getClientRects().length) return false;
      const style = getComputedStyle(el);
      return style.visibility !== "hidden" && style.display !== "none";
    };
    let root = document.body;
    if (selector != null) {
      try {
        root = document.querySelector(selector);
      } catch (e) {
        return { error: "not a CSS selector: " + selector };
      }
      if (!root) return { error: "nothing matches " + selector };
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
    const items = [];
    const all = root
      ? root.querySelectorAll(
          'a[href], button, input:not([type=hidden]), select, textarea, summary, [role=button], [role=link], [role=checkbox], [role=tab], [role=menuitem], [contenteditable=""], [contenteditable=true]',
        )
      : [];
    for (const el of all) {
      if (items.length >= 300) break;
      if (!shown(el)) continue;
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
    const text = (root ? root.innerText : "").replace(/\n{3,}/g, "\n\n").trim();
    let length = 0;
    let end = 0;
    for (const ch of text) {
      if (length < max) end += ch.length;
      length++;
    }
    return { url: location.href, title: document.title, text: text.slice(0, end), length, items };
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
