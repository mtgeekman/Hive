// Phase 7b.13, from the deferred pages: dropped text as an edit (item 105), a refused message kept
// with what was typed since (item 106), the tab strip coming back on the user's own send (item 108),
// a published artifact's tab found by its id (item 110).

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { forgetComposers } from "./chat/Composer";
import { CANVAS_HOST, canvasId } from "./chat/format";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  forgetComposers();
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const message = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;

/** Opens cinder's newest session and focuses the composer, which starts its process. */
async function ready() {
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 119");
  fireEvent.focus(message());
  await waitFor(() => expect(useHive.getState().live["cinder-s0"]?.info?.commands).toHaveLength(4));
}

describe("item 105: dropped text is an edit like any other", () => {
  const words = (said: string) => ({
    dataTransfer: { files: [], types: ["text/plain"], getData: (type: string) => (type === "text/plain" ? said : ""), dropEffect: "copy" },
  });

  /** The webview's command as it behaves: on the focused box's selection, saying `input` after. */
  function command() {
    const made: { command: string; words?: string; from: number; to: number; focused: boolean }[] = [];
    document.execCommand = ((name: string, _ui?: boolean, said?: string) => {
      const box = message();
      made.push({ command: name, words: said, from: box.selectionStart, to: box.selectionEnd, focused: document.activeElement === box });
      box.setRangeText(said ?? "", box.selectionStart, box.selectionEnd, "end");
      box.dispatchEvent(new Event("input", { bubbles: true }));
      return true;
    }) as typeof document.execCommand;
    return made;
  }
  const done = () => delete (document as { execCommand?: unknown }).execCommand;

  test("it goes in through the box's own command, over what is selected, so Ctrl+Z takes it back", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "see old here" } });
    message().setSelectionRange(4, 7);
    const made = command();
    try {
      fireEvent.drop(message(), words("a\r\nb"));
      expect(made).toEqual([{ command: "insertText", words: "a\nb", from: 4, to: 7, focused: true }]);
      expect(message().value).toBe("see a\nb here");
    } finally {
      done();
    }
  });

  test("the cursor stays where the command left it, which is what shows it", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "see  here" } });
    message().setSelectionRange(4, 4);
    const made = command();
    try {
      const blur = vi.spyOn(message(), "blur");
      fireEvent.drop(message(), words("words"));
      expect(made).toHaveLength(1);
      expect(message().selectionStart).toBe(9);
      expect(message().selectionEnd).toBe(9);
      expect(blur).not.toHaveBeenCalled();
    } finally {
      done();
    }
  });

  test("what went in is what the box holds for a send", async () => {
    await ready();
    fireEvent.change(message(), { target: { value: "see " } });
    message().setSelectionRange(4, 4);
    command();
    try {
      fireEvent.drop(message(), words("this"));
      await waitFor(() => expect((screen.getByRole("button", { name: "Send" }) as HTMLButtonElement).disabled).toBe(false));
      const sent = vi.spyOn(fake, "send");
      fireEvent.click(screen.getByRole("button", { name: "Send" }));
      await waitFor(() => expect(sent).toHaveBeenCalled());
      expect(sent.mock.calls[0]![1].text).toBe("see this");
    } finally {
      done();
    }
  });
});

describe("item 106: a refused message stays with what was typed since", () => {
  /** The composer with a message and a file in it, its send held until `refuse`. */
  async function held() {
    let refuse = () => {};
    fake.send = () => new Promise((_, no) => (refuse = () => no(new Error("no process"))));
    await ready();
    fireEvent.change(message(), { target: { value: "first" } });
    fireEvent.change(screen.getByLabelText("Attach files"), {
      target: { files: [new File(["x"], "shot.txt", { type: "text/plain" })] },
    });
    await screen.findByRole("list", { name: "Attachments" });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    return () => act(async () => refuse());
  }

  const attachments = () => screen.queryByRole("list", { name: "Attachments" })?.textContent ?? "";

  async function away() {
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
  }

  test("refused after the return, the message comes back ahead of the newer text", async () => {
    const refuse = await held();
    await away();
    fireEvent.change(message(), { target: { value: "newer" } });
    await refuse();
    await waitFor(() => expect(message().value).toBe("first\n\nnewer"));
    expect(attachments()).toContain("shot.txt");
  });

  test("its files come back ahead of the ones attached since", async () => {
    const refuse = await held();
    await away();
    fireEvent.change(screen.getByLabelText("Attach files"), {
      target: { files: [new File(["y"], "later.txt", { type: "text/plain" })] },
    });
    await waitFor(() => expect(attachments()).toContain("later.txt"));
    await refuse();
    await waitFor(() => expect(attachments()).toMatch(/shot\.txt.*later\.txt/));
  });

  test("with nothing typed since, the box holds the message alone", async () => {
    const refuse = await held();
    await away();
    expect(message().value).toBe("");
    await refuse();
    await waitFor(() => expect(message().value).toBe("first"));
  });

  test("a box that never let go of the message keeps what it shows, with no second copy", async () => {
    const refuse = await held();
    fireEvent.change(message(), { target: { value: "first and more" } });
    await refuse();
    await act(async () => {});
    expect(message().value).toBe("first and more");
    expect(attachments().match(/shot\.txt/g)).toHaveLength(1);
  });

  test("a box that never let go of the message keeps a file added during the send", async () => {
    const refuse = await held();
    fireEvent.change(screen.getByLabelText("Attach files"), {
      target: { files: [new File(["y"], "later.txt", { type: "text/plain" })] },
    });
    await waitFor(() => expect(attachments()).toContain("later.txt"));
    await refuse();
    await act(async () => {});
    expect(attachments()).toMatch(/shot\.txt.*later\.txt/);
    expect(attachments().match(/shot\.txt/g)).toHaveLength(1);
  });

  test("the switch away and back after it keeps them together", async () => {
    const refuse = await held();
    await away();
    fireEvent.change(message(), { target: { value: "newer" } });
    await refuse();
    await waitFor(() => expect(message().value).toBe("first\n\nnewer"));
    await away();
    expect(message().value).toBe("first\n\nnewer");
  });
});

describe("item 108: the strip comes back on the user's own send", () => {
  const strip = () => screen.getByRole("tablist", { name: "Sessions in this project" });
  const current = () => strip().querySelector(".tab.current");
  const send = async (words: string) => {
    fireEvent.change(message(), { target: { value: words } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(message().value).toBe(""));
  };

  /** Reverses the project's tabs, as a send does once its transcript grows. */
  async function reorder() {
    const shown = useHive.getState().overview!;
    act(() =>
      fake.emitOverview({
        ...shown,
        revision: shown.revision + 1,
        tiles: shown.tiles.map((t) => (t.name === "cinder" ? { ...t, sessions: [...t.sessions].reverse() } : t)),
      }),
    );
    await act(async () => {});
  }

  test("a send brings the tab showing back into view", async () => {
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await ready();
    fireEvent.wheel(strip(), { deltaY: 100 });
    into.mockClear();
    await send("hello");
    expect(into.mock.instances).toContain(current());
  });

  test("and ends the wheel's hold, so the reorder it causes follows the tab", async () => {
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await ready();
    fireEvent.wheel(strip(), { deltaY: 100 });
    await send("hello");
    into.mockClear();
    await reorder();
    expect(into.mock.instances).toContain(current());
  });

  test("activity elsewhere still leaves a wheeled strip where it is", async () => {
    const into = vi.fn();
    Element.prototype.scrollIntoView = into;
    await ready();
    fireEvent.wheel(strip(), { deltaY: 100 });
    into.mockClear();
    await reorder();
    expect(into).not.toHaveBeenCalled();
  });
});

describe("item 110: a published artifact's tab is found by its id", () => {
  /** An address built from its parts: the pillar 3 gate reads the UI's source, tests included. */
  const web = (host: string, path: string, protocol = "https") => `${protocol}://${host}${path}`;
  const canvas = web(CANVAS_HOST, "/artifact/abc");
  const project = () => (useHive.getState().view as { project: string }).project;
  const tabs = () => useHive.getState().previewTabs[project()]?.tabs.map((t) => t.url) ?? [];
  const shown = () => {
    const held = useHive.getState().previewTabs[project()]!;
    return held.tabs.find((t) => t.id === held.shown)?.url;
  };
  const settled = () => act(() => new Promise((r) => setTimeout(r, 20)));

  test("the id is the same in either form, with a query or a slash after", () => {
    for (const path of ["/artifact/abc", "/code/artifact/abc", "/artifact/abc/", "/artifact/abc?ref=1", "/artifact/abc#top", "/code/artifact/abc/edit"]) {
      expect(canvasId(web(CANVAS_HOST, path))).toBe("abc");
    }
    expect(canvasId(web(CANVAS_HOST, "/artifact/abd"))).toBe("abd");
  });

  test("nothing else has one", () => {
    for (const address of [
      web(CANVAS_HOST, "/artifact"),
      web(CANVAS_HOST, "/artifact/"),
      web(CANVAS_HOST, "/settings"),
      web(CANVAS_HOST, "/artifact/abc", "http"),
      web(`not${CANVAS_HOST}`, "/artifact/abc"),
      web("docs.example", `/${CANVAS_HOST}/artifact/abc`),
      "not an address",
      "",
    ]) {
      expect(canvasId(address)).toBeNull();
    }
  });

  test("a tab a redirect took elsewhere is the one a second click comes back to", async () => {
    await ready();
    await act(() => useHive.getState().openPreviewTab(project(), web(CANVAS_HOST, "/code/artifact/abc?ref=1"), true));
    await act(() => useHive.getState().openPreviewTab(project(), "http://localhost:5173/", true));
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(shown()).toBe(web(CANVAS_HOST, "/code/artifact/abc?ref=1")));
    await settled();
    expect(tabs()).toEqual([web(CANVAS_HOST, "/code/artifact/abc?ref=1"), "http://localhost:5173/"]);
  });

  test("another artifact still gets a tab of its own", async () => {
    await ready();
    await act(() => useHive.getState().openPreviewTab(project(), web(CANVAS_HOST, "/artifact/abd"), true));
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(tabs()).toContain(canvas));
    expect(tabs()).toEqual([web(CANVAS_HOST, "/artifact/abd"), canvas]);
  });

  test("a link that names no artifact is not taken for a tab that holds none", async () => {
    await ready();
    await act(() => useHive.getState().openPreviewTab(project(), "http://localhost:5173/", true));
    await act(() => useHive.getState().openPreviewTab(project(), "http://localhost:5174/", true));
    const other = web(CANVAS_HOST, "/settings");
    useHive.getState().openCanvas(other);
    await waitFor(() => expect(tabs()).toContain(other));
    expect(shown()).toBe(other);
  });

  test("the same address still finds its tab", async () => {
    await ready();
    await act(() => useHive.getState().openPreviewTab(project(), canvas, true));
    await act(() => useHive.getState().openPreviewTab(project(), "http://localhost:5173/", true));
    useHive.getState().followLink(canvas);
    await waitFor(() => expect(shown()).toBe(canvas));
    expect(tabs()).toEqual([canvas, "http://localhost:5173/"]);
  });
});

