// 7b.47 t679 (the user's item of 2026-12-05): the preview page script's markdown, outline and
// section reads, run in jsdom as previewPage.test.ts runs read_page. jsdom lays nothing out, so an
// element counts as shown unless its style hides it, and its text is its textContent.

import { afterEach, beforeEach, describe, expect, test } from "vitest";
import source from "../../src-tauri/src/preview_page.js?raw";

type How = { format?: string; outline?: boolean; section?: string | null };
type Read = { text: string; length: number; items: string[]; error?: string; section?: { id: string; text: string } };
type View = { markdown: string; cut: boolean; heads: { id: string; level: number; text: string }[] };
type Page = {
  read(max: number, selector: string | null, how?: How): Read;
  markdownView(max: number): View;
};

const script = (): Page => (0, eval)(source) as Page;
const rects = Element.prototype.getClientRects;
const inner = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "innerText");

beforeEach(() => {
  Element.prototype.getClientRects = function () {
    return [{}] as unknown as DOMRectList;
  };
  Object.defineProperty(HTMLElement.prototype, "innerText", {
    configurable: true,
    get(this: HTMLElement) {
      return this.textContent ?? "";
    },
  });
  for (const key of ["__hiveRefs", "__hiveRefOf", "__hiveNextRef", "__hiveHeads", "__hiveHeadOf", "__hiveNextHead", "__hiveHeadParts"]) {
    delete (window as unknown as Record<string, unknown>)[key];
  }
  document.body.innerHTML = `
    <nav><a href="/">Home</a><h2>Site menu</h2></nav>
    <main>
      <h1>Hive guide</h1>
      <p>Read the <a href="/docs/start">start page</a> first, with <strong>care</strong> and <em>time</em> \u{1F41D}; run <code>npm ci</code>.</p>
      <script>var hidden = 1;</script>
      <p style="display:none">Not shown</p>
      <h2>Install</h2>
      <ol><li>Download it</li><li>Run it<ul><li>on Windows</li></ul></li></ol>
      <pre><code class="language-sh">cargo build
cargo test</code></pre>
      <h3>Options</h3>
      <table><tr><th>Name</th><th>Default</th></tr><tr><td>port</td><td>5173 | 8080</td></tr></table>
      <button>Copy</button>
      <h2>Use \u{1F41D}</h2>
      <blockquote><p>Quoted line</p></blockquote>
      <img src="/hex.png" alt="A hex">
      <hr>
      <p>Last <a href="#top">back to top</a>.</p>
      <button>Done</button>
    </main>`;
});

afterEach(() => {
  Element.prototype.getClientRects = rects;
  if (inner) Object.defineProperty(HTMLElement.prototype, "innerText", inner);
  else delete (HTMLElement.prototype as { innerText?: unknown }).innerText;
});

const MD = [
  "# Hive guide",
  "Read the [start page](http://localhost:3000/docs/start) first, with **care** and *time* \u{1F41D}; run `npm ci`.",
  "## Install",
  "1. Download it\n2. Run it\n   - on Windows",
  "```sh\ncargo build\ncargo test\n```",
  "### Options",
  "| Name | Default |\n| --- | --- |\n| port | 5173 \\| 8080 |",
  "## Use \u{1F41D}",
  "> Quoted line",
  "![A hex](http://localhost:3000/hex.png)",
  "---",
  "Last back to top.",
].join("\n\n");

describe("7b.47 t679: read_page as markdown", () => {
  test("the main content as markdown: headings, links, emphasis, code, lists, a table, a quote, an image and a rule; no menu, script or hidden text", () => {
    const read = script().read(1_000_000, null, { format: "markdown" });
    expect(read.text).toBe(MD);
    expect(read.length).toBe(Array.from(MD).length);
    // The list of controls stays.
    expect(read.items).toEqual(['[1] link "start page" -> /docs/start', '[2] button "Copy"', '[3] link "back to top" -> #top', '[4] button "Done"']);
  });

  test("with no main, the body; with a selector, that element", () => {
    document.body.innerHTML = `<h1>Top</h1><div id="part"><h2>Part</h2><p>Inside</p></div><p>After</p>`;
    expect(script().read(1_000_000, null, { format: "markdown" }).text).toBe("# Top\n\n## Part\n\nInside\n\nAfter");
    expect(script().read(1_000_000, "#part", { format: "markdown" }).text).toBe("## Part\n\nInside");
  });

  test("the outline lists the headings, indented, each with its section id and size", () => {
    const read = script().read(1_000_000, null, { outline: true });
    const lines = read.text.split("\n");
    expect(lines.map((l) => l.replace(/\s+\[.*$/, ""))).toEqual(["# Hive guide", "  ## Install", "    ### Options", "  ## Use \u{1F41D}"]);
    expect(lines[0]).toMatch(/\[s1, [\d,]+ characters\]$/);
    expect(read.items).toEqual([]);
    // The whole guide's section runs to the end of the text.
    expect(lines[0]).toContain(`[s1, ${Array.from(MD).length.toLocaleString("en-US")} characters]`);
  });

  test("a section is its heading down to the next of its level or higher, with only its own controls", () => {
    const page = script();
    page.read(1_000_000, null, { outline: true });
    const install = page.read(1_000_000, null, { section: "s2" });
    expect(install.text).toBe(MD.slice(MD.indexOf("## Install"), MD.indexOf("## Use")).trim());
    expect(install.text).toContain("### Options");
    expect(install.items).toEqual(['[1] button "Copy"']);
    expect(install.section).toEqual({ id: "s2", text: "Install" });
    // After an emoji in the text, characters still count as core counts them.
    expect(page.read(1_000_000, null, { section: "s4" }).text).toBe(MD.slice(MD.indexOf("## Use")));
  });

  test("a section id lasts until its heading leaves the page; an unknown one is said to be", () => {
    const page = script();
    page.read(1_000_000, null, { outline: true });
    // A heading added before keeps the others' ids.
    document.querySelector("main")!.insertAdjacentHTML("afterbegin", "<h2>New</h2>");
    expect(page.read(1_000_000, null, { section: "s2" }).text.startsWith("## Install")).toBe(true);
    document.querySelectorAll("h2")[2]!.remove();
    expect(page.read(1_000_000, null, { section: "s2" }).error).toBe("section s2 is no longer on the page: read the outline again");
    expect(page.read(1_000_000, null, { section: "s99" }).error).toBe("no section s99 on this page: read the outline for the sections' ids");
  });

  test("a page with no headings has an outline that says so", () => {
    document.body.innerHTML = "<main><p>Only text</p></main>";
    expect(script().read(1_000_000, null, { outline: true }).text).toBe("This part of the page has no headings: read it whole, or by a CSS selector.");
  });

  test("a plain read is as before", () => {
    const read = script().read(1_000_000, null);
    expect(read.text).toContain("Site menu");
    expect(read.text).not.toContain("**care**");
  });

  test("the user's Markdown view: the same markdown, its headings, and a cut past the most", () => {
    const view = script().markdownView(1_000_000);
    expect(view.markdown).toBe(MD);
    expect(view.cut).toBe(false);
    expect(view.heads.map((h) => [h.level, h.text])).toEqual([
      [1, "Hive guide"],
      [2, "Install"],
      [3, "Options"],
      [2, "Use \u{1F41D}"],
    ]);
    const cut = script().markdownView(12);
    expect(cut.markdown).toBe("# Hive guide");
    expect(cut.cut).toBe(true);
  });

  // 7b.47 review: an element with display: contents has no box of its own, as a browser lays it
  // out, and the converter left out all it holds.
  test("what an element of display: contents holds is read", () => {
    Element.prototype.getClientRects = function (this: Element) {
      return (getComputedStyle(this).display === "contents" ? [] : [{}]) as unknown as DOMRectList;
    };
    document.body.innerHTML = '<main><h1>Title</h1><div style="display:contents"><p>Inside</p></div><span style="display:contents;visibility:hidden">Unseen</span><p style="display:none">Hidden</p></main>';
    expect(script().markdownView(1_000_000).markdown).toBe("# Title\n\nInside");
  });

  // 7b.47 review: an outline read with a selector gives ids outside the main content, and a
  // section read, which takes no selector, found none of them.
  test("a section from an outline of a part outside the main content reads", () => {
    document.body.innerHTML = "<aside><h2>Side</h2><p>Aside text</p></aside><main><h1>Main</h1><p>Body</p></main>";
    const page = script();
    expect(page.read(1_000_000, "aside", { outline: true }).text).toBe("  ## Side  [s1, 19 characters]");
    const read = page.read(1_000_000, null, { section: "s1" });
    expect(read.error).toBeUndefined();
    expect(read.text).toContain("Aside text");
    expect(page.read(1_000_000, null, { outline: true }).text).toBe("# Main  [s2, 12 characters]");
  });

  // 7b.47 re-review: read from the whole page, such a section ran past its part, into what came
  // after it, and took that part's links too.
  test("such a section ends where its part does, as its outline said", () => {
    document.body.innerHTML = '<header><h1>Site</h1></header><main><h2>Article</h2><p>Long text</p><a href="/in">In</a></main>';
    const page = script();
    expect(page.read(1_000_000, "header", { outline: true }).text).toBe("# Site  [s1, 6 characters]");
    const read = page.read(1_000_000, null, { section: "s1" });
    expect(read.text).toContain("# Site");
    expect(read.text).not.toContain("Long text");
    expect(read.items).toEqual([]);
  });

  // 7b.47 close (deferred row 5): the same for an outline of a part inside the main content, which
  // a section read took from the whole of the main content.
  test("a section from an outline of a part inside the main content ends where that part does", () => {
    document.body.innerHTML = '<main><section><h2>A</h2><p>Alpha</p></section><section><p>Beta</p><a href="/b">B link</a><h2>B</h2></section></main>';
    const page = script();
    expect(page.read(1_000_000, "main > section", { outline: true }).text).toBe("  ## A  [s1, 11 characters]");
    const read = page.read(1_000_000, null, { section: "s1" });
    expect(read.text).toContain("Alpha");
    expect(read.text).not.toContain("Beta");
    expect(read.items).toEqual([]);
    // An outline of the whole main content gives its sizes, and its section reads keep to them.
    expect(page.read(1_000_000, null, { outline: true }).text).toBe("  ## A  [s1, 54 characters]\n  ## B  [s2, 4 characters]");
    expect(page.read(1_000_000, null, { section: "s1" }).text).toContain("Beta");
  });

  // 7b.47 close (deferred row 3): page text that reads as a heading in markdown ("# of users", a
  // line of === or --- under text) drew a heading the outline does not list, so the Markdown
  // view's outline went to the wrong one, and a session took it for a heading too.
  test("page text that would read as a heading is escaped", () => {
    document.body.innerHTML = "<main><p># of users</p><ul><li>## not a heading</li></ul><p>Title<br>===</p><p>Under<br> ---</p><h2>Real</h2><p>a # b</p></main>";
    const view = script().markdownView(1_000_000);
    expect(view.markdown).toBe("\\# of users\n\n- \\## not a heading\n\nTitle\n\\===\n\nUnder\n\\---\n\n## Real\n\na # b");
    expect(view.heads.map((h) => h.text)).toEqual(["Real"]);
    // A rule under a list item's text, the item's blocks joined line to line, is no underline.
    document.body.innerHTML = "<main><ul><li><p>Title</p><hr></li></ul><h2>Real</h2></main>";
    expect(script().markdownView(1_000_000).markdown).toBe("- Title\n  ***\n\n## Real");
  });

  // 7b.47 review: the converter marks where each heading starts with U+0001 and U+0002, so the
  // same characters in the page's own text paired with a heading's mark, lost text and the
  // heading's start, and one with no U+0002 after it looped for ever.
  test("the page's own U+0001 and U+0002 are left out, in text and in a code block", () => {
    document.body.innerHTML = "<main><p>a\x01b\x02</p><pre>x\x01y</pre><h2>Next</h2><p>c</p></main>";
    expect(script().markdownView(1_000_000).markdown).toBe("ab\n\n```\nxy\n```\n\n## Next\n\nc");
    expect(script().read(1_000_000, null, { outline: true }).text).toBe("  ## Next  [s1, 10 characters]");
  });
});
