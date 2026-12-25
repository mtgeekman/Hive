// 7b.51: the user's usage limits in Settings (the user's request of 2026-12-23).

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { shareTyped } from "./chrome/limitShares";
import { UsageLimitsTable } from "./chrome/UsageLimits";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(async () => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  const settings = await fake.settings();
  act(() => useHive.setState({ settings, codexInstalled: true, agyInstalled: false }));
});

afterEach(cleanup);

const box = (name: RegExp) => screen.getByRole("spinbutton", { name }) as HTMLInputElement;
const limits = () => useHive.getState().settings!.usageLimits;
const saves = () => fake.calls.filter((c) => c.startsWith("setUsageLimits"));

describe("the usage limits in Settings", () => {
  test("a share is kept as its box is left, not while it is typed", async () => {
    render(<UsageLimitsTable />);
    const week = box(/Claude, weekly/);
    fireEvent.change(week, { target: { value: "8" } });
    fireEvent.change(week, { target: { value: "80" } });
    expect(saves()).toEqual([]);
    await act(async () => void fireEvent.blur(week));
    expect(saves()).toHaveLength(1);
    expect(limits().claude).toEqual({ fiveHour: { windDown: null }, week: { windDown: 80 } });
    // Another engine's box leaves this one as it is.
    const codex = box(/Codex, 5-hour/);
    fireEvent.change(codex, { target: { value: "70" } });
    await act(async () => void fireEvent.keyDown(codex, { key: "Enter" }));
    expect(limits().codex.fiveHour.windDown).toBe(70);
    expect(limits().claude.week.windDown).toBe(80);
    // Emptied, it is off.
    fireEvent.change(week, { target: { value: "" } });
    await act(async () => void fireEvent.blur(week));
    expect(limits().claude.week.windDown).toBeNull();
  });

  test("a box left by closing the page is kept", async () => {
    const { unmount } = render(<UsageLimitsTable />);
    fireEvent.change(box(/Claude, weekly/), { target: { value: "75" } });
    await act(async () => unmount());
    expect(limits().claude.week.windDown).toBe(75);
  });

  test("what is no share goes back to what was kept", async () => {
    render(<UsageLimitsTable />);
    const week = box(/Claude, weekly/);
    fireEvent.change(week, { target: { value: "150" } });
    await act(async () => void fireEvent.blur(week));
    expect(week.value).toBe("");
    expect(saves()).toEqual([]);
    expect(["", "1", "100", "0", "101", "7.5", "-3"].map(shareTyped)).toEqual([null, 1, 100, undefined, undefined, undefined, undefined]);
  });

  test("an engine not on this machine shows only while a limit is set on it", () => {
    render(<UsageLimitsTable />);
    expect(screen.queryByRole("rowheader", { name: "Antigravity" })).toBeNull();
    expect(screen.getByRole("rowheader", { name: "Codex" })).toBeTruthy();
    const settings = useHive.getState().settings!;
    act(() => useHive.setState({ settings: { ...settings, usageLimits: { ...settings.usageLimits, antigravity: { fiveHour: { windDown: 60 }, week: { windDown: null } } } } }));
    expect(box(/Antigravity, 5-hour/).value).toBe("60");
  });
});
