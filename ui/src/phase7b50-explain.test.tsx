// Phase 7b.50: a command in plain words. Describe swaps a row's command for its agent's own
// description; Explain, on a click, asks the local model Settings picked; a card offers Explain
// beside its command. Core's half is `crates/hive-core/tests/phase7b50_explain.rs`.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test } from "vitest";
import { CardRow } from "./chat/LiveRows";
import { ToolRow } from "./chat/ToolRow";
import { commandIn } from "./chat/Words";
import { LocalServers } from "./chrome/LocalServers";
import { createFake, type Fake } from "./fake";
import type { LocalServer, PermissionCard, ToolCall } from "./generated/core";
import { setIpc } from "./ipc";
import { useHive } from "./store";

const initial = useHive.getState();
const QWEN: LocalServer = { id: "qwen", name: "Qwen", url: "http://localhost:8080", model: "q", context: 65536, sessions: null };
const LS = "ls -la | wc -l";
let fake: Fake;

async function settle(explainServer: string | null) {
  fake.settingsState = { ...fake.settingsState, localServers: [QWEN], explainServer };
  useHive.setState({ settings: fake.settingsState });
}

beforeEach(async () => {
  useHive.setState(initial, true);
  fake = createFake({ now: Date.now() });
  setIpc(fake);
  await settle("qwen");
});

afterEach(() => cleanup());

function call(input: Record<string, unknown>, more: Partial<ToolCall> = {}): ToolCall {
  const text = JSON.stringify(input);
  return {
    id: "t1",
    name: "Bash",
    subject: String(input.command ?? "").split("\n")[0]!,
    agent: null,
    background: false,
    job: null,
    jobState: null,
    time: null,
    input: { text, fullLen: text.length, source: { offset: 0, len: 1, block: 0 } },
    result: null,
    reports: [],
    ...more,
  } as ToolCall;
}

const row = (c: ToolCall) => render(<ToolRow session="s" call={c} root={null} />);
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const asked = () => fake.calls.filter((c) => c.startsWith("explainCommand"));

test("Describe swaps the command for the agent's own description and back, asking no model", () => {
  row(call({ command: LS, description: "Count the files" }));
  expect(screen.getByText(LS)).toBeTruthy();
  fireEvent.click(button("Describe"));
  expect(screen.queryByText(LS)).toBeNull();
  expect(screen.getByText("Count the files")).toBeTruthy();
  expect(screen.getByText("The description is the agent's own.")).toBeTruthy();
  fireEvent.click(button("Command"));
  expect(screen.getByText(LS)).toBeTruthy();
  expect(asked()).toEqual([]);
});

test("Explain asks on a click, says whose words they are, and is kept for the same command elsewhere", async () => {
  const { unmount } = row(call({ command: LS }));
  fireEvent.click(button("Describe"));
  // With no words yet, the command stays in view.
  expect(screen.getByText(LS)).toBeTruthy();
  expect(screen.getByText("The agent gave no description.")).toBeTruthy();
  fireEvent.click(button("Explain"));
  const said = within(await screen.findByRole("group", { name: "Explained by Qwen" }));
  expect(said.getByText("Changes: nothing, it only reads.").className).toBe("explained-changes");
  expect(said.getByText("Reads the folder.").className).toBe("explained-step");
  expect(said.getByText(/A model can be wrong/)).toBeTruthy();
  expect(asked()).toEqual([`explainCommand ${asked()[0]!.split(" ")[1]} Bash ${LS}`]);
  unmount();
  row(call({ command: LS }, { id: "t2" }));
  fireEvent.click(button("Describe"));
  expect(screen.getByRole("group", { name: "Explained by Qwen" })).toBeTruthy();
  expect(asked()).toHaveLength(1);
});

test("a working one can be cancelled, and its late answer is dropped", async () => {
  let answer: (text: string) => void = () => {};
  fake.explanations[LS] = new Promise<string>((r) => (answer = r));
  row(call({ command: LS }));
  fireEvent.click(button("Describe"));
  fireEvent.click(button("Explain"));
  await screen.findByText("Qwen is reading the command…");
  fireEvent.click(button("Cancel"));
  expect(button("Explain")).toBeTruthy();
  expect(fake.calls).toContain(`cancelExplain ${asked()[0]!.split(" ")[1]}`);
  answer("Too late.");
  await new Promise((r) => setTimeout(r, 10));
  expect(screen.queryByText("Too late.")).toBeNull();
});

test("cancelling Explain again brings back the answer it had", async () => {
  row(call({ command: LS }));
  fireEvent.click(button("Describe"));
  fireEvent.click(button("Explain"));
  await screen.findByRole("group", { name: "Explained by Qwen" });
  fake.explanations[LS] = new Promise<string>(() => {});
  fireEvent.click(button("Explain again"));
  fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
  expect(screen.getByRole("group", { name: "Explained by Qwen" })).toBeTruthy();
});

// Review of 7b.50, finding 6.
test("Explain again that fails keeps the answer it had and says why", async () => {
  row(call({ command: LS }));
  fireEvent.click(button("Describe"));
  fireEvent.click(button("Explain"));
  await screen.findByRole("group", { name: "Explained by Qwen" });
  fake.explanations[LS] = new Error("connect ECONNREFUSED");
  fireEvent.click(button("Explain again"));
  expect((await screen.findByRole("alert")).textContent).toBe("connect ECONNREFUSED");
  expect(screen.getByRole("group", { name: "Explained by Qwen" })).toBeTruthy();
  delete fake.explanations[LS];
  fireEvent.click(button("Explain again"));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

test("a failure says why and can be tried again", async () => {
  fake.explanations[LS] = new Error("connect ECONNREFUSED");
  row(call({ command: LS }));
  fireEvent.click(button("Describe"));
  fireEvent.click(button("Explain"));
  expect((await screen.findByRole("alert")).textContent).toBe("connect ECONNREFUSED");
  delete fake.explanations[LS];
  fireEvent.click(button("Try again"));
  await screen.findByRole("group", { name: "Explained by Qwen" });
});

test("with no model picked it points to Settings and asks nothing", async () => {
  await settle(null);
  row(call({ command: LS }));
  fireEvent.click(button("Describe"));
  expect(screen.queryByRole("button", { name: "Explain" })).toBeNull();
  fireEvent.click(button("Open Settings"));
  expect(useHive.getState().settingsSection).toBe("local");
  await useHive.getState().explain("Bash", LS);
  expect(asked()).toEqual([]);
});

test("a cut input is read whole first, a background shell has Describe, and another tool has none", async () => {
  const whole = { command: `${LS}\n${"# more\n".repeat(10)}`, description: "The whole of it" };
  const text = JSON.stringify(whole);
  const reads: string[] = [];
  fake.payload = async (session) => {
    reads.push(session);
    return { kind: "text", text };
  };
  const cut = call(whole, { job: "shell", input: { text: text.slice(0, 20), fullLen: text.length, source: { offset: 5, len: 1, block: 0 } } });
  const { unmount } = row(cut);
  expect(reads).toEqual([]);
  fireEvent.click(button("Describe"));
  await waitFor(() => expect(screen.getByText("The whole of it")).toBeTruthy());
  expect(reads).toEqual(["s"]);
  unmount();
  row(call({ file_path: "a.ts" }, { name: "Read", subject: "a.ts" }));
  expect(screen.queryByRole("button", { name: "Describe" })).toBeNull();
});

test("each engine's command is found, with its shell only where it is known", () => {
  expect(commandIn("PowerShell", '{"command":"ls"}')).toEqual({ command: "ls", shell: "PowerShell", description: null });
  // Codex's are named Bash whatever runs them.
  expect(commandIn("Bash", '{"command":"ls","cwd":"C:/x"}')?.shell).toBeNull();
  expect(commandIn("run_command", '{"CommandLine":"ls"}')).toEqual({ command: "ls", shell: null, description: null });
  // A card's input cut short is never explained in part.
  expect(commandIn("Bash", '{"command":"ls && rm -r')).toBeNull();
  expect(commandIn("Read", '{"command":"ls"}')).toBeNull();
  expect(commandIn("Bash", "null")).toBeNull();
});

test("Settings picks the server, and removing it takes the pick", async () => {
  await settle(null);
  render(<LocalServers />);
  const pick = screen.getByRole("combobox", { name: "Commands are explained by" }) as HTMLSelectElement;
  expect(pick.value).toBe("");
  fireEvent.change(pick, { target: { value: "qwen" } });
  await waitFor(() => expect(useHive.getState().settings?.explainServer).toBe("qwen"));
  fireEvent.click(button("Remove"));
  await waitFor(() => expect(useHive.getState().settings?.explainServer).toBeNull());
});

test("a card's command stays in view beside its explanation, which answers nothing", async () => {
  const card = (input: string): PermissionCard => ({ requestId: "r1", toolUseId: "t1", tool: "Bash", title: null, description: "Count", input, rule: null, blockedPath: null, sinceMs: 0, agentId: null, questions: [] });
  const { rerender } = render(<CardRow session="s" card={card(JSON.stringify({ command: LS }))} />);
  fireEvent.click(button("Explain"));
  await screen.findByRole("group", { name: "Explained by Qwen" });
  expect(screen.getByText(LS)).toBeTruthy();
  expect(button("Allow once")).toBeTruthy();
  expect(fake.calls.filter((c) => c.startsWith("answer"))).toEqual([]);
  // One cut short is not explained in part.
  rerender(<CardRow session="s" card={card(`{"command":"${LS} && rm`)} />);
  expect(screen.queryByRole("button", { name: /Explain/ })).toBeNull();
});
