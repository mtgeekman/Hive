// The preview tools' page script (src-tauri/src/preview_page.js), run in jsdom: 7b.35's read of
// one part and refs that keep naming their element. jsdom lays nothing out, so every element
// counts as shown and an element's text is its textContent.

import { afterEach, beforeEach, describe, expect, test } from "vitest";
import source from "../../src-tauri/src/preview_page.js?raw";

type Read = { url: string; title: string; text: string; length: number; items: string[]; error?: string };
type Page = {
  read(max: number, selector?: string | null): Read;
  find(t: { ref?: number; selector?: string }): Element;
};

function script(): Page {
  return (0, eval)(source) as Page;
}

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
  delete (window as { __hiveRefs?: unknown }).__hiveRefs;
  document.body.innerHTML = `
    <nav><a href="/">Home</a><button>Menu</button></nav>
    <main id="main"><p>Body text</p><button>Save</button><input aria-label="Name"></main>`;
});

afterEach(() => {
  Element.prototype.getClientRects = rects;
  if (inner) Object.defineProperty(HTMLElement.prototype, "innerText", inner);
  else delete (HTMLElement.prototype as { innerText?: unknown }).innerText;
});

describe("read_page in the page", () => {
  test("a whole read lists every link, button and field", () => {
    const read = script().read(1_000_000, null);
    expect(read.items).toEqual(['[1] link "Home" -> /', '[2] button "Menu"', '[3] button "Save"', '[4] field text "Name"']);
    expect(read.text).toContain("Body text");
  });

  test("a read of one part gives that part's text and its own items only", () => {
    const read = script().read(1_000_000, "#main");
    expect(read.text).toContain("Body text");
    expect(read.text).not.toContain("Home");
    // The first read of the page: its refs start at 1.
    expect(read.items).toEqual(['[1] button "Save"', '[2] field text "Name"']);
  });

  test("a ref keeps naming its element after a read of another part", () => {
    const page = script();
    page.read(1_000_000, null);
    const part = page.read(1_000_000, "#main");
    // Save was ref 3 in the whole read, and stays 3.
    expect(part.items[0]).toBe('[3] button "Save"');
    // Ref 1, from the first read, still names Home and not Save.
    expect(page.find({ ref: 1 }).textContent).toBe("Home");
  });

  test("a selector that matches nothing, or is not one, says so", () => {
    expect(script().read(1_000_000, "#gone").error).toBe("nothing matches #gone");
    expect(script().read(1_000_000, "[[").error).toBe("not a CSS selector: [[");
  });

  test("review finding 3: a ref whose element left the page is let go, and says it is gone", () => {
    const page = script();
    page.read(1_000_000, null);
    document.body.innerHTML = `<main><button>Fresh</button></main>`;
    const read = page.read(1_000_000, null);
    expect(read.items).toEqual(['[5] button "Fresh"']);
    const kept = (window as unknown as { __hiveRefs: (Element | null)[] }).__hiveRefs;
    expect(kept.filter((e) => e !== null)).toHaveLength(1);
    expect(() => page.find({ ref: 1 })).toThrow("ref 1 is gone");
  });

  test("review finding 6: a read hands over no more text than asked, and the text's whole length", () => {
    const read = script().read(4, null);
    expect(read.text).toHaveLength(4);
    expect(read.length).toBeGreaterThan(4);
  });
});
