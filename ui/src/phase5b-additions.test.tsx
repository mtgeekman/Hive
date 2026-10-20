// Phase 5b, the two items built after the review: the read-only view of a session live elsewhere
// follows its transcript, and the composer lists the session's slash commands.

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { FOLLOW_EVERY_MS } from "./chat/ChatView";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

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

const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });
const calls = (prefix: string) => fake.calls.filter((c) => c.startsWith(prefix));
const pause = (ms: number) => act(() => new Promise((r) => setTimeout(r, ms)));

async function open(project: string) {
  render(<App />);
  fireEvent.click(await tile(project));
  await screen.findByText("Reply 119");
}

describe("phase 5b additions: following a session live elsewhere", () => {
  test("its transcript is read every second while it is in view, and not once it is left", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    await open("atlas");
    expect(await screen.findByText("Read only")).toBeDefined();
    await waitFor(() => expect(calls("followSession")).toEqual(["followSession atlas-s0"]), {
      timeout: FOLLOW_EVERY_MS * 2,
    });
    fireEvent.click(screen.getByRole("button", { name: /Back to the hive/ }));
    const after = calls("followSession").length;
    await pause(FOLLOW_EVERY_MS * 1.5);
    expect(calls("followSession")).toHaveLength(after);
  });

  test("nothing is read while Hive does not have focus", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(false);
    await open("atlas");
    expect(await screen.findByText("Read only")).toBeDefined();
    await pause(FOLLOW_EVERY_MS * 1.5);
    expect(calls("followSession")).toEqual([]);
  });

  test("a session with no process elsewhere is not polled", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    await open("cinder");
    await pause(FOLLOW_EVERY_MS * 1.5);
    expect(calls("followSession")).toEqual([]);
  });

  test("a session whose live status is unknown is followed too", async () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    fake.live.unknown = true;
    await open("cinder");
    await waitFor(() => expect(calls("followSession")).toEqual(["followSession cinder-s0"]), {
      timeout: FOLLOW_EVERY_MS * 2,
    });
  });
});
