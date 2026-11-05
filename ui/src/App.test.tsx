import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake, type FakeOptions } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { loaded } from "./test-items";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

function start(options: FakeOptions = {}) {
  fake = createFake({ now: Date.now(), ...options });
  setIpc(fake);
  render(<App />);
}

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

const tile = findTile;
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));

describe("the Hive view", () => {
  test("shows a tile per project and the live count", async () => {
    start();
    expect(await tile("atlas")).toBeDefined();
    expect(screen.getAllByRole("button", { name: /active .* ago|active now/ })).toHaveLength(20);
    expect(screen.getByText("2 live sessions")).toBeDefined();
    expect(within(await tile("atlas")).getByText("1 live")).toBeDefined();
  });

  test("Shift and an arrow key move the focused tile", async () => {
    start();
    const atlas = await tile("atlas");
    atlas.focus();
    fireEvent.keyDown(atlas, { key: "ArrowRight", shiftKey: true });
    await waitFor(() => expect(calls("place")).toEqual(["place E:\\dev\\atlas 1,0"]));
  });

  test("arrow keys move focus to the nearest tile that way", async () => {
    start();
    const atlas = await tile("atlas");
    atlas.focus();
    fireEvent.keyDown(atlas, { key: "ArrowRight" });
    expect(document.activeElement?.getAttribute("aria-label")).toMatch(/^delta-api,/);
  });

  test("dragging a tile onto another cell places it there", async () => {
    start();
    const atlas = await tile("atlas");
    fireEvent.pointerDown(atlas, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(atlas, { pointerId: 1, clientX: 80, clientY: 10 });
    fireEvent.pointerMove(atlas, { pointerId: 1, clientX: 165, clientY: 4 });
    expect(document.querySelector(".ghost")).not.toBeNull();
    fireEvent.pointerUp(atlas, { pointerId: 1, clientX: 165, clientY: 4 });
    await waitFor(() => expect(calls("place")).toEqual(["place E:\\dev\\atlas 1,0"]));
    expect(document.querySelector(".ghost")).toBeNull();
  });

  test("a press that does not move is a click, which opens the project", async () => {
    start();
    const atlas = await tile("atlas");
    fireEvent.pointerDown(atlas, { button: 0, pointerId: 1, clientX: 0, clientY: 0 });
    fireEvent.pointerMove(atlas, { pointerId: 1, clientX: 2, clientY: 1 });
    fireEvent.pointerUp(atlas, { pointerId: 1, clientX: 2, clientY: 1 });
    fireEvent.click(atlas);
    expect(calls("place")).toEqual([]);
    expect(await screen.findByText("Reply 119")).toBeDefined();
  });

  test("a project is hidden from its menu and shown again from the footer", async () => {
    start();
    fireEvent.contextMenu(await tile("atlas"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Hide project" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: /^atlas,/ })).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "1 hidden" }));
    fireEvent.click(within(screen.getByRole("list", { name: "Hidden projects" })).getByRole("button", { name: "Show" }));
    expect(await tile("atlas")).toBeDefined();
    expect(calls("setHidden")).toEqual(["setHidden E:\\dev\\atlas true", "setHidden E:\\dev\\atlas false"]);
  });

  test("a new region is painted across cells and saved", async () => {
    start();
    await tile("atlas");
    fireEvent.click(screen.getByRole("button", { name: "New region" }));
    fireEvent.change(screen.getByLabelText("Region name"), { target: { value: "Mods" } });
    const field = screen.getByLabelText("Projects", { selector: ".field" });
    fireEvent.pointerDown(field, { button: 0, pointerId: 2, clientX: 800, clientY: 0 });
    fireEvent.pointerMove(field, { pointerId: 2, clientX: 960, clientY: 0 });
    fireEvent.pointerMove(field, { pointerId: 2, clientX: 965, clientY: 3 });
    fireEvent.pointerUp(field, { pointerId: 2 });
    expect(screen.getByText(/^2 cells\./)).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Save region" }));
    await waitFor(() => expect(calls("createRegion")).toEqual(["createRegion Mods"]));
    expect(fake.state.regions.find((r) => r.name === "Mods")?.cells).toEqual([
      { q: 5, r: 0 },
      { q: 6, r: 0 },
    ]);
    expect(await screen.findByRole("button", { name: /^Mods/ })).toBeDefined();
    expect(screen.queryByRole("toolbar")).toBeNull();
  });

  test("Shift-drag erases painted cells, and Save waits for a name", async () => {
    start();
    await tile("atlas");
    fireEvent.click(screen.getByRole("button", { name: "New region" }));
    const field = screen.getByLabelText("Projects", { selector: ".field" });
    fireEvent.pointerDown(field, { button: 0, pointerId: 3, clientX: 800, clientY: 0 });
    fireEvent.pointerUp(field, { pointerId: 3 });
    fireEvent.pointerDown(field, { button: 0, pointerId: 4, clientX: 800, clientY: 0, shiftKey: true });
    fireEvent.pointerUp(field, { pointerId: 4 });
    expect(screen.getByText(/^0 cells\./)).toBeDefined();
    expect((screen.getByRole("button", { name: "Save region" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("a region's tag opens it for editing, and it can be deleted", async () => {
    start();
    // The floor's tag, not the rail's group of the same name (7b.21 item 197).
    const tag = (await screen.findAllByRole("button", { name: /^Active dev/ })).find((b) => b.classList.contains("region-tag"))!;
    fireEvent.click(tag);
    fireEvent.click(screen.getByRole("button", { name: "Delete region" }));
    await waitFor(() => expect(calls("deleteRegion")).toEqual(["deleteRegion r1"]));
    // Gone from the floor, and from the rail, whose group it was.
    expect(screen.queryByRole("button", { name: /^Active dev/ })).toBeNull();
  });

  test("tidy asks core to order the regions", async () => {
    start();
    await tile("atlas");
    fireEvent.click(screen.getByRole("button", { name: /Tidy by activity/ }));
    await waitFor(() => expect(calls("tidy")).toEqual(["tidy"]));
  });

  test("a failed command shows its reason until dismissed", async () => {
    start();
    fake.place = async () => {
      throw "the layout could not be saved";
    };
    const atlas = await tile("atlas");
    fireEvent.keyDown(atlas, { key: "ArrowDown", shiftKey: true });
    expect(await screen.findByText("the layout could not be saved")).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByText("the layout could not be saved")).toBeNull();
  });

  test("an overview event from the shell redraws the hive", async () => {
    start();
    await tile("atlas");
    const next = structuredClone(fake.state);
    next.tiles = next.tiles.filter((t) => t.name !== "atlas");
    act(() => fake.emitOverview(next));
    expect(screen.queryByRole("button", { name: /^atlas,/ })).toBeNull();
  });
});

describe("the chips and banners", () => {
  test("side jobs and needs-you stay hidden while zero and show from the store", async () => {
    start();
    await tile("atlas");
    expect(screen.queryByText(/side job/)).toBeNull();
    expect(screen.queryByText(/needs you/)).toBeNull();
    act(() => useHive.setState({ sideJobs: 2, waiting: [{ project: "E:\\dev\\atlas", session: "atlas-s0" }] }));
    expect(screen.getByText("2 side jobs")).toBeDefined();
    expect(within(await tile("atlas")).getByText("needs you")).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "1 needs you" }));
    expect(await screen.findByText("Reply 119")).toBeDefined();
  });

  test("an untested version and a logged-out CLI each show a banner", async () => {
    start({
      cli: {
        version: { kind: "untested", version: "2.1.300", tested: ["2.1.296"] },
        login: { kind: "loggedOut" },
      },
    });
    expect(await screen.findByText(/Claude Code 2\.1\.300 is not a version Hive was tested on/)).toBeDefined();
    expect(screen.getByText(/is not logged in/)).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByText(/2\.1\.300/)).toBeNull();
    act(() => fake.emitCliStatus({ version: { kind: "tested", version: "2.1.296" }, login: { kind: "loggedIn", method: "claude.ai", keySource: null, plan: "max" } }));
    expect(screen.queryByText(/is not logged in/)).toBeNull();
  });

  test("a tested, logged-in CLI shows no banner", async () => {
    start();
    await tile("atlas");
    await waitFor(() => expect(calls("cliStatus")).toHaveLength(1));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("status")).toBeNull();
  });

  test("live status unknown says so", async () => {
    start();
    await tile("atlas");
    const next = structuredClone(fake.state);
    next.live = { sessions: null, busy: 0, unavailable: "claude agents --json failed" };
    act(() => fake.emitOverview(next));
    expect(screen.getByText("Live status unknown").getAttribute("title")).toBe("claude agents --json failed");
  });
});

describe("the session view", () => {
  test("opens read only, newest last, and Escape goes back to the hive", async () => {
    start();
    fireEvent.click(await tile("atlas"));
    expect(await screen.findByText("Reply 119")).toBeDefined();
    expect(screen.getByText("Read only")).toBeDefined();
    expect(screen.queryByRole("button", { name: /^atlas,/ })).toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(await tile("atlas")).toBeDefined();
  });

  test("switching back to an open session sends no command (pillar 2)", async () => {
    start({ projects: 20 });
    fireEvent.click(await tile("ember"));
    await screen.findByText("Reply 119");
    const sessions = screen.getByRole("tablist", { name: "Sessions in this project" });
    fireEvent.click(within(sessions).getByRole("tab", { name: /ember session 2/ }));
    await waitFor(() => expect(calls("openSession")).toHaveLength(2));
    fireEvent.click(within(sessions).getByRole("tab", { name: /ember session 1/ }));
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.click(await tile("ember"));
    await screen.findByText("Reply 119");
    expect(calls("openSession")).toEqual(["openSession ember-s0", "openSession ember-s1"]);
  });

  test("a session whose open failed is tried again when opened again", async () => {
    start();
    const open = fake.openSession.bind(fake);
    let fail = true;
    fake.openSession = async (session) => {
      if (fail) {
        fake.calls.push(`openSession ${session}`);
        throw "cannot open the transcript";
      }
      return open(session);
    };
    fireEvent.click(await tile("atlas"));
    expect(await screen.findByText("cannot open the transcript")).toBeDefined();
    fireEvent.keyDown(window, { key: "Escape" });
    fail = false;
    fireEvent.click(await tile("atlas"));
    expect(await screen.findByText("Reply 119")).toBeDefined();
    expect(calls("openSession")).toEqual(["openSession atlas-s0", "openSession atlas-s0"]);
  });

  test("earlier messages load above the first one shown", async () => {
    start();
    fireEvent.click(await tile("atlas"));
    await screen.findByText("Reply 119");
    expect(loaded("atlas-s0")).not.toContain("Prompt 20 in atlas-s0");
    fireEvent.click(screen.getByRole("button", { name: "Show earlier messages" }));
    await waitFor(() => expect(loaded("atlas-s0")[0]).toBe("Prompt 20 in atlas-s0"));
    expect(calls("earlier")).toEqual(["earlier atlas-s0 70000"]);
    await waitFor(() => expect(screen.getByRole("button", { name: "Show earlier messages" })).toHaveProperty("disabled", false));
    fireEvent.click(screen.getByRole("button", { name: "Show earlier messages" }));
    await waitFor(() => expect(loaded("atlas-s0")[0]).toBe("Prompt 0 in atlas-s0"));
    expect(screen.queryByRole("button", { name: "Show earlier messages" })).toBeNull();
    expect(screen.getByText("The start of this session")).toBeDefined();
  });

  test("an earlier page asked for before the history is read waits for it", async () => {
    start({ pendingHistory: true });
    fireEvent.click(await tile("atlas"));
    await screen.findByText("Reply 119");
    fireEvent.click(screen.getByRole("button", { name: "Show earlier messages" }));
    expect(await screen.findByRole("button", { name: "Reading earlier messages…" })).toBeDefined();
    act(() => fake.finishHistory("atlas-s0"));
    await waitFor(() => expect(loaded("atlas-s0")[0]).toBe("Prompt 20 in atlas-s0"));
    expect(calls("earlier")).toEqual(["earlier atlas-s0 70000", "earlier atlas-s0 70000"]);
  });
});

describe("Ctrl K", () => {
  test("jumps to a project's tile", async () => {
    start();
    await tile("atlas");
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    const input = screen.getByLabelText("Search projects and sessions");
    fireEvent.change(input, { target: { value: "kestrel" } });
    expect(screen.getAllByRole("option")[0]!.textContent).toMatch(/kestrel/);
    fireEvent.keyDown(input, { key: "Enter" });
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(document.activeElement?.getAttribute("aria-label")).toMatch(/^kestrel,/));
  });

  test("opens a session by its title", async () => {
    start();
    await tile("atlas");
    fireEvent.keyDown(window, { key: "K", ctrlKey: true });
    const input = screen.getByLabelText("Search projects and sessions");
    fireEvent.change(input, { target: { value: "ember session 2" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByText("Reply 119")).toBeDefined();
    expect(calls("openSession")).toEqual(["openSession ember-s1"]);
  });

  test("Escape closes it", async () => {
    start();
    await tile("atlas");
    fireEvent.keyDown(window, { key: "k", ctrlKey: true });
    fireEvent.keyDown(screen.getByLabelText("Search projects and sessions"), { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
