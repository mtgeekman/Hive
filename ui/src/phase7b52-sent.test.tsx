// Phase 7b.52: files a session sends the user (SendUserFile) show as a card, not as raw JSON.

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { foldRows } from "./chat/folds";
import { ImageViewer } from "./chat/Images";
import { sizeText } from "./chat/SentFiles";
import { clearThumbnails, setShrink } from "./chat/thumbnails";
import { ToolRow } from "./chat/ToolRow";
import { createFake, type Fake } from "./fake";
import type { Item, SentFile, SentKind, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake();
  setIpc(fake);
  clearThumbnails();
  setShrink(async (base64, type) => `small:${type}:${base64}`);
  useHive.setState({ view: { kind: "session", project: "E:/dev/atlas", session: "s" } });
});

afterEach(() => cleanup());

function call(files: SentFile[], caption: string | null = "The plan", leftOut = 0, id = "t"): ToolCall {
  return {
    id,
    name: "SendUserFile",
    subject: null,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: null,
    input: { text: '{"raw":"json"}', fullLen: 14, source: { offset: 0, len: 14, block: 0 } },
    reports: [],
    result: {
      text: { text: "1 file delivered to user.", fullLen: 25, source: { offset: 3, len: 25, block: 0 } },
      isError: false,
      images: [],
      time: null,
      detail: { kind: "sent", caption, files, leftOut },
      launched: false,
      task: null,
    },
  };
}

function there(path: string, kind: SentKind, holds?: string): SentFile {
  fake.sent[path] = { now: { kind, size: 2048, modified: 1, problem: null }, ...(holds === undefined ? {} : { holds }) };
  return { path, size: 2048 };
}

const show = (files: SentFile[], leftOut = 0) =>
  render(
    <>
      <ToolRow session="s" call={call(files, "The plan", leftOut)} root={null} />
      <ImageViewer />
    </>,
  );

describe("a card of sent files", () => {
  test("shows a picture in the chat, and opens it whole", async () => {
    show([there("F:\\g\\sky.png", "picture", "data:image/png;base64,AAAA")]);
    expect(screen.getByText("The plan")).toBeDefined();
    expect(screen.queryByText(/raw/)).toBeNull();
    expect((await screen.findByRole("img", { name: "sky.png" })).getAttribute("src")).toBe("small:image/png:AAAA");
    fireEvent.click(screen.getByRole("button", { name: "Open sky.png" }));
    const viewer = await screen.findByRole("dialog", { name: "sky.png" });
    await waitFor(() => expect(viewer.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AAAA"));
  });

  test("a page opens in the preview pane, only on a click", async () => {
    const opened: string[] = [];
    useHive.setState({ openInPreview: (url) => void opened.push(url) });
    show([there("F:\\g\\plan.html", "page")]);
    const open = await screen.findByRole("button", { name: "Open plan.html" });
    expect(opened).toEqual([]);
    fireEvent.click(open);
    expect(opened).toEqual(["F:\\g\\plan.html"]);
  });

  test("a page with no preview pane to open in offers only its folder", async () => {
    useHive.setState({ view: { kind: "hive" } });
    show([there("F:\\g\\plan.html", "page")]);
    expect(await screen.findByRole("button", { name: "Show plan.html in its folder" })).toBeDefined();
    expect(screen.queryByRole("button", { name: "Open plan.html" })).toBeNull();
  });

  test("Markdown opens formatted in Hive, read only then", async () => {
    show([there("F:\\g\\notes.md", "text", "# Heading here")]);
    const open = await screen.findByRole("button", { name: "Open notes.md" });
    expect(fake.calls.some((c) => c.startsWith("sentText"))).toBe(false);
    fireEvent.click(open);
    expect(await screen.findByRole("heading", { name: "Heading here" })).toBeDefined();
  });

  test("another file shows its size and its folder, with nothing to open it", async () => {
    show([there("F:\\g\\tool.exe", "other")]);
    fireEvent.click(await screen.findByRole("button", { name: "Show tool.exe in its folder" }));
    expect(fake.calls).toContain("revealSent F:\\g\\tool.exe");
    expect(screen.getByText("2 KB")).toBeDefined();
    expect(screen.queryByRole("button", { name: "Open tool.exe" })).toBeNull();
  });

  test("a file since deleted says so, a picture too, and offers nothing", async () => {
    show([{ path: "F:\\g\\old.png", size: 5 }], 1);
    expect(await screen.findByText("This file is gone.")).toBeDefined();
    expect(screen.queryByRole("button", { name: /old\.png/ })).toBeNull();
    expect(fake.calls.some((c) => c.startsWith("sentPicture"))).toBe(false);
    expect(screen.getByText(/1 more could not be read/)).toBeDefined();
  });
});

test("a card is never folded away with the calls around it", () => {
  const plain = (id: string): ToolCall => ({ ...call([], null, 0, id), name: "Read", result: null });
  const blocks = [plain("a"), plain("b"), call([{ path: "F:\\a.png", size: 1 }], null, 0, "sent"), plain("c"), plain("d")].map((c) => ({ kind: "tool" as const, ...c }));
  const item = { id: "i", body: { kind: "reply", apiError: null, blocks } } as unknown as Item;
  const rows = foldRows([{ kind: "item", item }], () => undefined, false);
  expect(rows.map((r) => r.kind)).toEqual(["fold", "item", "fold"]);
});

test("a size reads as a person says it", () => {
  expect([sizeText(900), sizeText(48959), sizeText(2025938)]).toEqual(["900 bytes", "48 KB", "1.9 MB"]);
});
