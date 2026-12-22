// The Settings page's local model servers (Phase 7b.26, item 258, decided with the user
// 2026-11-11): the user's own servers (llama.cpp and the like, serving Anthropic's API), which a
// new session can start on from its model picker. Each is a name, an address, the model it serves
// and its context window; its key goes from the field here to the Windows Credential Manager and
// never comes back: the page is told only whether one is saved. Test asks the server one question
// through Claude Code itself.

import { useEffect, useState } from "react";
import type { LocalServer } from "../generated/core";
import { errorText, ipc, type KeyChange } from "../ipc";
import { useHive } from "../store";

const NO_SERVERS: LocalServer[] = [];
const NO_RECORDS: Record<string, string> = {};

/** The context window a new server starts with, which most local models take. */
const DEFAULT_CONTEXT = 65_536;

/** Hive's id for a server named `name`, unlike every id in `taken`: what core keeps it under. */
export function serverId(name: string, taken: string[]): string {
  const base =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 28)
      .replace(/-+$/, "") || "server";
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}

type Form = { id: string | null; name: string; url: string; model: string; context: string; sessions: string; key: string; removeKey: boolean };

const EMPTY: Form = { id: null, name: "", url: "", model: "", context: String(DEFAULT_CONTEXT), sessions: "", key: "", removeKey: false };

function formOf(server: LocalServer): Form {
  return {
    id: server.id,
    name: server.name,
    url: server.url,
    model: server.model,
    context: String(server.context),
    sessions: server.sessions === null ? "" : String(server.sessions),
    key: "",
    removeKey: false,
  };
}

/** Which server's model explains a command, on Explain's click (7b.50). */
function ExplainServer({ servers }: { servers: LocalServer[] }) {
  const picked = useHive((s) => s.settings?.explainServer ?? null);
  const pick = useHive((s) => s.setExplainServer);
  return (
    <>
      <label className="settings-row">
        <span>Commands are explained by</span>
        <select value={picked ?? ""} onChange={(e) => void pick(e.target.value === "" ? null : e.target.value)}>
          <option value="">None</option>
          {servers.map((s) => (
            <option key={s.id} value={s.id}>
              {s.name}
            </option>
          ))}
        </select>
      </label>
      <p className="settings-note">
        A command's row has Describe, which shows its agent's own description; Explain there, and on a permission card, asks this model what the command does. The command's
        text goes to that server, only when you click. Answers are kept until Hive closes. A larger model takes longer and is wrong less often.
      </p>
    </>
  );
}

export function LocalServers() {
  const servers = useHive((s) => s.settings?.localServers) ?? NO_SERVERS;
  const recorded = useHive((s) => s.settings?.localSessions) ?? NO_RECORDS;
  const save = useHive((s) => s.saveLocalServer);
  const remove = useHive((s) => s.removeLocalServer);
  const [keys, setKeys] = useState<Record<string, boolean>>({});
  const [form, setForm] = useState<Form | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [tests, setTests] = useState<Record<string, { ok: boolean; text: string } | "running">>({});

  const ids = servers.map((s) => s.id).join(" ");
  useEffect(() => {
    let gone = false;
    for (const id of ids.split(" ").filter(Boolean)) {
      ipc()
        .localKeySaved(id)
        .then((saved) => !gone && setKeys((now) => ({ ...now, [id]: saved })))
        .catch(() => {});
    }
    return () => {
      gone = true;
    };
  }, [ids, saving]);

  async function submit() {
    if (!form) return;
    const context = Number(form.context.replace(/[,_\s]/g, ""));
    if (!Number.isInteger(context)) {
      setProblem("A context window is a whole number of tokens.");
      return;
    }
    // Empty is no limit (7b.31); core checks the range.
    const limit = form.sessions.trim();
    const sessions = limit === "" ? null : Number(limit);
    if (sessions !== null && !Number.isInteger(sessions)) {
      setProblem("Sessions at once is a whole number, or empty for no limit.");
      return;
    }
    // Never an id a removed server's sessions are recorded to (re-review RR3): they would resume
    // on this one, its model and its key.
    const taken = [...servers.map((s) => s.id), ...Object.values(recorded)];
    const id = form.id ?? serverId(form.name, taken);
    const key: KeyChange = form.removeKey ? { kind: "remove" } : form.key.trim() !== "" ? { kind: "set", key: form.key } : { kind: "keep" };
    setSaving(true);
    try {
      await save({ id, name: form.name, url: form.url, model: form.model, context, sessions }, key);
      setForm(null);
      setProblem(null);
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setSaving(false);
    }
  }

  function test(id: string) {
    setTests((now) => ({ ...now, [id]: "running" }));
    ipc()
      .testLocalServer(id)
      .then((text) => setTests((now) => ({ ...now, [id]: { ok: true, text } })))
      .catch((e) => setTests((now) => ({ ...now, [id]: { ok: false, text: errorText(e) } })));
  }

  const field = (label: string, name: keyof Form, props: { placeholder?: string; type?: string; inputMode?: "numeric" } = {}) => (
    <label className="settings-row">
      <span>{label}</span>
      <input
        className="settings-input"
        type={props.type ?? "text"}
        inputMode={props.inputMode}
        autoComplete="off"
        spellCheck={false}
        placeholder={props.placeholder}
        value={form ? String(form[name]) : ""}
        onChange={(e) => setForm((now) => now && { ...now, [name]: e.target.value })}
      />
    </label>
  );

  return (
    <>
      <p className="settings-note">
        A new session can start on one of your own model servers through Claude Code, from its model picker. A server serves Anthropic's API (llama.cpp's does) and
        every model a session asks for, its subagents' too, goes to the server's model. Its key is kept in the Windows Credential Manager, never in Hive's files,
        and is never shown again. Local sessions count tokens, not dollars.
      </p>
      {servers.length > 0 && (
        <ul className="local-servers" aria-label="Local model servers">
          {servers.map((s) => {
            const result = tests[s.id];
            return (
              <li key={s.id} className="local-server">
                <div className="local-server-head">
                  <strong>{s.name}</strong>
                  <span className="mono settings-value">{s.model}</span>
                </div>
                <div className="mono settings-value">
                  {s.url} · {s.context.toLocaleString("en-US")} tokens · {s.sessions === null ? "" : `${s.sessions} at once · `}
                  {keys[s.id] === undefined ? "" : keys[s.id] ? "key saved" : "no key"}
                </div>
                <div className="local-server-acts">
                  <button type="button" className="button" disabled={result === "running"} onClick={() => test(s.id)}>
                    {result === "running" ? "Testing..." : "Test"}
                  </button>
                  <button
                    type="button"
                    className="button"
                    onClick={() => {
                      setForm(formOf(s));
                      setProblem(null);
                    }}
                  >
                    Edit
                  </button>
                  <button type="button" className="button" onClick={() => void remove(s.id)}>
                    Remove
                  </button>
                </div>
                {result !== undefined && result !== "running" && (
                  <p className={`settings-note${result.ok ? "" : " warn"}`} role="status">
                    {result.ok ? `Answered: ${result.text}` : result.text}
                  </p>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {servers.length > 0 && <ExplainServer servers={servers} />}
      {form === null ? (
        <div className="settings-row">
          <span>Local model servers</span>
          <button
            type="button"
            className="button"
            onClick={() => {
              setForm(EMPTY);
              setProblem(null);
            }}
          >
            Add a server
          </button>
        </div>
      ) : (
        <form
          className="local-server-form"
          aria-label={form.id === null ? "Add a server" : `Edit ${form.name}`}
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          {field("Name", "name", { placeholder: "Qwen on llama" })}
          {field("Address", "url", { placeholder: "http://localhost:8080" })}
          {field("Model id", "model", { placeholder: "the id the server serves" })}
          {field("Context window, in tokens", "context", { inputMode: "numeric" })}
          {field("Sessions at once", "sessions", { inputMode: "numeric", placeholder: "no limit" })}
          {field("Key", "key", { type: "password", placeholder: form.id !== null && keys[form.id] ? "saved; type a new one to replace it" : "none" })}
          {form.id !== null && keys[form.id] && (
            <label className="settings-row">
              <span>Remove the saved key</span>
              <input type="checkbox" checked={form.removeKey} onChange={(e) => setForm((now) => now && { ...now, removeKey: e.target.checked })} />
            </label>
          )}
          {problem && (
            <p className="settings-note warn" role="alert">
              {problem}
            </p>
          )}
          <div className="local-server-acts">
            <button type="submit" className="button accent" disabled={saving}>
              Save
            </button>
            <button
              type="button"
              className="button"
              onClick={() => {
                setForm(null);
                setProblem(null);
              }}
            >
              Cancel
            </button>
          </div>
        </form>
      )}
    </>
  );
}
