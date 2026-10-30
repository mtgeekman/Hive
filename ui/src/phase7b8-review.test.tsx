// Phase 7b.8's code review: each test names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { forgetComposers } from "./chat/Composer";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
const atlas = "E:\\dev\\atlas";

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const pane = () => screen.getByRole("region", { name: "Preview" });
const strip = () => within(pane()).getByRole("tablist", { name: "Preview tabs" });
const labels = () => within(strip()).getAllByRole("tab").map((t) => t.textContent);
const selected = () => within(strip()).getAllByRole("tab").find((t) => t.getAttribute("aria-selected") === "true")?.textContent;

async function paneWith(pages: string[], shown = 0) {
  fake.settingsState = { ...fake.settingsState, previewTabs: pages.length > 0 ? { [atlas]: { pages, shown } } : {} };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
  fireEvent.click(screen.getByRole("button", { name: "Preview" }));
  await waitFor(() => expect(useHive.getState().previewTabs[atlas]).toBeDefined());
}

function goTo(url: string) {
  fireEvent.change(within(pane()).getByRole("textbox", { name: "Address" }), { target: { value: url } });
  fireEvent.click(within(pane()).getByRole("button", { name: "Go" }));
}

describe("F3: a tab change that could not be saved", () => {
  test("still shows, and says why", async () => {
    await paneWith([]);
    fake.tabsUnsaved = "the tabs hold until Hive closes, but were not saved: disk full";
    goTo("http://localhost:3000/");
    await waitFor(() => expect(labels()).toEqual(["localhost:3000"]));
    expect(useHive.getState().error).toContain("disk full");
  });
});

describe("F4: core's answers on the tabs", () => {
  test("an older answer landing after a newer one does not put back the tab that showed", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    await waitFor(() => expect(selected()).toBe("localhost:3000"));
    // A page's load: core answers at once, and the answer is slow to land.
    let land = () => {};
    const url = fake.previewTabUrl.bind(fake);
    fake.previewTabUrl = async (...args) => {
      const answer = await url(...args);
      await new Promise<void>((r) => (land = r));
      return answer;
    };
    act(() => fake.emitPreviewUrl("http://localhost:3000/docs", atlas, null));
    await waitFor(() => expect(fake.keptUrl(atlas)).toBe("http://localhost:3000/docs"));
    // Meanwhile the user goes to the other tab.
    fireEvent.click(within(strip()).getByRole("tab", { name: "localhost:4000" }));
    await waitFor(() => expect(selected()).toBe("localhost:4000"));
    await act(async () => land());
    await act(async () => {});
    expect(selected()).toBe("localhost:4000");
  });

  test("an address core refused is not left in the strip", async () => {
    await paneWith(["http://localhost:3000/"]);
    await waitFor(() => expect(selected()).toBe("localhost:3000"));
    fake.previewTabUrl = () => Promise.reject(new Error("refused"));
    goTo("http://localhost:5000/");
    await waitFor(() => expect(useHive.getState().error).toContain("refused"));
    await waitFor(() => expect(labels()).toEqual(["localhost:3000"]));
  });
});

describe("F7: a session's tab calls and the pane", () => {
  test("switch_tab opens the pane on the tab in the project in view, and not for another project", async () => {
    fake.settingsState = { ...fake.settingsState, previewTabs: { [atlas]: { pages: ["http://localhost:3000/", "http://localhost:4000/"], shown: 0 } } };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    await act(() => useHive.getState().loadPreviewTabs(atlas));
    const second = useHive.getState().previewTabs[atlas]!.tabs[1]!.id;
    act(() => fake.emitSwitchTab("E:\\dev\\beacon", 99));
    expect(useHive.getState().previewOpen).toBe(false);
    act(() => fake.emitSwitchTab(atlas, second));
    await waitFor(() => expect(useHive.getState().previewOpen).toBe(true));
    await waitFor(() => expect(selected()).toBe("localhost:4000"));
  });

  test("close_tab of the project's last tab closes its pane, and of another tab does not", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    await waitFor(() => expect(labels()).toHaveLength(2));
    const [first, second] = useHive.getState().previewTabs[atlas]!.tabs;
    act(() => fake.emitCloseTab(atlas, first!.id));
    await waitFor(() => expect(labels()).toEqual(["localhost:4000"]));
    expect(useHive.getState().previewOpen).toBe(true);
    act(() => fake.emitCloseTab(atlas, second!.id));
    await waitFor(() => expect(useHive.getState().previewOpen).toBe(false));
  });

  test("another project's last tab closing leaves this pane open", async () => {
    await paneWith(["http://localhost:3000/"]);
    await waitFor(() => expect(labels()).toHaveLength(1));
    act(() => fake.emitCloseTab("E:\\dev\\beacon", 1234));
    await act(async () => {});
    expect(useHive.getState().previewOpen).toBe(true);
  });
});

describe("F9: closing a tab", () => {
  test("waits for the show before it, so no page is made for a tab core no longer holds", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    await waitFor(() => expect(fake.preview).toMatchObject({ shown: true, url: "http://localhost:3000/" }));
    let land = () => {};
    const show = fake.previewShow.bind(fake);
    fake.previewShow = async (...args) => {
      await new Promise<void>((r) => (land = r));
      return show(...args);
    };
    fireEvent.click(within(strip()).getByRole("tab", { name: "localhost:4000" }));
    await waitFor(() => expect(selected()).toBe("localhost:4000"));
    const id = useHive.getState().previewTabs[atlas]!.tabs[1]!.id;
    // The show is on its way when the close comes.
    await new Promise((r) => setTimeout(r, 20));
    fireEvent.click(within(strip()).getByRole("button", { name: "Close localhost:4000" }));
    await new Promise((r) => setTimeout(r, 20));
    await act(async () => land());
    await waitFor(() => expect(labels()).toEqual(["localhost:3000"]));
    // The show of the tab that takes its place.
    await new Promise((r) => setTimeout(r, 20));
    await act(async () => land());
    await act(async () => {});
    expect(fake.pages[`${atlas}#${id}`]).toBeUndefined();
  });

  test("a load heard after the close says nothing and keeps nothing", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    await waitFor(() => expect(labels()).toHaveLength(2));
    const id = useHive.getState().previewTabs[atlas]!.tabs[1]!.id;
    fireEvent.click(within(strip()).getByRole("button", { name: "Close localhost:4000" }));
    await waitFor(() => expect(labels()).toEqual(["localhost:3000"]));
    act(() => fake.emitPreviewUrl("http://localhost:4000/late", atlas, null, id));
    await act(async () => {});
    expect(fake.calls.filter((c) => c.startsWith(`previewTabUrl ${atlas} ${id}`))).toEqual([]);
    expect(useHive.getState().error).toBeNull();
  });

  test("a load for a tab the store has not read yet is still kept", async () => {
    fake.settingsState = { ...fake.settingsState, previewTabs: { [atlas]: { pages: ["http://localhost:3000/"], shown: 0 } } };
    render(<App />);
    await findTile("atlas");
    act(() => fake.emitPreviewUrl("http://localhost:3000/docs", atlas, null));
    await waitFor(() => expect(fake.keptUrl(atlas)).toBe("http://localhost:3000/docs"));
  });
});

describe("F6: the session tab's right-click menu", () => {
  /** The pane's surface starts at x 400, in a window 1024 wide; the menu is 140 wide. */
  function layOut() {
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      if (this.classList.contains("preview-surface")) return new DOMRect(400, 100, 500, 500);
      if (this.classList.contains("tab-menu")) return new DOMRect(0, 0, 140, 80);
      return new DOMRect(0, 0, 10, 10);
    });
  }
  const rightClick = (x: number) => fireEvent.contextMenu(screen.getByRole("tab", { name: /atlas session 1/ }), { clientX: x, clientY: 100 });
  const menu = () => screen.getByRole("menu", { name: "Session tab" });

  test("keeps off the preview's page", async () => {
    await paneWith(["http://localhost:3000/"]);
    await screen.findByRole("tab", { name: /atlas session 1/ });
    layOut();
    rightClick(350);
    await waitFor(() => expect(menu().style.left).toBe("254px"));
  });

  test("stays inside the window, and where the pointer was when it fits", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await screen.findByRole("tab", { name: /atlas session 1/ });
    layOut();
    rightClick(1000);
    await waitFor(() => expect(menu().style.left).toBe("878px"));
    fireEvent.keyDown(window, { key: "Escape" });
    rightClick(200);
    await waitFor(() => expect(menu().style.left).toBe("200px"));
  });
});

describe("F8: the commands dialog before the notes are read", () => {
  async function dialog() {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    fireEvent.click(await screen.findByRole("button", { name: "Commands" }));
    return screen.findByRole("dialog", { name: "Commands for atlas" });
  }

  test("says they are being read", async () => {
    fake.notes = () => new Promise(() => {});
    const box = await dialog();
    expect(within(box).getByText(/Reading the notes/)).toBeDefined();
    fireEvent.click(within(box).getByRole("button", { name: /Close/ }));
    expect(screen.queryByRole("dialog", { name: "Commands for atlas" })).toBeNull();
  });

  test("says why when they could not be read", async () => {
    fake.notes = () => Promise.reject(new Error("no such disk"));
    const box = await dialog();
    await within(box).findByText(/Hive could not read the notes: .*no such disk/);
    expect(within(box).queryByRole("button", { name: "Add command" })).toBeNull();
  });
});

describe("F10: a message still on its way", () => {
  async function composerOn() {
    forgetComposers();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    const picker = screen.getByLabelText("Attach files");
    fireEvent.change(picker, { target: { files: [new File(["hello"], "shot.txt", { type: "text/plain" })] } });
    await screen.findByRole("list", { name: "Attachments" });
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "on my way" } });
  }
  async function away() {
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 2/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s1" }));
  }
  async function back() {
    fireEvent.click(screen.getByRole("tab", { name: /cinder session 1/ }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
  }
  const message = () => (screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value;
  const attachments = () => screen.queryByRole("list", { name: "Attachments" });

  test("is not given back on a return before it answers", async () => {
    let land = () => {};
    const send = fake.send.bind(fake);
    fake.send = async (...args) => {
      await new Promise<void>((r) => (land = r));
      return send(...args);
    };
    await composerOn();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await away();
    await back();
    expect(message()).toBe("");
    expect(attachments()).toBeNull();
    await act(async () => land());
    expect(message()).toBe("");
  });

  test("refused while the user is away, it is there on the return", async () => {
    let refuse = () => {};
    fake.send = () => new Promise((_, no) => (refuse = () => no(new Error("no process"))));
    await composerOn();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await away();
    await act(async () => refuse());
    await back();
    expect(message()).toBe("on my way");
    expect(attachments()!.textContent).toContain("shot.txt");
  });

  test("refused with the user there, it stays, and a switch keeps it", async () => {
    fake.send = () => Promise.reject(new Error("no process"));
    await composerOn();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(useHive.getState().error).toContain("no process"));
    expect(message()).toBe("on my way");
    await away();
    await back();
    expect(message()).toBe("on my way");
    expect(attachments()).not.toBeNull();
  });
});
