// Phase 7b.22: each test names the item it pins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { forgetComposers } from "./chat/Composer";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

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

describe("item 219: a tile kept with no sessions", () => {
  test("opening it shows its Focus view, where New session is", async () => {
    render(<App />);
    await findTile("cinder");
    const overview = useHive.getState().overview!;
    act(() =>
      useHive.setState({
        overview: { ...overview, tiles: overview.tiles.map((t) => (t.name === "cinder" ? { ...t, sessions: [] } : t)) },
      }),
    );
    const key = overview.tiles.find((t) => t.name === "cinder")!.key;
    act(() => useHive.getState().openProject(key));
    expect(useHive.getState().view).toMatchObject({ kind: "focus" });
    expect(await screen.findByRole("button", { name: "New session" })).toBeTruthy();
  });
});

describe("item 218: what is typed during a send's wait stays when it lands", () => {
  const box = () => screen.getByRole("textbox", { name: "Message" }) as HTMLTextAreaElement;
  const attachments = () => screen.queryByRole("list", { name: "Attachments" });

  /** A composer on cinder holding "first" and shot.txt, its sends held until `land()`. */
  async function held() {
    let land = () => {};
    const send = fake.send.bind(fake);
    fake.send = async (...args) => {
      await new Promise<void>((r) => (land = r));
      return send(...args);
    };
    forgetComposers();
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view).toMatchObject({ session: "cinder-s0" }));
    fireEvent.change(screen.getByLabelText("Attach files"), { target: { files: [new File(["hello"], "shot.txt", { type: "text/plain" })] } });
    await screen.findByRole("list", { name: "Attachments" });
    fireEvent.change(box(), { target: { value: "first" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    return () => act(async () => land());
  }

  test("a box left alone is cleared, as before", async () => {
    const land = await held();
    await land();
    await waitFor(() => expect(box().value).toBe(""));
    expect(attachments()).toBeNull();
  });

  test("text typed after the message keeps what was typed, less the message sent", async () => {
    const land = await held();
    fireEvent.change(box(), { target: { value: "first and more" } });
    await land();
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("send"))).toBe(true));
    await act(async () => {});
    expect(box().value).toBe("and more");
  });

  test("a box rewritten during the wait keeps all of it", async () => {
    const land = await held();
    fireEvent.change(box(), { target: { value: "something else" } });
    await land();
    await act(async () => {});
    expect(box().value).toBe("something else");
  });

  test("a file added during the wait stays; the one sent goes", async () => {
    const land = await held();
    fireEvent.change(screen.getByLabelText("Attach files"), { target: { files: [new File(["more"], "late.txt", { type: "text/plain" })] } });
    await within(attachments()!).findByText(/late\.txt/);
    await land();
    await act(async () => {});
    const list = attachments()?.textContent ?? "";
    expect(list).toContain("late.txt");
    expect(list).not.toContain("shot.txt");
  });
});
