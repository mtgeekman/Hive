// Phase 7b.17, item 166: the settings page shows what ships in Hive's exe, on request.

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { SettingsPage } from "./chrome/Settings";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake();
  setIpc(fake);
});

afterEach(() => cleanup());

describe("the licences on the settings page", () => {
  test("says Hive's own, and reads the notices only when asked", async () => {
    let asked = 0;
    const notices = fake.thirdPartyNotices;
    fake.thirdPartyNotices = () => {
      asked += 1;
      return notices();
    };
    useHive.setState({ settingsSection: "about" });
    render(<SettingsPage />);
    expect(screen.getByText(/Hive is under the MIT licence/)).toBeDefined();
    expect(asked).toBe(0);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Show third-party notices" }));
    });
    expect(asked).toBe(1);
    expect(screen.getByText(/a 1\.0\.0 \(MIT\)/)).toBeDefined();
  });

  test("says so when they cannot be read, and the button stays", async () => {
    fake.thirdPartyNotices = () => Promise.reject("no notices");
    useHive.setState({ settingsSection: "about" });
    render(<SettingsPage />);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Show third-party notices" }));
    });
    expect(screen.getByText("no notices")).toBeDefined();
    expect(screen.getByRole("button", { name: "Show third-party notices" })).toBeDefined();
  });
});
