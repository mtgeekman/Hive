// Phase 7b.20 close: the launch bench's switch at the user's screen size (2560 x 1400) was over its
// 50 ms budget (p90 52.0 ms), and so was the build the phase started from (50.7 ms). React's
// profiler in the release app put most of entering a session in its replies' Markdown: 6.5 ms at
// p50 and 12.7 ms at p90 of 13.3 and 19.8 ms. `memo` keeps a parse only while a row stays drawn,
// and a switch draws every row anew, so a reply already parsed was parsed again on each visit.

import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, test, vi } from "vitest";

const parses = vi.hoisted(() => ({ texts: [] as string[] }));
vi.mock("react-markdown", async (original) => {
  const real = await original<typeof import("react-markdown")>();
  return {
    ...real,
    default: (options: Parameters<typeof real.default>[0]) => {
      parses.texts.push(String(options.children));
      return real.default(options);
    },
  };
});

import { Markdown, PARSED_KEPT } from "./chat/Markdown";
import { ItemRow } from "./chat/ItemRow";
import type { Item } from "./generated/core";

afterEach(() => {
  cleanup();
  parses.texts.length = 0;
});

describe("a reply's Markdown is parsed once, not on each switch", () => {
  test("drawn again after its row was taken away, it is not parsed again", () => {
    const text = "A **reply** with `code` and a [link](https://example.com).\n\n- one\n- two";
    const first = render(<Markdown text={text} kept />);
    const html = first.container.innerHTML;
    first.unmount();
    const again = render(<Markdown text={text} kept />);
    expect(parses.texts.filter((t) => t === text).length).toBe(1);
    // What is drawn is the same as the first time.
    expect(again.container.innerHTML).toBe(html);
    expect(again.container.querySelector("strong")?.textContent).toBe("reply");
  });

  test("another text is parsed for itself", () => {
    render(<Markdown text="first text" kept />);
    render(<Markdown text="second text" kept />);
    expect(parses.texts).toEqual(["first text", "second text"]);
  });

  test("only so many are kept: the least recently drawn goes first", () => {
    const oldest = "kept text 0";
    render(<Markdown text={oldest} kept />).unmount();
    for (let i = 1; i < PARSED_KEPT; i++) render(<Markdown text={`kept text ${i}`} kept />).unmount();
    // Drawn again, the oldest becomes the newest, so the next one pushes out `kept text 1`.
    render(<Markdown text={oldest} kept />).unmount();
    render(<Markdown text="one more" kept />).unmount();
    parses.texts.length = 0;
    render(<Markdown text={oldest} kept />).unmount();
    render(<Markdown text="kept text 1" kept />).unmount();
    expect(parses.texts).toEqual(["kept text 1"]);
  });

  test("text not kept (a draft's preview, a file, text still streaming) is parsed each time it is drawn", () => {
    render(<Markdown text="a draft" />).unmount();
    render(<Markdown text="a draft" />).unmount();
    expect(parses.texts).toEqual(["a draft", "a draft"]);
  });

  // The re-review's point 3: one parse serves every `runIn`, since its code blocks read RunIn as
  // they are drawn. A shell block's Run shows under a project and not without one.
  test("one kept parse gives a shell block Run under a project and none without", () => {
    const text = "Try this:\n\n```sh\nls -la\n```";
    const without = render(<Markdown text={text} kept />);
    expect(without.queryAllByRole("button", { name: /Type in the terminal/ })).toHaveLength(0);
    without.unmount();
    const within = render(<Markdown text={text} runIn="E:\\Proj" kept />);
    expect(within.getAllByRole("button", { name: "Type in the terminal: ls -la" })).toHaveLength(1);
    within.unmount();
    expect(parses.texts.filter((t) => t === text).length).toBe(1);
  });

  test("a finished reply's row keeps its text's parse", () => {
    const item = {
      id: "r1",
      time: "2026-11-05T10:00:00.000Z",
      body: { kind: "reply", blocks: [{ kind: "text", text: "the **reply** text" }] },
    } as unknown as Item;
    render(<ItemRow session="s" item={item} root={null} />).unmount();
    render(<ItemRow session="s" item={item} root={null} />).unmount();
    expect(parses.texts.filter((t) => t === "the **reply** text").length).toBe(1);
  });
});
