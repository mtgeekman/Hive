// 7b.51: the user's usage limits in Settings (the user's request of 2026-12-23).

import { targetFor } from "./chat/live";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { forgetComposers } from "./chat/Composer";
import { NO_LIMITS, shareTyped } from "./chrome/limitShares";
import { UsageLimitsTable } from "./chrome/UsageLimits";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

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
    const week = box(/Claude, weekly limit, wind down/);
    fireEvent.change(week, { target: { value: "8" } });
    fireEvent.change(week, { target: { value: "80" } });
    expect(saves()).toEqual([]);
    await act(async () => void fireEvent.blur(week));
    expect(saves()).toHaveLength(1);
    expect(limits().claude).toEqual({ fiveHour: { windDown: null, hardStop: null }, week: { windDown: 80, hardStop: null } });
    // Another engine's box leaves this one as it is.
    const codex = box(/Codex, 5-hour limit, wind down/);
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
    fireEvent.change(box(/Claude, weekly limit, wind down/), { target: { value: "75" } });
    await act(async () => unmount());
    expect(limits().claude.week.windDown).toBe(75);
  });

  test("what is no share goes back to what was kept", async () => {
    render(<UsageLimitsTable />);
    const week = box(/Claude, weekly limit, wind down/);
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
    act(() => useHive.setState({ settings: { ...settings, usageLimits: { ...settings.usageLimits, antigravity: { fiveHour: { windDown: 60, hardStop: null }, week: { windDown: null, hardStop: null } } } } }));
    expect(box(/Antigravity, 5-hour limit, wind down/).value).toBe("60");
  });

  test("the stop needs a wind-down below it, and goes with it", async () => {
    render(<UsageLimitsTable />);
    const stop = () => box(/Claude, weekly limit, stop/);
    const wind = box(/Claude, weekly limit, wind down/);
    expect(stop().disabled).toBe(true);
    const leave = async (input: HTMLInputElement, value: string) => {
      fireEvent.change(input, { target: { value } });
      await act(async () => void fireEvent.blur(input));
    };
    await leave(wind, "80");
    expect(stop().disabled).toBe(false);
    await leave(stop(), "80");
    expect(screen.getByRole("alert").textContent).toBe("The stop (80%) must be above the wind-down (80%).");
    expect(stop().value).toBe("");
    await leave(stop(), "95");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(limits().claude.week).toEqual({ windDown: 80, hardStop: 95 });
    // The wind-down moved past the stop is not kept either.
    await leave(wind, "96");
    expect(wind.value).toBe("80");
    await leave(wind, "");
    expect(limits().claude.week).toEqual({ windDown: null, hardStop: null });
  });
});

describe("a message past a hard stop", () => {
  const WHY = "Claude's weekly limit is 96% used, past your hard stop at 95%.";
  async function chat(hardStop: number | null) {
    const claude = { ...NO_LIMITS.claude, week: { windDown: 80, hardStop } };
    fake.settingsState = { ...fake.settingsState, usageLimits: { ...NO_LIMITS, claude } };
    fake.live.pastLimits["cinder-s0"] = WHY;
    forgetComposers();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    await waitFor(() => expect(useHive.getState().settings?.usageLimits.claude.week.windDown).toBe(80));
    fireEvent.change(screen.getByRole("textbox", { name: "Message" }), { target: { value: "go on" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
  }
  const sent = () => fake.calls.filter((c) => c.startsWith("send "));

  test("asks first; Not now keeps it in the box, Send anyway sends it", async () => {
    await chat(95);
    expect(await screen.findByText(`${WHY} Send anyway?`)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Not now" }));
    expect(sent()).toEqual([]);
    expect((screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value).toBe("go on");
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    fireEvent.click(await screen.findByRole("button", { name: "Send anyway" }));
    await waitFor(() => expect(sent()).toHaveLength(1));
    expect(fake.calls).toContain("pastLimit cinder-s0");
  });

  test("one core refuses by itself comes back to the box, with why", async () => {
    // No stop is set as the page knows it, so nothing asks first.
    await chat(null);
    await waitFor(() => expect(useHive.getState().error).toContain(WHY));
    await waitFor(() => expect((screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement).value).toBe("go on"));
    expect(sent()).toEqual([]);
  });
});

describe("a resume at a usage limit", () => {
  test("names the model its transcript recorded, for the check only", () => {
    const target = targetFor("s", "E:\\p", undefined, undefined, false, null, null, "claude-fable-5-2");
    expect(target).toMatchObject({ model: null, recordedModel: "claude-fable-5-2" });
  });
});

test("a fork is checked for the model its source ran on", async () => {
  const fake = createFake({ now: Date.now() });
  setIpc(fake);
  const pastLimit = vi.spyOn(fake, "pastLimit").mockResolvedValue(null);
  useHive.setState({
    drafts: { f: { project: "p", cwd: "E:\\p", start: { kind: "fork", from: "s" } } } as unknown as ReturnType<typeof useHive.getState>["drafts"],
    facts: { s: { model: "claude-fable-5-2" } } as unknown as ReturnType<typeof useHive.getState>["facts"],
  });
  await useHive.getState().pastLimit("f");
  expect(pastLimit.mock.calls[0]![0]).toMatchObject({ model: null, recordedModel: "claude-fable-5-2" });
});
