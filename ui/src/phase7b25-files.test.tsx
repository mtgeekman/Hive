// Phase 7b.25, item 251 (decided with the user 2026-11-10): the preview opens files, from the
// user and from sessions: a file: address, a path on one of this machine's drives, or one on a
// network share. Core's half is `preview_tools::preview_address`; the shell's, `Nav::may_go`.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import pageScript from "../../src-tauri/src/preview_page.js?raw";
import { App } from "./App";
import { createFake, type Fake } from "./fake";
import { setIpc } from "./ipc";
import { previewAddress, useHive } from "./store";
import { findTile } from "./testTiles";

const initial = useHive.getState();
let fake: Fake;

beforeEach(() => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
});

afterEach(() => cleanup());

describe("what the preview reads as a file", () => {
  test("a path on a drive or a share, or a file: address, is the file: address the page reports", () => {
    expect(previewAddress("  F:\\Insight\\Honda-Insight-2000-2006\\jobs\\2026-11-09-hatch-removal-installation.html ")).toBe(
      "file:///F:/Insight/Honda-Insight-2000-2006/jobs/2026-11-09-hatch-removal-installation.html",
    );
    expect(previewAddress("C:/Users/me/My Pages/a b.html")).toBe("file:///C:/Users/me/My%20Pages/a%20b.html");
    // A path's own %, # and ? stay in the file's name, as core reads them.
    expect(previewAddress("C:\\notes\\100% #1?.html")).toBe("file:///C:/notes/100%25%20%231%3F.html");
    expect(previewAddress("\\\\nas\\share\\job.html")).toBe("file://nas/share/job.html");
    expect(previewAddress("file:///F:/a.html")).toBe("file:///F:/a.html");
    // A web address as typed, as before.
    expect(previewAddress(" http://localhost:3000 ")).toBe("http://localhost:3000");
    for (const refused of ["", "not an address", "F:", "F:\\", "\\\\nas", "file:///", "http://", "javascript:alert(1)", "relative\\path.html"]) {
      expect(previewAddress(refused), refused).toBeNull();
    }
  });
});

describe("the preview pane", () => {
  test("a path typed in the address bar opens as its file", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    fireEvent.click(await screen.findByRole("button", { name: "Preview" }));
    const pane = await screen.findByRole("region", { name: "Preview" });
    fireEvent.change(within(pane).getByRole("textbox", { name: "Address" }), { target: { value: "F:\\jobs\\hatch.html" } });
    fireEvent.click(within(pane).getByRole("button", { name: "Go" }));
    expect(within(pane).queryByRole("alert")).toBeNull();
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("previewOpenTab") && c.includes("file:///F:/jobs/hatch.html"))).toBe(true));
  });

  test("a link to a file offers the preview", async () => {
    render(<App />);
    fireEvent.click(await findTile("atlas"));
    await waitFor(() => expect(useHive.getState().view.kind).toBe("session"));
    expect(useHive.getState().canPreview("file:///F:/jobs/hatch.html")).toBe(true);
    // A link to a share's file is not offered it since 7b.42 (decided 2026-11-30): the address
    // bar takes one the user types.
    expect(useHive.getState().canPreview("\\\\nas\\jobs\\hatch.html")).toBe(false);
    act(() => useHive.getState().openInPreview("F:\\jobs\\hatch.html"));
    await waitFor(() => expect(fake.calls.some((c) => c.startsWith("previewOpenTab") && c.includes("file:///F:/jobs/hatch.html"))).toBe(true));
  });
});

type PageScript = {
  isLocal(protocol: string, hostname: string): boolean;
  allows(protocol: string, hostname: string, hosts: string[] | null, closed: string[]): boolean;
};

describe("the page script's gate on a file", () => {
  const page = () => (0, eval)(pageScript) as PageScript;
  const CLOSED = ["claude.ai", "claude.com", "anthropic.com"];

  test("a file on this machine's drives is local; one on a share is on its server", () => {
    const p = page();
    expect(p.isLocal("file:", "")).toBe(true);
    expect(p.isLocal("file:", "localhost")).toBe(true);
    expect(p.isLocal("file:", "nas")).toBe(false);
    expect(p.allows("file:", "", [], CLOSED)).toBe(true);
    // A share is acted on only once the user allowed its server, as a web host.
    expect(p.allows("file:", "nas", [], CLOSED)).toBe(false);
    expect(p.allows("file:", "nas", ["nas"], CLOSED)).toBe(true);
    expect(p.allows("file:", "nas", null, CLOSED)).toBe(true);
  });
});
