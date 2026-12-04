// Phase 7b.4, searching a session (enhancement session-search): Ctrl+F opens a bar above the
// composer that searches everything core has read of the session, not only the rows drawn; the
// newest match shows first, Enter and Shift+Enter step round them, and a match far above loads
// the page that holds it. Esc closes the bar before the sheet and before it would stop a turn or
// leave the session. WebView2's own find bar never opens, and the terminal keeps Ctrl+F.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { FIND_AFTER_MS } from "./chat/Search";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { forgetScreens, type Screen, setScreenMaker } from "./terminal/terminals";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

// jsdom scrolls nothing: an element's scroll position stays 0 and `scrollTo` fires no scroll
// event, so the chat's list never learns of a jump. Here an element keeps the position it is
// scrolled to and says so, as a browser does, so a jump to a match shows its row.
const scrollTop = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTop");
const scrollTo = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTo");
const tops = new WeakMap<Element, number>();
beforeAll(() => {
  Object.defineProperty(Element.prototype, "scrollTop", {
    configurable: true,
    get(this: Element) {
      return tops.get(this) ?? 0;
    },
    set(this: Element, top: number) {
      tops.set(this, Math.max(0, top));
    },
  });
  Object.defineProperty(Element.prototype, "scrollTo", {
    configurable: true,
    value(this: Element, options?: ScrollToOptions) {
      if (options?.top !== undefined) this.scrollTop = options.top;
      this.dispatchEvent(new Event("scroll"));
    },
  });
});
afterAll(() => {
  if (scrollTop) Object.defineProperty(Element.prototype, "scrollTop", scrollTop);
  if (scrollTo) Object.defineProperty(Element.prototype, "scrollTo", scrollTo);
  else delete (Element.prototype as { scrollTo?: unknown }).scrollTo;
});

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

const tile = findTile;
const ctrlF = (target: Element | Window = window) => fireEvent.keyDown(target, { key: "f", ctrlKey: true });

async function openAtlas() {
  render(<App />);
  fireEvent.click(await tile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

/** Types into the bar and waits for the search to run. */
async function find(words: string) {
  const input = screen.getByRole("searchbox", { name: "Search this session" });
  fireEvent.change(input, { target: { value: words } });
  await waitFor(() => expect(useHive.getState().search?.query).toBe(words), { timeout: FIND_AFTER_MS + 1000 });
  await waitFor(() => expect(fake.calls).toContain(`search atlas-s0 ${words}`));
  return input;
}

const count = () => within(screen.getByRole("search")).getByRole("status").textContent;
const current = (conversation: HTMLElement) => conversation.querySelector(".chat-line.search-current")?.getAttribute("data-key");

describe("Ctrl+F in a session", () => {
  test("opens the bar above the composer, focused; the newest match shows first and Enter steps round", async () => {
    const conversation = await openAtlas();
    expect(ctrlF()).toBe(false);
    const input = screen.getByRole("searchbox", { name: "Search this session" });
    expect(document.activeElement).toBe(input);
    // Above the composer.
    const composer = screen.getByRole("textbox", { name: /message/i });
    expect(input.compareDocumentPosition(composer) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    await find("prompt 11");
    await waitFor(() => expect(count()).toBe("5 of 5"));
    expect(current(conversation)).toBe("line:atlas-s0-p118");
    expect(within(screen.getByRole("search")).getByLabelText("This match").textContent).toBe("Prompt 118 in atlas-s0");
    expect(conversation.querySelectorAll(".chat-line.search-found").length).toBe(4);
    fireEvent.keyDown(input, { key: "Enter" });
    expect(count()).toBe("1 of 5");
    expect(current(conversation)).toBe("line:atlas-s0-p110");
    fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
    expect(count()).toBe("5 of 5");
    fireEvent.click(screen.getByRole("button", { name: "Previous match" }));
    expect(current(conversation)).toBe("line:atlas-s0-p116");
    fireEvent.click(screen.getByRole("button", { name: "Next match" }));
    expect(current(conversation)).toBe("line:atlas-s0-p118");
    // The file's heaviest test, about 2.6 s alone, all rendering work and no race: under the
    // pipeline's load it passed 15 s (pipeline #967, 2026-12-04), so it has 30 s. A hang still fails.
  }, 30_000);

  test("searches what is not drawn: a match far above loads the page that holds it", async () => {
    const conversation = await openAtlas();
    // The newest page only: prompt 4 is not loaded.
    expect(conversation.querySelector('[data-key="line:atlas-s0-p4"]')).toBeNull();
    ctrlF();
    await find("Prompt 4 in");
    await waitFor(() => expect(count()).toBe("1 of 1"));
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("backTo atlas-s0 4000 "))).toBe(true));
    await waitFor(() => expect(current(conversation)).toBe("line:atlas-s0-p4"));
    // With a little above it, and the rows between.
    expect(conversation.querySelector('[data-key="line:atlas-s0-p0"]')).not.toBeNull();
    expect(conversation.querySelector('[data-key="reply:atlas-s0-r69"]')).not.toBeNull();
  });

  test("a match loaded already loads nothing more; no match says so", async () => {
    await openAtlas();
    ctrlF();
    await find("Prompt 118");
    await waitFor(() => expect(count()).toBe("1 of 1"));
    expect(fake.calls.some((c) => c.startsWith("backTo"))).toBe(false);
    await find("nothing like this");
    await waitFor(() => expect(count()).toBe("No matches"));
    expect(screen.getByRole("button", { name: "Next match" })).toHaveProperty("disabled", true);
  });

  test("a session that grows is searched again, the match shown kept", async () => {
    await openAtlas();
    ctrlF();
    await find("prompt 11");
    await waitFor(() => expect(count()).toBe("5 of 5"));
    act(() => fake.live.reply("atlas-s0", "About prompt 11 once more."));
    await waitFor(() => expect(count()).toBe("5 of 6"), { timeout: 2000 });
    // Loading pages above changes nothing found, so it searches nothing again.
    const searches = fake.calls.filter((c) => c.startsWith("search")).length;
    await act(() => useHive.getState().earlier("atlas-s0"));
    await new Promise((r) => setTimeout(r, 700));
    expect(fake.calls.filter((c) => c.startsWith("search")).length).toBe(searches);
  });

  test("Enter before the search has run searches at once", async () => {
    await openAtlas();
    ctrlF();
    const input = screen.getByRole("searchbox", { name: "Search this session" });
    fireEvent.change(input, { target: { value: "prompt 11" } });
    fireEvent.keyDown(input, { key: "Enter" });
    // At once, not when the pause after typing runs out; and once.
    expect(fake.calls).toContain("search atlas-s0 prompt 11");
    await waitFor(() => expect(count()).toBe("5 of 5"));
    await new Promise((r) => setTimeout(r, FIND_AFTER_MS + 100));
    expect(fake.calls.filter((c) => c === "search atlas-s0 prompt 11")).toHaveLength(1);
  });

  test("an answer to words since changed is dropped", async () => {
    await openAtlas();
    ctrlF();
    let release!: () => void;
    const slow = new Promise<void>((r) => (release = r));
    const search = fake.search.bind(fake);
    fake.search = async (session, query) => {
      const answer = await search(session, query);
      if (query === "prompt 1") await slow;
      return answer;
    };
    const first = useHive.getState().findText("prompt 1");
    await act(() => useHive.getState().findText("prompt 11"));
    expect(count()).toBe("5 of 5");
    release();
    await act(() => first);
    expect(count()).toBe("5 of 5");
    expect(useHive.getState().search?.query).toBe("prompt 11");
  });

  test("Esc closes the bar, and only then goes back; Ctrl+F again takes the focus back", async () => {
    await openAtlas();
    ctrlF();
    const input = await find("prompt");
    input.blur();
    ctrlF();
    expect(document.activeElement).toBe(screen.getByRole("searchbox", { name: "Search this session" }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("search")).toBeNull();
    expect(useHive.getState().view.kind).toBe("session");
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(useHive.getState().view.kind).toBe("hive"));
  });

  test("Esc closes the bar before the sheet over the conversation", async () => {
    await openAtlas();
    act(() => useHive.getState().openSheet({ session: "atlas-s0", kind: "calls", view: "table" }));
    ctrlF();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("search")).toBeNull();
    expect(useHive.getState().sheet).not.toBeNull();
  });

  test("a move to another session closes the bar", async () => {
    await openAtlas();
    ctrlF();
    const rail = screen.getByRole("navigation", { name: "Projects" });
    fireEvent.click(within(rail).getByRole("button", { name: /^beacon\b/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "beacon-s0" }));
    expect(useHive.getState().search).toBeNull();
    expect(screen.queryByRole("search")).toBeNull();
  });
});

describe("Ctrl+F elsewhere", () => {
  test("never opens WebView2's find bar, and opens no search outside a session", async () => {
    render(<App />);
    await tile("atlas");
    expect(ctrlF()).toBe(false);
    expect(useHive.getState().search).toBeNull();
  });

  test("typed in the terminal goes to the shell", async () => {
    /** The terminal's screen as xterm 6 handles a key: one it takes is cancelled at the screen. */
    class XtermLike implements Screen {
      readonly element = document.createElement("div");
      readonly input = document.createElement("textarea");
      readonly cols = 100;
      readonly rows = 20;
      shell: string[] = [];
      private key: ((event: KeyboardEvent) => boolean) | null = null;
      constructor() {
        this.element.className = "terminal-screen";
        this.element.append(this.input);
        this.input.addEventListener("keydown", (e) => {
          if (this.key?.(e) === false) return;
          this.shell.push(e.key);
          e.preventDefault();
          e.stopPropagation();
        });
      }
      show() {
        return true;
      }
      fit() {
        return false;
      }
      write(_data: Uint8Array | string, done?: () => void) {
        done?.();
      }
      onData() {}
      onKey(handler: (event: KeyboardEvent) => boolean) {
        this.key = handler;
      }
      selection() {
        return "";
      }
      clearSelection() {}
      focus() {}
      refresh() {}
      dispose() {}
    }
    forgetScreens();
    const shown: XtermLike[] = [];
    setScreenMaker(async () => {
      const made = new XtermLike();
      shown.push(made);
      return made;
    });
    await openAtlas();
    const dock = screen.getByRole("region", { name: "Terminal" });
    fireEvent.click(within(dock).getByRole("button", { name: /Terminal/ }));
    fireEvent.click(await within(dock).findByRole("button", { name: "Start terminal" }));
    await waitFor(() => expect(shown).toHaveLength(1));
    ctrlF(shown[0]!.input);
    expect(shown[0]!.shell).toEqual(["f"]);
    expect(useHive.getState().search).toBeNull();
  });
});
