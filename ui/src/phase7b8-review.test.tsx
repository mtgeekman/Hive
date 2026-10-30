// Phase 7b.8's code review: each test names the finding it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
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
