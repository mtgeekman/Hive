// The bench mode's live scenario (`cargo xtask live-bench`): the scripted run of the real app
// that the chat verifier names (decided at the Phase 5 open). Against fake-claude and a scratch
// Claude root, it drives two new sessions through the real window: one streams a long reply,
// which Esc stops before another message goes through; the other asks for a permission, which a
// click on Allow once answers. It reports the frame times while the reply streams, whether each
// step happened, and any notice the sessions or the window showed.

import { invoke } from "@tauri-apps/api/core";
import { onTheirWay, unlanded } from "./chat/live";
import { useHive } from "./store";

const STEP_MS = 20_000;

function frame(): Promise<number> {
  return new Promise((resolve) => requestAnimationFrame(resolve));
}

/** Resolves true on the first frame `ready` holds, or false after `ms`. */
async function untilFrame(ready: () => boolean, ms = STEP_MS): Promise<boolean> {
  const end = performance.now() + ms;
  while (!ready()) {
    if (performance.now() > end) return false;
    await frame();
  }
  return true;
}

function viewed(): string {
  const view = useHive.getState().view;
  return view.kind === "session" ? view.session : "";
}

/** Whether nothing of the session's last turn is still waiting for its line. */
function settled(session: string): boolean {
  const s = useHive.getState();
  const items = s.sessions[session]?.items ?? [];
  return (
    items.length > 0 &&
    onTheirWay(s.live[session], items).length === 0 &&
    unlanded(s.overlays[session], items).length === 0 &&
    s.live[session]?.turn.kind === "idle"
  );
}

function replyText(session: string): string {
  const items = useHive.getState().sessions[session]?.items ?? [];
  return items
    .flatMap((item) => (item.body.kind === "reply" ? item.body.blocks : []))
    .map((block) => (block.kind === "text" ? block.text : ""))
    .join(" ");
}

export async function runLive(): Promise<void> {
  const store = useHive;
  const tile = store.getState().overview!.tiles[0]!;
  const cwd = tile.path ?? "";
  const result: Record<string, unknown> = { event: "live" };

  // A: a long reply streams; Esc in the window stops it; the next message goes through.
  store.getState().newSession(tile.key, cwd);
  const a = viewed();
  await frame();
  const frames: number[] = [];
  let watching = true;
  void (async () => {
    let last = await frame();
    while (watching) {
      const now = await frame();
      frames.push(now - last);
      last = now;
    }
  })();
  result.sentA = await store.getState().send(a, "Write the numbers from 1 to 400.", []);
  result.streamed = await untilFrame(() => (store.getState().overlays[a]?.blocks[0]?.text.length ?? 0) > 40);
  // Let it stream a while, then stop it the way the user would.
  await new Promise((resolve) => setTimeout(resolve, 600));
  watching = false;
  result.frameMs = frames;
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  result.stopped = await untilFrame(
    () =>
      settled(a) &&
      (store.getState().sessions[a]?.items ?? []).some((i) => i.body.kind === "notice" && i.body.subtype === "interrupt"),
  );
  result.stayedInChat = store.getState().view.kind === "session";
  result.sentAfter = await store.getState().send(a, "Reply with exactly: after", []);
  result.after = await untilFrame(() => settled(a) && replyText(a).includes("after"));

  // B: a permission card, answered with a click.
  store.getState().newSession(tile.key, cwd);
  const b = viewed();
  await frame();
  result.sentB = await store.getState().send(b, "Use the Bash tool to run: touch hive-probe-allow.txt", []);
  result.cardShown = await untilFrame(() => document.querySelector(".permission-card") !== null);
  const allow = [...document.querySelectorAll<HTMLButtonElement>(".permission-card button")].find(
    (button) => button.textContent === "Allow once",
  );
  allow?.click();
  result.answered = await untilFrame(
    () => settled(b) && document.querySelector(".permission-card") === null && replyText(b).includes("done"),
  );
  result.decision = store.getState().live[b]?.decisions[0]?.choice ?? null;

  const s = store.getState();
  result.notices = [s.live[a]?.notice, s.live[b]?.notice, s.error, s.sessions[a]?.error, s.sessions[b]?.error].filter(
    (n): n is string => typeof n === "string" && n.length > 0,
  );
  await invoke("bench_line", { line: result, last: true });
}
