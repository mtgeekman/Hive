// Phase 7b.3, the timeline remembers its zoom (enhancement timeline-remembers-zoom; decided
// 2026-10-24: across restarts, in Hive's settings file): the zoom picked holds as the views switch
// and the sheet reopens, is saved, and is where the timeline opens at the next start.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

// A session of 30 rows, not the fake's 120: the zoom needs a timeline, not a long one. At 120 the
// first test ran past vitest's 15 s on MiniServer, which runs it about four times slower than
// here (13.8 s in pipeline #830, over 15 s in #835 and #836; 3.4 s here, 2026-11-13).
const ITEMS = 30;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

async function timeline(saved: number | null = null) {
  fake = createFake({ now: Date.now(), items: ITEMS });
  fake.settingsState.timelineZoom = saved;
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("cinder"));
  await screen.findByText("Reply 29");
  fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
  await screen.findByRole("group", { name: "Timeline" });
}

const pressed = () =>
  screen
    .getAllByRole("button", { name: /px\/s$/ })
    .filter((b) => b.getAttribute("aria-pressed") === "true")
    .map((b) => b.textContent);

describe("the timeline's zoom", () => {
  test("holds as the views switch, and is saved", async () => {
    await timeline();
    expect(pressed()).toEqual(["10 px/s"]);
    fireEvent.click(screen.getByRole("button", { name: "50 px/s" }));
    await waitFor(() => expect(fake.calls).toContain("setTimelineZoom 50"));
    fireEvent.click(screen.getByRole("tab", { name: "Table" }));
    fireEvent.click(screen.getByRole("tab", { name: "Timeline" }));
    expect(pressed()).toEqual(["50 px/s"]);
  });

  test("holds as the sheet closes and opens again", async () => {
    await timeline();
    fireEvent.click(screen.getByRole("button", { name: "50 px/s" }));
    expect(pressed()).toEqual(["50 px/s"]);
    fireEvent.click(within(screen.getByRole("region", { name: /^Tool calls/ })).getByRole("button", { name: /^Close/ }));
    fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
    await screen.findByRole("group", { name: "Timeline" });
    expect(pressed()).toEqual(["50 px/s"]);
  });

  test("opens at the zoom saved by the last run", async () => {
    await timeline(2);
    await waitFor(() => expect(pressed()).toEqual(["2 px/s"]));
  });

  test("a zoom picked before the saved settings are read is not undone by them", async () => {
    fake = createFake({ now: Date.now(), items: ITEMS });
    let release: () => void = () => undefined;
    const read = fake.settings.bind(fake);
    // The file is read when the read begins; its answer is held back.
    fake.settings = () => {
      const asItWas = read();
      return new Promise((resolve) => (release = () => void asItWas.then(resolve)));
    };
    setIpc(fake);
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 29");
    fireEvent.click(screen.getByRole("button", { name: "Tool calls on a timeline" }));
    await screen.findByRole("group", { name: "Timeline" });
    fireEvent.click(screen.getByRole("button", { name: "50 px/s" }));
    // The read, begun at the start, comes back now with the file as it was (no zoom).
    release();
    await waitFor(() => expect(useHive.getState().settings?.version).toBeDefined());
    await new Promise((r) => setTimeout(r, 20));
    expect(pressed()).toEqual(["50 px/s"]);
  });

  test("a saved zoom it does not offer is ignored", async () => {
    await timeline(7);
    await waitFor(() => expect(pressed()).toEqual(["10 px/s"]));
  });
});
