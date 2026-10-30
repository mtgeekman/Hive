// Phase 7b.5's code review (2026-10-27): each test names the finding it pins. Written before the
// fixes, and seen failing on the code as it was.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { READ_GROUND } from "./chat/look";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";
// Through Vite, as text: the project has no Node types (a node:fs import passed only where a
// stray @types/node sat in a folder above the repository, and failed in CI).
import theme from "./theme.css?raw";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const key = (name: string) => `E:\\dev\\${name}`;
const pane = () => screen.queryByRole("region", { name: "Preview" });

/** atlas's session with the preview pane open on a kept address. */
async function paneOn(address = "http://localhost:3000/") {
  fake.settingsState = { ...fake.settingsState, previews: { [key("atlas")]: address } };
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  fireEvent.click(await screen.findByRole("button", { name: "Preview" }));
  await waitFor(() => expect(pane()).not.toBeNull());
}

describe("RV2: the pane's show and hide land in the order sent", () => {
  test("a hide sent while the first show is still on its way leaves the page hidden", async () => {
    let release!: () => void;
    const slow = new Promise<void>((resolve) => (release = resolve));
    const show = fake.previewShow.bind(fake);
    fake.previewShow = async (project, tab, url, at, go) => {
      await slow;
      return show(project, tab, url, at, go);
    };
    await paneOn();
    // Closed before the first show (which makes the page) has answered.
    fireEvent.click(within(pane()!).getByRole("button", { name: "Close the preview" }));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });
    release();
    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(fake.preview.shown).toBe(false);
  });
});

describe("RV3 and RV8: the page follows the surface's rectangle", () => {
  let rect = { left: 600, top: 80, width: 400, height: 500 };
  beforeEach(() => {
    rect = { left: 600, top: 80, width: 400, height: 500 };
    const real = HTMLElement.prototype.getBoundingClientRect;
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (!this.classList.contains("preview-surface")) return real.call(this);
      const { left, top, width, height } = rect;
      return { left, top, width, height, x: left, y: top, right: left + width, bottom: top + height, toJSON: () => ({}) } as DOMRect;
    });
  });
  const places = () => fake.calls.filter((c) => c.startsWith("previewPlace"));
  const frames = () => act(async () => void (await new Promise((r) => setTimeout(r, 120))));

  test("RV3: a move with no change of size places the page again", async () => {
    await paneOn();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    await frames();
    const before = places().length;
    rect = { ...rect, left: 520 };
    await frames();
    expect(places().slice(before)).toContain("previewPlace 520,80,400,500");
  });

  test("RV8: a window resize that leaves the rectangle as it was sends nothing", async () => {
    await paneOn();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    await frames();
    const before = places().length;
    act(() => void window.dispatchEvent(new Event("resize")));
    await frames();
    expect(places().length).toBe(before);
  });
});

describe("RV4: a load event is kept only for the project whose page shows", () => {
  test("a late event after a switch to a project with no address keeps nothing for it", async () => {
    await paneOn();
    await waitFor(() => expect(fake.preview.shown).toBe(true));
    act(() => useHive.getState().openProject(key("cinder")));
    await waitFor(() => expect(fake.preview.shown).toBe(false));
    act(() => fake.emitPreviewUrl("http://localhost:3000/redirected"));
    await act(async () => {});
    expect(fake.keptUrl(key("cinder"))).toBeUndefined();
    expect(fake.calls.filter((c) => c.startsWith(`previewOpenTab ${key("cinder")}`) || c.startsWith(`previewTabUrl ${key("cinder")}`))).toEqual([]);
  });
});

describe("RV5: a choice the shell refuses is not shown as chosen", () => {
  test("the background goes back to what core kept", async () => {
    fake.settingsState = { ...fake.settingsState, chatGround: "#171717" };
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    const conversation = await screen.findByRole("region", { name: "Conversation" });
    await waitFor(() => expect(conversation.style.getPropertyValue("--chat-ground")).toBe("#171717"));
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    fake.setChatGround = async () => {
      throw "#zzzzzz is not a colour written as #rrggbb";
    };
    fireEvent.click(await screen.findByRole("radio", { name: "Slate" }));
    await waitFor(() => expect(useHive.getState().error).toContain("not a colour"));
    await waitFor(() => expect(useHive.getState().settings?.chatGround).toBe("#171717"));
    expect(conversation.style.getPropertyValue("--chat-ground")).toBe("#171717");
  });

  test("a change core kept for the run but could not save stays shown", async () => {
    render(<App />);
    await findTile("atlas");
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    const set = fake.setChatGround.bind(fake);
    fake.setChatGround = async (colour) => {
      await set(colour); // core keeps it for this run
      throw "the background holds until Hive closes, but was not saved: denied";
    };
    fireEvent.click(await screen.findByRole("radio", { name: "Slate" }));
    await waitFor(() => expect(useHive.getState().error).toContain("was not saved"));
    await act(async () => {});
    expect(useHive.getState().settings?.chatGround).toBe("#141a21");
  });
});

describe("RV6: the Hive view's menus close when it stops showing", () => {
  test("the field's menu is gone after leaving through the home rail and coming back", async () => {
    render(<App />);
    await findTile("atlas");
    const field = screen.getByLabelText("Projects", { selector: ".field" });
    fireEvent.contextMenu(field, { clientX: 300, clientY: 200 });
    expect(screen.queryByRole("menu", { name: "Projects view" })).not.toBeNull();
    const rail = screen.getByRole("navigation", { name: "Projects" });
    fireEvent.click(within(rail).getByRole("button", { name: /^cinder\b/ }));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    act(() => useHive.getState().back());
    await findTile("atlas");
    expect(screen.queryByRole("menu", { name: "Projects view" })).toBeNull();
  });
});

describe("RV7: the settings page closes when the view changes under it", () => {
  test("a session picked with Ctrl K from Settings shows, with Settings closed", async () => {
    render(<App />);
    await findTile("atlas");
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    await screen.findByRole("dialog", { name: "Settings" });
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const input = screen.getByLabelText("Search projects and sessions");
    fireEvent.change(input, { target: { value: "kestrel" } });
    fireEvent.keyDown(input, { key: "Enter" });
    act(() => useHive.getState().openProject(key("cinder")));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
    expect(useHive.getState().settingsOpen).toBe(false);
  });
});

// A guard, not a red test: the two agree today, and this keeps them so.
describe("RV9: Hive's own conversation ground is the app's ground", () => {
  test("READ_GROUND is theme.css's --ground", () => {
    const ground = /--ground:\s*(#[0-9a-fA-F]{6})/.exec(theme)?.[1];
    expect(ground?.toLowerCase()).toBe(READ_GROUND);
  });
});
