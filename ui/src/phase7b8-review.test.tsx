// Phase 7b.8's code review: each test names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { forgetComposers } from "./chat/Composer";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { previewIsOpen, useHive } from "./store";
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
    expect(previewIsOpen(useHive.getState())).toBe(false);
    act(() => fake.emitSwitchTab(atlas, second));
    await waitFor(() => expect(previewIsOpen(useHive.getState())).toBe(true));
    await waitFor(() => expect(selected()).toBe("localhost:4000"));
  });

  test("close_tab of the project's last tab closes its pane, and of another tab does not", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    await waitFor(() => expect(labels()).toHaveLength(2));
    const [first, second] = useHive.getState().previewTabs[atlas]!.tabs;
    act(() => fake.emitCloseTab(atlas, first!.id));
    await waitFor(() => expect(labels()).toEqual(["localhost:4000"]));
    expect(previewIsOpen(useHive.getState())).toBe(true);
    act(() => fake.emitCloseTab(atlas, second!.id));
    await waitFor(() => expect(previewIsOpen(useHive.getState())).toBe(false));
  });

  test("another project's last tab closing leaves this pane open", async () => {
    await paneWith(["http://localhost:3000/"]);
    await waitFor(() => expect(labels()).toHaveLength(1));
    act(() => fake.emitCloseTab("E:\\dev\\beacon", 1234));
    await act(async () => {});
    expect(previewIsOpen(useHive.getState())).toBe(true);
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

describe("RR4 and RR6: what happens to the box around a send", () => {
  async function composerOn() {
    forgetComposers();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    const picker = screen.getByLabelText("Attach files");
    fireEvent.change(picker, { target: { files: [new File(["hello"], "shot.txt", { type: "text/plain" })] } });
    await screen.findByRole("list", { name: "Attachments" });
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "first" } });
  }
  async function go(name: RegExp, session: string) {
    fireEvent.click(screen.getByRole("tab", { name }));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session }));
  }
  const message = () => (screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value;
  const attachments = () => screen.queryByRole("list", { name: "Attachments" });

  test("RR4: typing during a send does not keep the message for a return", async () => {
    let land = () => {};
    const send = fake.send.bind(fake);
    fake.send = async (...args) => {
      await new Promise<void>((r) => (land = r));
      return send(...args);
    };
    await composerOn();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "first and more" } });
    await go(/cinder session 2/, "cinder-s1");
    await go(/cinder session 1/, "cinder-s0");
    expect(message()).not.toContain("first");
    expect(attachments()).toBeNull();
    await act(async () => land());
  });

  test("RR4: a file added during a send does not keep the one on its way", async () => {
    let land = () => {};
    const send = fake.send.bind(fake);
    fake.send = async (...args) => {
      await new Promise<void>((r) => (land = r));
      return send(...args);
    };
    await composerOn();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    const picker = screen.getByLabelText("Attach files");
    fireEvent.change(picker, { target: { files: [new File(["more"], "late.txt", { type: "text/plain" })] } });
    await within(attachments()!).findByText(/late\.txt/);
    await go(/cinder session 2/, "cinder-s1");
    await go(/cinder session 1/, "cinder-s0");
    expect(attachments()?.textContent ?? "").not.toContain("shot.txt");
    await act(async () => land());
  });

  test("RR6: refused after the return, the message comes back to the box showing", async () => {
    let refuse = () => {};
    fake.send = () => new Promise((_, no) => (refuse = () => no(new Error("no process"))));
    await composerOn();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await go(/cinder session 2/, "cinder-s1");
    await go(/cinder session 1/, "cinder-s0");
    expect(message()).toBe("");
    await act(async () => refuse());
    await waitFor(() => expect(message()).toBe("first"));
    expect(attachments()!.textContent).toContain("shot.txt");
  });

  test("RR6: refused with the user there, what they typed during the send stays", async () => {
    let refuse = () => {};
    fake.send = () => new Promise((_, no) => (refuse = () => no(new Error("no process"))));
    await composerOn();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "first and more" } });
    await act(async () => refuse());
    await act(async () => {});
    expect(message()).toBe("first and more");
  });

  test("RR6, changed by 7b.13's item 106: refused after the return, what was typed since stays, behind the message", async () => {
    let refuse = () => {};
    fake.send = () => new Promise((_, no) => (refuse = () => no(new Error("no process"))));
    await composerOn();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await go(/cinder session 2/, "cinder-s1");
    await go(/cinder session 1/, "cinder-s0");
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "newer" } });
    await act(async () => refuse());
    await act(async () => {});
    expect(message()).toBe("first\n\nnewer");
  });
});

describe("RR1: saving a tab's address", () => {
  const url = () => useHive.getState().previewTabs[atlas]!.tabs[0]!.url;
  const shows = () => fake.calls.filter((c) => c.startsWith("previewShow"));
  const saves = () => fake.calls.filter((c) => c.startsWith("previewTabUrl"));

  /** Each save done in core at once, its answer slow to land; `land` lets the oldest land. */
  function slowAnswers() {
    const lands: (() => void)[] = [];
    const save = fake.previewTabUrl.bind(fake);
    fake.previewTabUrl = async (...args) => {
      const answer = await save(...args);
      await new Promise<void>((r) => lands.push(r));
      return answer;
    };
    return async () => {
      await act(async () => lands.shift()?.());
      await act(async () => {});
    };
  }

  test("a redirect while the first save is on its way never takes the page back, and later links keep", async () => {
    await paneWith(["http://localhost:3000/"]);
    await waitFor(() => expect(shows()).toHaveLength(1));
    const land = slowAnswers();
    goTo("http://localhost:4000/");
    await waitFor(() => expect(shows()).toContain("previewShow http://localhost:4000/"));
    await act(async () => {});
    act(() => fake.emitPreviewUrl("http://localhost:4000/login", atlas, "http://localhost:4000/"));
    await waitFor(() => expect(url()).toBe("http://localhost:4000/login"));
    await land();
    expect(url()).toBe("http://localhost:4000/login");
    await land();
    await land();
    expect(url()).toBe("http://localhost:4000/login");
    expect(shows().filter((c) => c === "previewShow http://localhost:4000/")).toHaveLength(1);
    expect(fake.keptUrl(atlas)).toBe("http://localhost:4000/login");
    // The wait for a load is not left behind: a link followed is kept.
    act(() => fake.emitPreviewUrl("http://localhost:4000/next", atlas, null));
    await waitFor(() => expect(url()).toBe("http://localhost:4000/next"));
    await land();
    await waitFor(() => expect(fake.keptUrl(atlas)).toBe("http://localhost:4000/next"));
  });

  test("two addresses in a row: core ends on the newest, sent once the first has answered", async () => {
    await paneWith(["http://localhost:3000/"]);
    await waitFor(() => expect(shows()).toHaveLength(1));
    const land = slowAnswers();
    goTo("http://localhost:4000/");
    await waitFor(() => expect(saves()).toHaveLength(1));
    goTo("http://localhost:5000/");
    await act(async () => {});
    expect(saves()).toHaveLength(1);
    expect(url()).toBe("http://localhost:5000/");
    await land();
    await waitFor(() => expect(saves()).toHaveLength(2));
    expect(url()).toBe("http://localhost:5000/");
    await land();
    expect(fake.keptUrl(atlas)).toBe("http://localhost:5000/");
  });

  test("another call's answer, read before the save, does not put the old address back", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    await waitFor(() => expect(shows()).toHaveLength(1));
    let run = () => {};
    const save = fake.previewTabUrl.bind(fake);
    fake.previewTabUrl = async (...args) => {
      await new Promise<void>((r) => (run = r));
      return save(...args);
    };
    goTo("http://localhost:3000/new");
    await waitFor(() => expect(url()).toBe("http://localhost:3000/new"));
    fireEvent.click(within(strip()).getByRole("tab", { name: "localhost:4000" }));
    await waitFor(() => expect(selected()).toBe("localhost:4000"));
    expect(url()).toBe("http://localhost:3000/new");
    await act(async () => run());
    await waitFor(() => expect(fake.keptUrl(atlas)).toBe("http://localhost:4000/"));
    expect(url()).toBe("http://localhost:3000/new");
  });

  test("a save refused because its tab closed meanwhile says nothing", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    await waitFor(() => expect(shows()).toHaveLength(1));
    let run = () => {};
    const save = fake.previewTabUrl.bind(fake);
    fake.previewTabUrl = async (...args) => {
      await new Promise<void>((r) => (run = r));
      return save(...args);
    };
    goTo("http://localhost:3000/new");
    await waitFor(() => expect(saves()).toHaveLength(0));
    await act(async () => {});
    fireEvent.click(within(strip()).getAllByRole("button", { name: /^Close / })[0]!);
    await waitFor(() => expect(labels()).toEqual(["localhost:4000"]));
    await act(async () => run());
    await act(async () => {});
    expect(useHive.getState().error).toBeNull();
  });
});

describe("the third round: a load heard while its tab closes", () => {
  test("says nothing when core refuses its save", async () => {
    await paneWith(["http://localhost:3000/", "http://localhost:4000/"]);
    await waitFor(() => expect(labels()).toHaveLength(2));
    const id = useHive.getState().previewTabs[atlas]!.tabs[1]!.id;
    let land = () => {};
    const close = fake.previewCloseTab.bind(fake);
    fake.previewCloseTab = async (...args) => {
      const answer = await close(...args);
      await new Promise<void>((r) => (land = r));
      return answer;
    };
    fireEvent.click(within(strip()).getByRole("button", { name: "Close localhost:4000" }));
    await waitFor(() => expect(fake.tabsState[atlas]!.tabs).toHaveLength(1));
    // The store still holds the tab, and core no longer does.
    act(() => fake.emitPreviewUrl("http://localhost:4000/late", atlas, null, id));
    await act(async () => {});
    await act(async () => {});
    expect(useHive.getState().error).toBeNull();
    await act(async () => land());
    await waitFor(() => expect(labels()).toEqual(["localhost:3000"]));
  });
});

describe("the review's last check: a stale answer and the pane", () => {
  test("a session's close_tab heard after a newer answer does not close the pane", async () => {
    await paneWith(["http://localhost:3000/"]);
    await waitFor(() => expect(labels()).toHaveLength(1));
    const view = useHive.getState().previewTabs[atlas]!;
    const only = view.tabs[0]!.id;
    // Core has moved on: what the store holds is newer than the event about to land.
    act(() => useHive.setState({ previewTabs: { [atlas]: { ...view, revision: 1000 } } }));
    act(() => fake.emitCloseTab(atlas, only));
    await act(async () => {});
    expect(previewIsOpen(useHive.getState())).toBe(true);
    expect(labels()).toHaveLength(1);
  });

  test("a close's answer overtaken by a newer tab does not close the pane", async () => {
    await paneWith(["http://localhost:3000/"]);
    await waitFor(() => expect(labels()).toHaveLength(1));
    const only = useHive.getState().previewTabs[atlas]!.tabs[0]!.id;
    let land = () => {};
    const close = fake.previewCloseTab.bind(fake);
    fake.previewCloseTab = async (...args) => {
      const answer = await close(...args);
      await new Promise<void>((r) => (land = r));
      return answer;
    };
    fireEvent.click(within(strip()).getByRole("button", { name: "Close localhost:3000" }));
    await waitFor(() => expect(fake.tabsState[atlas]!.tabs).toEqual([]));
    await new Promise((r) => setTimeout(r, 20));
    act(() => fake.emitNewWindow(atlas, only, "http://localhost:6000/"));
    await waitFor(() => expect(labels()).toContain("localhost:6000"));
    await act(async () => land());
    await act(async () => {});
    expect(previewIsOpen(useHive.getState())).toBe(true);
    expect(labels()).toContain("localhost:6000");
  });
});
