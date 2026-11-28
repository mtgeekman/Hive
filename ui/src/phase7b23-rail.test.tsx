// Phase 7b.23. Item 234: a group's icon is a hive frame of comb, its top bar's lugs past its sides.
// Item 242: the rail and the right panel run the window's height, the terminal under the chat.

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { FrameIcon } from "./chat/Rail";
import { createFake } from "./fake";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();

afterEach(() => cleanup());

/** The numbers of a path's `d`, as x, y pairs. */
function points(d: string): [number, number][] {
  const n = (d.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
  return n.flatMap((_, i) => (i % 2 === 0 ? [[n[i]!, n[i + 1]!] as [number, number]] : []));
}

describe("the terminal under the message box (item 242)", () => {
  test("sits under the conversation, between the rail and the right panel, which run the full height", async () => {
    useHive.setState(initial, true);
    setIpc(createFake({ now: Date.now() }));
    const { container } = render(<App />);
    fireEvent.click(await findTile("cinder"));
    await screen.findByText("Reply 119");
    const view = container.querySelector(".chat-view")!;
    const children = [...view.children].map((c) => c.className.split(" ")[0]);
    // Since 7b.40 the rail is the window's, beside the view holding the chat, and runs its height.
    const workspace = container.querySelector(".workspace")!;
    expect([...workspace.children].filter((c) => !c.hasAttribute("hidden")).map((c) => c.className.split(" ")[0])).toEqual(["rail", "view"]);
    expect(workspace.querySelector(":scope > .view:not([hidden]) > .chat-view")).toBe(view);
    expect(children[0]).toBe("chat-center");
    expect(children.at(-1)).toBe("right-panel");
    const center = view.querySelector(":scope > .chat-center")!;
    // Since 7b.32 the project's header runs across the chat and the pane beside it, over both.
    expect([...center.children].map((c) => c.className.split(" ")[0])).toEqual(["project-head", "chat-row", "terminal-dock"]);
    expect(center.querySelector(".chat-row > .chat-main .composer-area")).not.toBeNull();
    // One dock, the chat's.
    expect(container.querySelectorAll(".terminal-dock")).toHaveLength(1);
  });
});

describe("a group's icon (item 234)", () => {
  test("is a frame whose top bar runs past its sides, holding two rows of four hexes", () => {
    const { container } = render(<FrameIcon />);
    const [bar, frame, comb] = [...container.querySelectorAll("path")].map((p) => p.getAttribute("d")!);
    const barXs = points(bar!).map(([x]) => x);
    // The frame's path is a side, the bottom and the other side: "M3 3V19.5H25V3".
    const [left, right] = [3, 25];
    expect(frame).toBe("M3 3V19.5H25V3");
    expect(Math.min(...barXs)).toBeLessThan(left);
    expect(Math.max(...barXs)).toBeGreaterThan(right);
    expect(comb!.match(/Z/g)).toHaveLength(8);
    // Clear of the frame's strokes (1.3 wide), top bar and bottom.
    for (const [x, y] of points(comb!)) {
      expect(x).toBeGreaterThan(left + 0.65);
      expect(x).toBeLessThan(right - 0.65);
      expect(y).toBeGreaterThan(3.9);
      expect(y).toBeLessThan(19.5 - 0.65);
    }
  });
});
