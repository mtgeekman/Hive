// Phase 7b.42, fixes from two outside reviews: each test names the plan's item it pins
// (plans/plan-outside-review-fixes).

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { App } from "./App";
import { SourceFile } from "./chat/FilePane";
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

describe("item 3: a staged rename in the git pane", () => {
  const pane = () => screen.getByRole("complementary", { name: "Git" });
  /** cinder's git pane, with `src/old.rs` renamed to `src/new.rs` and staged. */
  async function opened() {
    fake.git.status!.staged = [{ path: "src/new.rs", oldPath: "src/old.rs", kind: "R", added: 0, removed: 0 }];
    render(<App />);
    fireEvent.click(await findTile("cinder"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    fireEvent.click(screen.getByRole("button", { name: "Git" }));
    await within(pane()).findByRole("button", { name: "main" });
  }
  const acts = () => fake.calls.filter((c) => c.startsWith("gitAct"));

  test("its row unstages both of its paths", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "Unstage new.rs" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct unstage src/old.rs,src/new.rs"]));
  });

  test("its diff is asked for with both paths, and unstages both", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "src/new.rs: see its diff" }));
    await waitFor(() => expect(fake.calls).toContain("gitDiff src/new.rs true false from src/old.rs"));
    fireEvent.click(await within(pane()).findByRole("button", { name: "Unstage file" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct unstage src/old.rs,src/new.rs"]));
  });

  test("a file that was not renamed goes by its one path, as before", async () => {
    await opened();
    fireEvent.click(within(pane()).getByRole("button", { name: "ui/src/chat/LiveRows.tsx: see its diff" }));
    await waitFor(() => expect(fake.calls).toContain("gitDiff ui/src/chat/LiveRows.tsx false false"));
    fireEvent.click(await within(pane()).findByRole("button", { name: "Stage file" }));
    await waitFor(() => expect(acts()).toEqual(["gitAct stage ui/src/chat/LiveRows.tsx"]));
  });
});

describe("item 2: the file editor while a save is pending", () => {
  const ROOT = "E:/dev/atlas";

  test("text typed after Save is kept, and its own save starts from the saved file", async () => {
    fake.readFile = async () => ({ text: "first", fullLen: 5, binary: false, version: "v1" });
    const versions: string[] = [];
    let finish = () => {};
    fake.saveFile = (_root, _path, text, version) => {
      versions.push(version);
      return new Promise((done) => {
        finish = () => done({ text, fullLen: text.length, binary: false, version: `v${versions.length + 1}` });
      });
    };
    render(<SourceFile root={ROOT} path="pending.txt" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    const box = () => screen.getByRole("textbox", { name: "Edit pending.txt" }) as HTMLTextAreaElement;
    fireEvent.change(box(), { target: { value: "one" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    fireEvent.change(box(), { target: { value: "one two" } });
    await act(async () => finish());
    expect(box().value).toBe("one two");
    await waitFor(() => expect((screen.getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await act(async () => finish());
    expect(versions).toEqual(["v1", "v2"]);
    // Nothing more was typed, so that save ends the edit.
    await waitFor(() => expect(screen.queryByRole("textbox", { name: "Edit pending.txt" })).toBeNull());
  });

  test("a save with nothing typed after it ends the edit, as before", async () => {
    fake.readFile = async () => ({ text: "first", fullLen: 5, binary: false, version: "v1" });
    fake.saveFile = async (_root, _path, text) => ({ text, fullLen: text.length, binary: false, version: "v2" });
    render(<SourceFile root={ROOT} path="plain.txt" />);
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Edit plain.txt" }), { target: { value: "second" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("textbox", { name: "Edit plain.txt" })).toBeNull());
    expect(screen.getByRole("button", { name: "Edit" })).toBeTruthy();
  });
});
