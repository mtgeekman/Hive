// Phase 7b.3, inline image thumbnails (enhancement image-thumbnails): a tool result's images and
// a prompt's attached images show as small thumbnails in their rows, each read and shrunk once
// when its row first shows and kept small; a click opens the image whole over the window, and Esc
// closes it, after the close dialog and before anything else.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { App } from "./App";
import { clearThumbnails, setShrink, THUMBS_KEPT, thumbnail } from "./chat/thumbnails";
import { createFake, type Fake } from "./fake";
import type { AttachmentRef, Item, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;
let shrunk: string[];

beforeEach(() => {
  useHive.setState(initial, true);
  clearThumbnails();
  shrunk = [];
  // jsdom decodes no images: a thumbnail names what it was made from.
  setShrink(async (base64, mediaType, width, height) => {
    shrunk.push(base64);
    return `data:image/webp;base64,THUMB-${mediaType}-${width}x${height}-${base64}`;
  });
});

afterEach(() => cleanup());

const at = (s: number) => new Date(Date.UTC(2026, 9, 24, 10, 0, s)).toISOString();
const preview = (text: string, offset: number) => ({ text, fullLen: text.length, source: { offset, len: 64, block: 0 } });

function image(offset: number, part: number, mediaType = "image/png"): AttachmentRef {
  return { kind: "image", mediaType, title: null, source: { offset, len: 64, block: 0, part } };
}

function screenshot(id: string, offset: number, images: AttachmentRef[]): ToolCall {
  return {
    id,
    name: "mcp__browser__screenshot",
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: at(0),
    input: preview("{}", offset - 100),
    result: { text: preview("Took a screenshot.", offset), isError: false, images, time: at(1), detail: null, launched: false, task: null },
    reports: [],
  };
}

/** Opens atlas's newest session showing `items`; image payloads come back as `IMG-<offset>-<part>`. */
async function openWith(items: Item[]) {
  fake = createFake({ now: Date.now() });
  const open = fake.openSession.bind(fake);
  fake.openSession = async (s) => {
    await open(s);
    return { session: "atlas-s0", items, more: false, complete: true };
  };
  fake.payload = async (session, source) => {
    fake.calls.push(`payload ${session} ${source.offset}${source.part === undefined ? "" : ` part ${source.part}`}`);
    return { kind: "data", mediaType: "image/png", base64: `IMG-${source.offset}-${source.part ?? "none"}` };
  };
  // The inspector reads a call whole, as core sends it.
  fake.toolCall = async (_session, id) => {
    for (const item of items) {
      if (item.body.kind !== "reply") continue;
      const call = item.body.blocks.find((b) => b.kind === "tool" && b.id === id);
      if (call?.kind === "tool") return structuredClone(call);
    }
    throw `no tool call ${id}`;
  };
  setIpc(fake);
  render(<App />);
  fireEvent.click(await findTile("atlas"));
  return screen.findByRole("region", { name: "Conversation" });
}

const reply = (id: string, calls: ToolCall[]): Item => ({
  id,
  pos: 0,
  time: at(0),
  abandoned: false,
  body: { kind: "reply", model: null, apiError: null, blocks: calls.map((c) => ({ ...c, kind: "tool" as const })) },
});

const reads = () => fake.calls.filter((c) => c.startsWith("payload"));

describe("a tool result's images", () => {
  test("show as thumbnails in its row, each read and shrunk when the row shows", async () => {
    const conversation = await openWith([reply("reply:x", [screenshot("t1", 600, [image(600, 1), image(600, 2, "image/jpeg")])])]);
    const thumbs = await within(conversation).findAllByRole("img", { name: /^Image \d of 2/ });
    expect(thumbs).toHaveLength(2);
    await waitFor(() => expect(thumbs[1]!.getAttribute("src")).toContain("IMG-600-2"));
    expect(thumbs[0]!.getAttribute("src")).toMatch(/^data:image\/webp;base64,THUMB-image\/png-\d+x\d+-IMG-600-1$/);
    expect(reads()).toEqual(["payload atlas-s0 600 part 1", "payload atlas-s0 600 part 2"]);
    // Shown with the row closed: the row's head says nothing of a count any more.
    expect(within(conversation).queryByText(/images? in the result/)).toBeNull();
    // The inspector shows them too.
    fireEvent.click(within(conversation).getByRole("button", { name: "Open mcp__browser__screenshot in the inspector" }));
    const inspector = await screen.findByRole("region", { name: /^Tool call / });
    expect(await within(inspector).findAllByRole("img", { name: /^Image \d of 2/ })).toHaveLength(2);
  });

  test("a click opens the image whole; Esc closes it first, and the session stays", async () => {
    const conversation = await openWith([reply("reply:x", [screenshot("t1", 600, [image(600, 1)])])]);
    fireEvent.click(await within(conversation).findByRole("button", { name: /^Open image 1 of 1/ }));
    const viewer = await screen.findByRole("dialog", { name: /^Image 1 of 1/ });
    await waitFor(() => expect(within(viewer).getByRole("img").getAttribute("src")).toBe("data:image/png;base64,IMG-600-1"));
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: /^Image/ })).toBeNull());
    expect(useHive.getState().view.kind).toBe("session");
    // The whole image is not kept once closed: opening it again reads it again.
    const before = reads().length;
    fireEvent.click(within(conversation).getByRole("button", { name: /^Open image 1 of 1/ }));
    await screen.findByRole("dialog", { name: /^Image 1 of 1/ });
    await waitFor(() => expect(reads().length).toBe(before + 1));
    fireEvent.click(within(screen.getByRole("dialog", { name: /^Image 1 of 1/ })).getByRole("button", { name: /^Close/ }));
    expect(screen.queryByRole("dialog", { name: /^Image/ })).toBeNull();
  });

  test("one that cannot be shrunk says so, and is tried again the next time it is asked for", async () => {
    setShrink(async () => {
      throw new Error("not an image");
    });
    const conversation = await openWith([reply("reply:x", [screenshot("t1", 600, [image(600, 1)])])]);
    expect(await within(conversation).findByText(/could not be shown/)).toBeDefined();
    const before = reads().length;
    await expect(thumbnail("atlas-s0", image(600, 1))).rejects.toThrow("not an image");
    expect(reads().length).toBe(before + 1);
  });
});

describe("a prompt's attachments", () => {
  test("an image shows as a thumbnail; a document by its name", async () => {
    const prompt: Item = {
      id: "line:p",
      pos: 0,
      time: at(0),
      abandoned: false,
      body: {
        kind: "prompt",
        text: "look at this",
        attachments: [
          { kind: "image", mediaType: "image/png", title: null, source: { offset: 50, len: 64, block: 1 } },
          { kind: "document", mediaType: "application/pdf", title: "spec.pdf", source: { offset: 50, len: 64, block: 2 } },
        ],
        queued: false,
        source: null,
      },
    };
    const conversation = await openWith([prompt]);
    const thumb = await within(conversation).findByRole("img", { name: /^Image 1 of 1/ });
    await waitFor(() => expect(thumb.getAttribute("src")).toContain("IMG-50-none"));
    expect(within(conversation).getByText("spec.pdf")).toBeDefined();
  });
});

describe("the thumbnails kept", () => {
  test("are made once each, and the one asked for least lately goes past the most kept", async () => {
    fake = createFake({ now: Date.now() });
    fake.payload = async (_session, source) => ({ kind: "data", mediaType: "image/png", base64: `IMG-${source.offset}` });
    setIpc(fake);
    const [a, b] = [image(1, 0), image(2, 0)];
    await thumbnail("s", a);
    await thumbnail("s", b);
    // Asked for again: made once, and now the more lately asked for of the two.
    await thumbnail("s", a);
    expect(shrunk).toHaveLength(2);
    for (let i = 0; i < THUMBS_KEPT - 1; i++) await act(() => thumbnail("s", image(1000 + i, 0)));
    await thumbnail("s", a);
    expect(shrunk).toHaveLength(THUMBS_KEPT + 1);
    await thumbnail("s", b);
    expect(shrunk).toHaveLength(THUMBS_KEPT + 2);
  });
});
