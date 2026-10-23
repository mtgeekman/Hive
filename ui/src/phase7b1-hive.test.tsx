// Phase 7b.1 in the Hive view: a project with a live session pulses its rim (blue), and one with
// a session that needs the user pulses honey instead.

import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
});

afterEach(() => cleanup());

function start() {
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  render(<App />);
}

const tile = (name: string) => screen.findByRole("button", { name: new RegExp(`^${name},`) });

describe("a live project's rim", () => {
  test("pulses for a live session, and only then", async () => {
    start();
    // The sample overview has atlas and beacon live.
    expect((await tile("atlas")).classList.contains("live")).toBe(true);
    expect((await tile("beacon")).classList.contains("live")).toBe(true);
    expect((await tile("cinder")).classList.contains("live")).toBe(false);
    expect((await tile("cinder")).classList.contains("waiting")).toBe(false);
  });

  test("is honey while a session there needs the user", async () => {
    start();
    expect((await tile("cinder")).classList.contains("waiting")).toBe(false);
    act(() => void fake.live.ask("cinder-s0", "git push"));
    await waitFor(async () => expect((await tile("cinder")).classList.contains("waiting")).toBe(true));
  });
});
