// The settings page (Phase 7b.5, enhancement settings-page), opened from the top bar over whatever
// view shows; Esc or Close puts the view back as it was. Since item 250 (decided 2026-11-07) it is
// in sections, picked from a list down its left side (a row of tabs in a narrow window):
// Conversation, Sessions, Local models (item 258), Preview and links, Usage, Terminal, Projects, Agent Instructions and
// About. It opens on the section shown last this run, or on one another place asks for (the usage
// bars open Usage); a search box finds a setting by its label in any section. Every setting
// behaves as it did on the one long page.
// Each choice shows at once and is kept in Hive's settings file; the fonts offered are the bundled
// faces and those installed on the machine, listed by the shell, never fetched.

import type { AutoCompact, Features as FeatureSet, HomeInfo } from "../generated/core";
import { type KeyboardEvent as ReactKeyboardEvent, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { HiveTools } from "./HiveTools";
import { LocalServers } from "./LocalServers";
import { compactMark } from "../chat/compact";
import { BUNDLED_FONTS, chatLook, contrast, READ_FONT, READ_GROUND, READ_SIZE, READABLE, REPLY_TEXT } from "../chat/look";
import { codexChoice, codexOf, effortLabel, effortLevels, MODES } from "../chat/live";
import { AGENTS_RECENT_DEFAULT, AGENTS_RECENT_MAX, AGENTS_RECENT_MIN, CHAT_WIDTH_MAX, CHAT_WIDTH_MIN, COMPACT_AT_DEFAULT, COMPACT_AT_MAX, COMPACT_AT_MIN, DEFAULT_HANDOFF_PROMPT, DEFAULT_OPTIMIZE_PROMPT, HANDOFF_PROMPT_MAX, type ModelChoice, OPTIMIZE_PROMPT_MAX, RAIL_RECENT_DAYS } from "../generated/core";
import { daysWords } from "../chat/railRules";
import { errorText, ipc } from "../ipc";
import { defaultShell, type SettingsSection, useHive } from "../store";
import { comboOf, keyLabel, terminalKey } from "../terminal/shortcut";
import "./settings.css";
import { SPEND_COUNTS } from "./spendLimits";
import { UsageLimitsTable } from "./UsageLimits";

/** Grounds offered beside a colour of the user's own; the first is Hive's own. */
export const GROUNDS = [
  { name: "Hive", colour: READ_GROUND },
  { name: "Slate", colour: "#141a21" },
  { name: "Charcoal", colour: "#171717" },
  { name: "Night blue", colour: "#0c1626" },
  { name: "Warm", colour: "#18140f" },
];

/** The text sizes offered, in pixels: as core's `CHAT_FONT_SIZES`. */
const SIZES = Array.from({ length: 14 }, (_, i) => 11 + i);

/** The marks the compact suggestion offers (item 192): every 50k across what core keeps. */
const COMPACT_ATS = Array.from({ length: (COMPACT_AT_MAX - COMPACT_AT_MIN) / 50_000 + 1 }, (_, i) => COMPACT_AT_MIN + i * 50_000);

/** The minutes auto compact may wait (7b.47, t721): under the warm pool's 30, which stops the process first. */
const AUTO_COMPACT_IDLES = [5, 10, 15, 20, 25];

/** The idle minutes offered, with one set some other way kept among them. */
function autoIdles(kept: number): number[] {
  return AUTO_COMPACT_IDLES.includes(kept) ? AUTO_COMPACT_IDLES : [...AUTO_COMPACT_IDLES, kept].sort((x, y) => x - y);
}

/** Auto compact as core starts it (`AutoCompact::default`). */
const AUTO_COMPACT_DEFAULT: AutoCompact = { on: false, idleMinutes: 10, claudeAt: 200_000, codexAt: 180_000 };

/** The marks to offer: the steps, and a mark kept between them as it is (7b.20 review finding 6). */
function compactMarks(kept: number | null): number[] {
  return kept === null || COMPACT_ATS.includes(kept) ? COMPACT_ATS : [...COMPACT_ATS, kept].sort((x, y) => x - y);
}

/** The conversation's width in words (item 189): its column, full width, or how far between. */
export function widthWords(share: number): string {
  if (share <= CHAT_WIDTH_MIN) return "Its column";
  if (share >= CHAT_WIDTH_MAX) return "Full width";
  return `${Math.round((share / CHAT_WIDTH_MAX) * 100)}% of the way to full width`;
}

/**
 * hive:// links (item 244): on, Windows starts Hive for a followed link, which the running Hive
 * opens at its line. Turning it on writes the scheme's key in the user's registry, and off takes
 * it away (spec amendment 2026-11-07); the note says so before the user turns it on.
 */
function HiveLinksRow() {
  const on = useHive((s) => s.settings?.hiveLinks ?? false);
  const setHiveLinks = useHive((s) => s.setHiveLinks);
  const [program, setProgram] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    ipc()
      .hiveLinksProgram()
      .then((p) => !gone && setProgram(p))
      .catch(() => {});
    return () => {
      gone = true;
    };
  }, [on]);
  return (
    <>
      <label className="settings-row">
        <span>Open hive:// links in Hive</span>
        <input type="checkbox" checked={on} onChange={(e) => void setHiveLinks(e.target.checked)} />
      </label>
      <p className="settings-note">
        A hive:// link (Session History's search hits) opens its session here, at its line. On, Hive writes the hive scheme's key for you in the registry (HKCU\Software\Classes\hive); off takes it away. Nothing else is written.
        {on && program !== null && <> Links start {program}.</>}
      </p>
    </>
  );
}

/** The shell + opens a new terminal tab in (item 243); the arrow beside + opens any shell found. */
function DefaultShellRow() {
  const shells = useHive((s) => s.shells);
  const chosen = useHive((s) => defaultShell(s));
  const setDefaultShell = useHive((s) => s.setDefaultShell);
  if (shells.length === 0) return null;
  return (
    <label className="settings-row">
      <span>New terminals run</span>
      <select value={chosen ?? ""} onChange={(e) => void setDefaultShell(e.target.value === "" ? null : e.target.value)}>
        <option value="">{shells[0]!.label} (the default)</option>
        {shells.slice(1).map((s) => (
          <option key={s.id} value={s.id}>
            {s.label}
          </option>
        ))}
      </select>
    </label>
  );
}

/**
 * The key that opens and closes the terminal dock (Phase 7b.6, item 35, decided 2026-10-28):
 * click it, then press the combination. Core refuses one Hive, WebView2, Windows or the shell
 * already uses, and the reason shows under the row. While it listens, every key stops here (Esc
 * cancels; Tab leaves), so none reaches the window's own keys.
 */
function TerminalKeyRow() {
  const combo = useHive((s) => terminalKey(s.settings));
  const chosen = useHive((s) => s.settings?.terminalKey ?? null);
  const setTerminalKey = useHive((s) => s.setTerminalKey);
  const [listening, setListening] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);

  const choose = (next: string | null) => {
    setRefused(null);
    void setTerminalKey(next).then((why) => setRefused(why && next ? `${keyLabel(next)}: ${why}` : why));
  };

  const onKeyDown = (e: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (!listening || e.key === "Tab") return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.shiftKey) {
      setListening(false);
      return;
    }
    const pressed = comboOf(e.nativeEvent);
    // A modifier alone waits for the key; the Windows key's combinations are Windows'.
    if (pressed === null || e.metaKey) return;
    setListening(false);
    choose(pressed);
  };

  return (
    <>
      <div className="settings-row">
        <span>Open and close the terminal</span>
        <button
          type="button"
          className={`button settings-key mono${listening ? " listening" : ""}`}
          aria-label={`Terminal key, ${listening ? "press the keys" : keyLabel(combo)}`}
          onClick={() => {
            setRefused(null);
            setListening(true);
          }}
          onKeyDown={onKeyDown}
          onBlur={() => setListening(false)}
        >
          {listening ? "Press the keys…" : keyLabel(combo)}
        </button>
        {chosen !== null && (
          <button type="button" className="button" onClick={() => choose(null)}>
            Reset
          </button>
        )}
      </div>
      {refused !== null && (
        <p className="settings-note warn" role="alert">
          {refused}
        </p>
      )}
      {chosen?.startsWith("Ctrl+Alt+") && (
        <p className="settings-note warn">
          On many keyboard layouts Ctrl+Alt is AltGr, so these keys may also type a character. If they do, choose others.
        </p>
      )}
      <p className="settings-note">
        Click the key, then press the combination you want. A program with a system-wide shortcut on the same keys takes them before Hive sees them.
      </p>
    </>
  );
}

/**
 * The model and effort a new session starts with (item 180). The models are those a running
 * session's CLI offers; with none running, the one kept still shows. A resumed session keeps what
 * it ran with.
 */
function SessionDefaults() {
  const model = useHive((s) => s.settings?.defaultModel ?? null);
  const effort = useHive((s) => s.settings?.defaultEffort ?? null);
  const setDefaults = useHive((s) => s.setSessionDefaults);
  const mode = useHive((s) => s.settings?.defaultMode ?? null);
  const setMode = useHive((s) => s.setDefaultMode);
  const running = useHive((s) => Object.values(s.live).find((l) => (l.info?.models.length ?? 0) > 0)?.info?.models ?? null);
  // With none running, Claude Code's catalog (7b.31); and Codex's models, so a Codex model can be
  // the default too (7b.31), each named as the pickers name it.
  const catalog = useHive((s) => s.claudeCatalog);
  const models = running ?? (catalog !== null && !("failed" in catalog) ? catalog : NO_MODELS);
  const codexRead = useHive((s) => s.codexModels);
  const loadCodexModels = useHive((s) => s.loadCodexModels);
  const loadClaudeModels = useHive((s) => s.loadClaudeModels);
  useEffect(() => {
    loadCodexModels();
    loadClaudeModels();
  }, [loadCodexModels, loadClaudeModels]);
  const codexModels = useMemo(
    () => (codexRead !== null && !("failed" in codexRead) ? codexRead.models.map((m) => ({ ...m, value: codexChoice(m.value) })) : NO_MODELS),
    [codexRead],
  );
  const known = [...models, ...codexModels].some((m) => m.value === model);
  const kept = model === null || known ? [] : [{ value: model, label: codexOf(model) ?? model, description: null, efforts: [], resolved: null }];
  const levels = effortLevels([...models, ...codexModels], model, null);
  const efforts = effort !== null && !levels.includes(effort) ? [effort, ...levels] : levels;
  const setCompactAt = useHive((s) => s.setCompactAt);
  const compactAt = useHive((s) => s.settings?.compactAt ?? null);
  const compactBanner = useHive((s) => s.settings?.compactBanner ?? false);
  const setCompactBanner = useHive((s) => s.setCompactBanner);
  const autoCompact = useHive((s) => s.settings?.autoCompact ?? AUTO_COMPACT_DEFAULT);
  const setAutoCompact = useHive((s) => s.setAutoCompact);
  const promptSuggestions = useHive((s) => s.settings?.promptSuggestions ?? false);
  const setPromptSuggestions = useHive((s) => s.setPromptSuggestions);
  const setAgentsRecent = useHive((s) => s.setAgentsRecent);
  const agentsRecent = useHive((s) => s.settings?.agentsRecent ?? AGENTS_RECENT_DEFAULT);
  return (
    <>
      <section aria-labelledby="settings-new-sessions">
      <h3 id="settings-new-sessions">New sessions</h3>
      <label className="settings-row">
        <span>Model</span>
        <select value={model ?? ""} onChange={(e) => void setDefaults(e.target.value || null, effort)}>
          <option value="">The CLI's default</option>
          {kept.map((m) => (
            <option key={m.value} value={m.value}>
              {m.label}
            </option>
          ))}
          {codexModels.length > 0 ? (
            <>
              <optgroup label="Claude">
                {models.map((m) => (
                  <option key={m.value} value={m.value}>
                    {m.label || m.value}
                  </option>
                ))}
              </optgroup>
              <optgroup label="Codex">
                {codexModels.map((m) => (
                  <option key={m.value} value={m.value}>
                    {m.label || m.value}
                  </option>
                ))}
              </optgroup>
            </>
          ) : (
            models.map((m) => (
              <option key={m.value} value={m.value}>
                {m.label || m.value}
              </option>
            ))
          )}
        </select>
      </label>
      <label className="settings-row">
        <span>Effort</span>
        <select value={effort ?? ""} onChange={(e) => void setDefaults(model, e.target.value || null)}>
          <option value="">The CLI's default</option>
          {efforts.map((level) => (
            <option key={level} value={level}>
              {effortLabel(level)}
            </option>
          ))}
        </select>
      </label>
      <label className="settings-row">
        <span>Permission mode</span>
        <select aria-label="Permission mode" value={mode ?? ""} onChange={(e) => void setMode(e.target.value || null)}>
          <option value="">The CLI's default</option>
          {MODES.map((m) => (
            <option key={m.value} value={m.value}>
              {m.label}
            </option>
          ))}
        </select>
      </label>
      <p className="settings-note">
        A new session starts on these, and its message box can still change them. A Codex model makes a new session Codex's, on Codex's Default preset. A resumed session keeps the model it ran on, and the permission mode it last used.
        {models.length === 0 && " The models listed are those a running session offers; with none running, the one kept still shows."}
      </p>
      </section>

      <h3>While a session runs</h3>
      <label className="settings-row">
        <span>Suggest compacting</span>
        <input type="checkbox" checked={compactAt !== null} onChange={(e) => void setCompactAt(e.target.checked ? COMPACT_AT_DEFAULT : null)} />
        <select aria-label="Past how many tokens" value={compactAt ?? COMPACT_AT_DEFAULT} disabled={compactAt === null} onChange={(e) => void setCompactAt(Number(e.target.value))}>
          {compactMarks(compactAt).map((tokens) => (
            <option key={tokens} value={tokens}>
              {`past ${compactMark(tokens)} tokens`}
            </option>
          ))}
        </select>
      </label>
      <p className="settings-note">A session past it has its Compact stand out and a mark on its tab. On its own this only suggests; to have Hive compact a session itself, turn on Compact an idle session below. People report compacting at 400k to 500k does better than waiting for a full context.</p>
      <label className="settings-row">
        <span>Also a banner over the message box</span>
        <input type="checkbox" checked={compactBanner} disabled={compactAt === null} onChange={(e) => setCompactBanner(e.target.checked)} />
      </label>

      <label className="settings-row">
        <span>Compact an idle session</span>
        <input type="checkbox" checked={autoCompact.on} onChange={(e) => void setAutoCompact({ ...autoCompact, on: e.target.checked })} />
        <select
          aria-label="After how many minutes idle"
          value={autoCompact.idleMinutes}
          disabled={!autoCompact.on}
          onChange={(e) => void setAutoCompact({ ...autoCompact, idleMinutes: Number(e.target.value) })}
        >
          {autoIdles(autoCompact.idleMinutes).map((minutes) => (
            <option key={minutes} value={minutes}>
              {`after ${minutes} minutes idle`}
            </option>
          ))}
        </select>
      </label>
      <label className="settings-row">
        <span>A Claude session past</span>
        <select aria-label="Claude's mark" value={autoCompact.claudeAt} disabled={!autoCompact.on} onChange={(e) => void setAutoCompact({ ...autoCompact, claudeAt: Number(e.target.value) })}>
          {compactMarks(autoCompact.claudeAt).map((tokens) => (
            <option key={tokens} value={tokens}>
              {`${compactMark(tokens)} tokens`}
            </option>
          ))}
        </select>
      </label>
      <label className="settings-row">
        <span>A Codex session past</span>
        <select aria-label="Codex's mark" value={autoCompact.codexAt} disabled={!autoCompact.on} onChange={(e) => void setAutoCompact({ ...autoCompact, codexAt: Number(e.target.value) })}>
          {compactMarks(autoCompact.codexAt).map((tokens) => (
            <option key={tokens} value={tokens}>
              {`${compactMark(tokens)} tokens`}
            </option>
          ))}
        </select>
      </label>
      <p className="settings-note">
        Hive sends a running session /compact (Codex its own compaction) once it has sat idle that long with its last reply past the mark, then not again until you send it a message. The chat tags the compaction as automatic. Keep Claude's mark under the CLI's own, near 400k, and Codex's under its window, 258k on the models tested. A session whose process has stopped is left alone.
      </p>

      <label className="settings-row">
        <span>Suggest a next prompt</span>
        <input type="checkbox" checked={promptSuggestions} onChange={(e) => void setPromptSuggestions(e.target.checked)} />
      </label>
      <p className="settings-note">After each turn Claude suggests what you might send next, in grey in the empty message box; Tab takes it, Enter sends it. Each suggestion is one more model request, so it uses your plan. A session takes the change when its process next starts (or on Restart session).</p>

      <label className="settings-row">
        <span>Ended agents stay</span>
        <input
          type="range"
          min={AGENTS_RECENT_MIN}
          max={AGENTS_RECENT_MAX}
          step={5}
          value={agentsRecent}
          aria-label="Minutes an ended agent keeps its tab"
          onChange={(e) => {
            const minutes = Number(e.target.value);
            void setAgentsRecent(minutes === AGENTS_RECENT_DEFAULT ? null : minutes);
          }}
        />
        <span className="settings-value">{agentsRecent} minutes</span>
      </label>
      <p className="settings-note">How long a subagent that has ended keeps its tab in the Active agents pane beside the chat. A running one always has its tab.</p>
    </>
  );
}

const NO_MODELS: ModelChoice[] = [];

/**
 * What the CLAUDE.md pane's Optimize button asks (item 165). It is kept as the box is left, or the
 * page closed, or another section shown, not as it is typed in, since an empty box goes back to
 * the default.
 */
function OptimizePrompt() {
  const saved = useHive((s) => s.settings?.optimizePrompt ?? null);
  const setPrompt = useHive((s) => s.setOptimizePrompt);
  const at = useHive((s) => s.settingsAt === "optimize");
  return (
    <PromptBox
      title="CLAUDE.md"
      label="What Optimize asks the session"
      saved={saved}
      fallback={DEFAULT_OPTIMIZE_PROMPT}
      max={OPTIMIZE_PROMPT_MAX}
      keep={setPrompt}
      at={at}
      note="Hive adds which file the pane is showing. Empty the box to go back to the default."
    />
  );
}

/**
 * What "Continue on another model" asks the session for its handoff (item 266, the user's request
 * of 2026-11-12), kept as the Optimize prompt is.
 */
function HandoffPrompt() {
  const saved = useHive((s) => s.settings?.handoffPrompt ?? null);
  const setPrompt = useHive((s) => s.setHandoffPrompt);
  return (
    <PromptBox
      title="Handoff"
      label="What a handoff asks the session"
      saved={saved}
      fallback={DEFAULT_HANDOFF_PROMPT}
      max={HANDOFF_PROMPT_MAX}
      keep={setPrompt}
      at={false}
      note="Continue on another model sends this; the session's whole reply is the handoff, which you can edit before it goes. Empty the box to go back to the default."
    />
  );
}

/** A prompt kept in Settings: as the box is left, or the page closed, or another section shown. */
function PromptBox({
  title,
  label,
  saved,
  fallback,
  max,
  keep: setPrompt,
  at,
  note,
}: {
  title: string;
  label: string;
  saved: string | null;
  fallback: string;
  max: number;
  keep: (prompt: string | null) => Promise<void>;
  at: boolean;
  note: string;
}) {
  const [text, setText] = useState(saved ?? fallback);
  const box = useRef<HTMLTextAreaElement>(null);
  const keep = useRef(() => {});
  useLayoutEffect(() => {
    keep.current = () => {
      const blank = text.trim() === "" || text === fallback;
      const next = blank ? null : text;
      if (next !== saved) void setPrompt(next);
      if (text.trim() === "") setText(fallback);
    };
  });
  useEffect(() => () => keep.current(), []);
  useEffect(() => {
    if (!at) return;
    box.current?.focus();
    box.current?.scrollIntoView?.({ block: "center" });
  }, [at]);
  return (
    <>
      <h3>{title}</h3>
      <label className="settings-prompt">
        <span>{label}</span>
        <textarea
          ref={box}
          rows={6}
          maxLength={max}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onBlur={() => keep.current()}
        />
      </label>
      <p className="settings-note">{note}</p>
    </>
  );
}

/** Hive's licence, and those of what ships in it, read only when asked for (item 166). */
function Licences() {
  const [text, setText] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <>
      <div className="settings-row">
        <span>Licences</span>
        <span className="settings-value">Hive is under the MIT licence. It ships with other people's work, each under its own.</span>
      </div>
      {text === null ? (
        <button
          type="button"
          className="button"
          onClick={() => {
            setProblem(null);
            ipc().thirdPartyNotices().then(setText, (e: unknown) => setProblem(errorText(e)));
          }}
        >
          Show third-party notices
        </button>
      ) : (
        <pre className="settings-notices" tabIndex={0}>
          {text}
        </pre>
      )}
      {problem !== null && <p className="settings-note warn">{problem}</p>}
    </>
  );
}

/**
 * One spend limit (item 211), in dollars as typed, saved once it is typed in whole: as the box loses
 * the focus or on Enter. Saved at each key, a "0" on the way to "0.50" cleared the box and each
 * partial figure was kept as a limit (review finding 10). Empty or not above 0 is no limit.
 */
function SpendLimitRow({ period }: { period: "day" | "week" | "month" }) {
  const limits = useHive((s) => s.settings?.spendLimits ?? null);
  const setSpendLimits = useHive((s) => s.setSpendLimits);
  const kept = limits?.[period] ?? null;
  const [typed, setTyped] = useState(kept === null ? "" : String(kept / 1e6));
  const box = useRef<HTMLInputElement>(null);
  // A limit read or set elsewhere shows, unless the box is being typed in (re-review 2).
  useEffect(() => {
    if (document.activeElement !== box.current) setTyped(kept === null ? "" : String(kept / 1e6));
  }, [kept]);
  const keep = () => {
    if (!limits) return;
    const value = Number(typed);
    const micros = typed.trim() === "" || !(value > 0) ? null : Math.round(value * 1e6);
    if (micros !== kept) void setSpendLimits({ ...limits, [period]: micros });
  };
  // Closing the page (Esc) takes the box with no blur: what was typed is kept then too (re-review 1).
  const latest = useRef(keep);
  useLayoutEffect(() => {
    latest.current = keep;
  });
  useEffect(() => () => latest.current(), []);
  return (
    <label className="settings-row">
      <span>{`Spend limit for a ${period}, in dollars (an API key or enterprise login)`}</span>
      <input
        type="number"
        min={0}
        step="0.01"
        ref={box}
        value={typed}
        onChange={(e) => setTyped(e.target.value)}
        onBlur={keep}
        onKeyDown={(e) => {
          if (e.key === "Enter") keep();
        }}
      />
    </label>
  );
}

/** Words a setting is found by besides its label, for a search in other words than the page's. */
const ALSO: Record<string, string> = {
  "New terminals run": "shell bash powershell pwsh cmd command prompt",
  "Open and close the terminal": "shortcut key dock",
  "Open hive:// links in Hive": "session history registry scheme",
  "Ended agents stay": "active agents subagent",
  "Suggest compacting": "context tokens",
  "Suggest a next prompt": "prompt suggestions ghost tab",
  "Compact an idle session": "auto compact automatic idle minutes tokens mark codex",
  "Background": "colour color theme",
  "Font": "typeface",
  "Width": "column",
  "Licences": "license notices third-party",
  "What Optimize asks the session": "claude.md prompt",
};
/**
 * The page's sections (item 250, decided 2026-11-07), in the list's order, each with the labels of
 * its settings, which the search box reads. A test checks each label is a setting's in its section.
 */
export const SECTIONS = [
  { id: "conversation", label: "Conversation", settings: ["Font", "Text size", "Background", "Width"] },
  { id: "sessions", label: "Sessions", settings: ["Model", "Effort", "Permission mode", "Suggest compacting", "Compact an idle session", "Suggest a next prompt", "Ended agents stay"] },
  { id: "local", label: "Local models", settings: ["Local model servers"] },
  { id: "preview", label: "Preview and links", settings: ["A link clicked opens in", "Open hive:// links in Hive", "Preview tabs a project may hold", "Sessions may publish artifacts to claude.ai"] },
  {
    id: "usage",
    label: "Usage",
    settings: [
      "Daily goal on the 7-day limit, % a day",
      "Tell me when usage comes close to the goal",
      "How close, in points",
      "Spend limit for a day, in dollars (an API key or enterprise login)",
      "Spend limit for a week, in dollars (an API key or enterprise login)",
      "Spend limit for a month, in dollars (an API key or enterprise login)",
      "Usage limits to wind down and stop at, in % used",
    ],
  },
  { id: "terminal", label: "Terminal", settings: ["Open and close the terminal", "New terminals run"] },
  { id: "projects", label: "Projects", settings: ["Add project opens in", "New chats start in", "The rail shows"] },
  { id: "instructions", label: "Agent Instructions", settings: ["What Optimize asks the session", "What a handoff asks the session"] },
  { id: "features", label: "Features", settings: ["Task lists", "Notes", "Commands", "Git", "Preview"] },
  { id: "tools", label: "Hive's tools", settings: ["Hive's MCP tools"] },
  { id: "about", label: "About", settings: ["Version", "Hive's files", "Licences"] },
] as const satisfies readonly { id: SettingsSection; label: string; settings: readonly string[] }[];

/** The settings whose label holds `query`, across every section, in the list's order. */
export function settingsMatching(query: string): { section: SettingsSection; sectionLabel: string; setting: string }[] {
  const q = query.trim().toLowerCase();
  if (q === "") return [];
  const finds = (setting: string, section: string) => `${setting} ${ALSO[setting] ?? ""} ${section}`.toLowerCase().includes(q);
  return SECTIONS.flatMap((s) => s.settings.filter((setting) => finds(setting, s.label)).map((setting) => ({ section: s.id, sectionLabel: s.label, setting })));
}

/** The row on the page whose label is `setting`: its first control takes the focus. */
function focusSetting(body: HTMLElement | null, setting: string) {
  const rows = [...(body?.querySelectorAll<HTMLElement>(".settings-row, .settings-prompt") ?? [])];
  const row = rows.find((r) => r.querySelector(":scope > span")?.textContent === setting);
  row?.scrollIntoView?.({ block: "center" });
  row?.querySelector<HTMLElement>("input, select, textarea, button")?.focus();
}

export function SettingsPage() {
  const section = useHive((s) => s.settingsSection);
  const setSection = useHive((s) => s.setSettingsSection);
  const close = () => useHive.getState().setSettingsOpen(false);
  const [query, setQuery] = useState("");
  const heading = useRef<HTMLHeadingElement>(null);
  const body = useRef<HTMLDivElement>(null);
  // A hit picked waits for its section to draw, then takes the focus to its setting.
  const picked = useRef<string | null>(null);
  useEffect(() => {
    if (!useHive.getState().settingsAt) heading.current?.focus();
  }, []);
  useEffect(() => {
    if (picked.current === null || query !== "") return;
    focusSetting(body.current, picked.current);
    picked.current = null;
  }, [section, query]);
  const hits = settingsMatching(query);
  const shown = SECTIONS.find((s) => s.id === section) ?? SECTIONS[0];
  const list = useRef<HTMLDivElement>(null);
  // Arrows move along the list and show the section they reach, Home and End go to its ends.
  const move = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const at = SECTIONS.findIndex((s) => s.id === shown.id);
    const next =
      e.key === "ArrowDown" || e.key === "ArrowRight" ? (at + 1) % SECTIONS.length
      : e.key === "ArrowUp" || e.key === "ArrowLeft" ? (at + SECTIONS.length - 1) % SECTIONS.length
      : e.key === "Home" ? 0
      : e.key === "End" ? SECTIONS.length - 1
      : null;
    if (next === null) return;
    e.preventDefault();
    setSection(SECTIONS[next]!.id);
    list.current?.querySelectorAll<HTMLButtonElement>("[role=tab]")[next]?.focus();
  };

  return (
    <div className="settings-page" role="dialog" aria-modal="true" aria-labelledby="settings-title">
      <div className="settings-bar">
        <h1 id="settings-title" ref={heading} tabIndex={-1}>
          Settings
        </h1>
        <button type="button" className="button" onClick={close} title="Esc">
          Close
        </button>
      </div>
      <div className="settings-frame">
        <nav className="settings-nav" aria-label="Settings sections">
          <input
            type="search"
            className="settings-search"
            placeholder="Search settings"
            aria-label="Search settings"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <div className="settings-tabs" role="tablist" aria-orientation="vertical" aria-label="Sections" ref={list} onKeyDown={move}>
            {SECTIONS.map((s) => (
              <button
                key={s.id}
                type="button"
                role="tab"
                id={`settings-tab-${s.id}`}
                aria-selected={s.id === shown.id && query.trim() === ""}
                aria-controls="settings-panel"
                tabIndex={s.id === shown.id ? 0 : -1}
                onClick={() => {
                  setQuery("");
                  setSection(s.id);
                }}
              >
                {s.label}
              </button>
            ))}
          </div>
        </nav>
        <div className="settings-body" ref={body}>
          {query.trim() !== "" ? (
            <section className="settings-section" aria-label="Settings found">
              <h2>{hits.length === 0 ? "No setting matches" : `Settings matching “${query.trim()}”`}</h2>
              <ul className="settings-hits">
                {hits.map((h) => (
                  <li key={`${h.section}/${h.setting}`}>
                    <button
                      type="button"
                      className="settings-hit"
                      onClick={() => {
                        setQuery("");
                        setSection(h.section);
                        picked.current = h.setting;
                      }}
                    >
                      <span>{h.setting}</span>
                      <span className="settings-hit-where">{h.sectionLabel}</span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ) : (
            <section className="settings-section" id="settings-panel" role="tabpanel" aria-labelledby={`settings-${shown.id}`}>
              <h2 id={`settings-${shown.id}`}>{shown.label}</h2>
              <SectionBody section={shown.id} />
            </section>
          )}
        </div>
      </div>
    </div>
  );
}

/** One section's settings. */
function SectionBody({ section }: { section: SettingsSection }) {
  const settings = useHive((s) => s.settings);
  // Not before the settings arrive: some start from them, and write what they hold when they go.
  if (section === "conversation") return <ConversationLook />;
  if (section === "sessions") return settings ? <SessionDefaults /> : null;
  if (section === "local") return settings ? <LocalServers /> : null;
  if (section === "preview") return <PreviewAndLinks />;
  if (section === "usage") return <UsageSettings />;
  if (section === "terminal")
    return (
      <>
        <TerminalKeyRow />
        <DefaultShellRow />
      </>
    );
  if (section === "projects") return <ProjectsSettings />;
  // The handoff's prompt is an agent instruction too (the user, 2026-11-12).
  if (section === "instructions")
    return settings ? (
      <>
        <OptimizePrompt />
        <HandoffPrompt />
      </>
    ) : null;
  if (section === "features") return <Features />;
  if (section === "tools") return <HiveTools />;
  return <About />;
}

/** Parts of Hive the user turns on or off: the task lists (7b.33) and the notes, commands, git
 * pane and preview (7b.45), each on by default. */
function Features() {
  const settings = useHive((s) => s.settings);
  const setTaskLists = useHive((s) => s.setTaskLists);
  const setFeature = useHive((s) => s.setFeature);
  return (
    <>
      <label className="settings-row">
        <span>Task lists</span>
        <input type="checkbox" checked={settings?.taskLists ?? false} onChange={(e) => void setTaskLists(e.target.checked)} />
      </label>
      <p className="settings-note">
        Each project&apos;s queue of what is next, in phases and items: a Tasks button in the project&apos;s header, and tools a session reads and changes it with. Off,
        sessions are not given those tools, and the lists stay as they are until you turn it on again. A session already running keeps what it started with until its
        process next starts.
      </p>
      {FEATURE_ROWS.map(([name, label]) => (
        <label key={name} className="settings-row">
          <span>{label}</span>
          <input type="checkbox" checked={settings?.features?.[name] ?? true} onChange={(e) => void setFeature(name, e.target.checked)} />
        </label>
      ))}
      <p className="settings-note">
        Each off hides its buttons and panes (Notes takes the wiki and repository links with it), and sessions that start from then on are not given its tools, which
        saves tokens in each of their prompts; the git pane has none. The commands stay with the notes off. Nothing is deleted: turned on again, each is as it was.
      </p>
    </>
  );
}

/** The features' switches (7b.45, t552), on by default. */
const FEATURE_ROWS: readonly [keyof FeatureSet, string][] = [
  ["notes", "Notes"],
  ["commands", "Commands"],
  ["git", "Git"],
  ["preview", "Preview"],
  ["inbox", "Messages from sessions"],
];

/** How a session's conversation reads: its font, size, background and width. */
function ConversationLook() {
  const settings = useHive((s) => s.settings);
  const fonts = useHive((s) => s.fonts);
  const fontsError = useHive((s) => s.fontsError);
  const setChatFont = useHive((s) => s.setChatFont);
  const setChatGround = useHive((s) => s.setChatGround);
  const setChatWidth = useHive((s) => s.setChatWidth);
  const font = settings?.chatFont ?? null;
  const size = settings?.chatFontSize ?? null;
  const ground = settings?.chatGround ?? null;
  const width = settings?.chatWidth ?? CHAT_WIDTH_MIN;
  const installed = (fonts ?? []).filter((f) => !BUNDLED_FONTS.includes(f));
  // A font kept from before that is no longer installed still shows as chosen.
  const missing = font !== null && !BUNDLED_FONTS.includes(font) && fonts !== null && !fonts.includes(font);
  const readable = contrast(REPLY_TEXT, ground ?? READ_GROUND) >= READABLE;
  return (
    <>
      <p className="settings-note">How a session's conversation reads. The rail, the panels and the Hive view keep their own look.</p>
      <label className="settings-row">
        <span>Font</span>
        <select
          value={font ?? ""}
          onChange={(e) => void setChatFont(e.target.value === "" ? null : e.target.value, size)}
        >
          <option value="">{`Hive's own (${READ_FONT})`}</option>
          <optgroup label="Bundled with Hive">
            {BUNDLED_FONTS.filter((f) => f !== READ_FONT).map((f) => (
              <option key={f} value={f}>
                {f}
              </option>
            ))}
          </optgroup>
          {missing && (
            <optgroup label="Chosen before">
              <option value={font}>{`${font} (not installed)`}</option>
            </optgroup>
          )}
          {installed.length > 0 && (
            <optgroup label="Installed on this computer">
              {installed.map((f) => (
                <option key={f} value={f}>
                  {f}
                </option>
              ))}
            </optgroup>
          )}
        </select>
      </label>
      {fonts === null && <p className="settings-note">Reading the installed fonts…</p>}
      {fontsError !== null && <p className="settings-note warn">{`The installed fonts could not be read: ${fontsError}`}</p>}

      <label className="settings-row">
        <span>Text size</span>
        <select
          value={size === null ? "" : String(size)}
          onChange={(e) => void setChatFont(font, e.target.value === "" ? null : Number(e.target.value))}
        >
          <option value="">{`Hive's own (${READ_SIZE} px)`}</option>
          {SIZES.map((px) => (
            <option key={px} value={String(px)}>
              {`${px} px`}
            </option>
          ))}
        </select>
      </label>

      <div className="settings-row" role="radiogroup" aria-label="Background">
        <span>Background</span>
        <div className="settings-grounds">
          {GROUNDS.map((g) => {
            const chosen = (ground ?? READ_GROUND) === g.colour;
            return (
              <button
                key={g.name}
                type="button"
                role="radio"
                aria-checked={chosen}
                className={`settings-swatch${chosen ? " chosen" : ""}`}
                title={g.name}
                aria-label={g.name}
                style={{ background: g.colour }}
                onClick={() => void setChatGround(g.colour === READ_GROUND ? null : g.colour)}
              />
            );
          })}
          <label className="settings-own">
            <input
              type="color"
              aria-label="A colour of your own"
              value={ground ?? READ_GROUND}
              onChange={(e) => void setChatGround(e.target.value === READ_GROUND ? null : e.target.value)}
            />
            <span>Your own</span>
          </label>
        </div>
      </div>
      {!readable && <p className="settings-note warn">Text may be hard to read on this background.</p>}

      <div className="settings-preview" style={chatLook(settings)} aria-label="Preview">
        <div className="settings-preview-ground">
          <div className="prompt-bubble">How does the rail decide its order?</div>
          <div className="reply-body">
            <p>Pinned projects come first, in the order you put them, then the live ones, then the rest by when they were last active.</p>
          </div>
        </div>
      </div>

      <label className="settings-row">
        <span>Width</span>
        <input
          type="range"
          className="settings-range"
          min={CHAT_WIDTH_MIN}
          max={CHAT_WIDTH_MAX}
          step={50}
          value={width}
          aria-valuetext={widthWords(width)}
          onChange={(e) => {
            const share = Number(e.target.value);
            void setChatWidth(share === CHAT_WIDTH_MIN ? null : share);
          }}
        />
        <span className="settings-value">{widthWords(width)}</span>
      </label>
      <p className="settings-note">From the conversation's own column up to the full width beside the panels, for every session.</p>
    </>
  );
}

/** Where a link opens, hive:// links, the preview's tabs and artifacts. */
function PreviewAndLinks() {
  const settings = useHive((s) => s.settings);
  const setLinkClick = useHive((s) => s.setLinkClick);
  const setPreviewTabCap = useHive((s) => s.setPreviewTabCap);
  const setArtifacts = useHive((s) => s.setArtifacts);
  const linkClick = settings?.linkClick ?? "browser";
  const tabCap = settings?.previewTabCap ?? 8;
  return (
    <>
      <label className="settings-row">
        <span>A link clicked opens in</span>
        <select value={linkClick} onChange={(e) => void setLinkClick(e.target.value === "preview" ? "preview" : "browser")}>
          <option value="browser">Your browser</option>
          <option value="preview">The preview beside the session</option>
        </select>
      </label>
      <p className="settings-note">A right click on a link offers both. Links that are not web addresses, and links outside a session, open in the browser. A published artifact opens in the preview either way.</p>

      <HiveLinksRow />

      <label className="settings-row">
        <span>Preview tabs a project may hold</span>
        <select value={tabCap} onChange={(e) => void setPreviewTabCap(Number(e.target.value))}>
          {Array.from({ length: 20 }, (_, i) => i + 1).map((n) => (
            <option key={n} value={n}>
              {n}
            </option>
          ))}
        </select>
      </label>
      <p className="settings-note">Lowering it closes no tab: new ones wait until a project holds fewer.</p>

      <label className="settings-row">
        <span>Sessions may publish artifacts to claude.ai</span>
        <input type="checkbox" checked={settings?.artifacts ?? false} onChange={(e) => void setArtifacts(e.target.checked)} />
      </label>
      <p className="settings-note">
        Gives a session /design, /slides and the Artifact tools. Pages are private to your account until you share them. In auto mode a session can
        publish without asking. A session already running keeps what it started with, on or off, until its process next starts; a new session follows the switch at once.
      </p>
    </>
  );
}

/** The daily goal on the 7-day limit and the spend limits. */
function UsageSettings() {
  const setUsageGoal = useHive((s) => s.setUsageGoal);
  const goal = useHive((s) => s.settings?.usageGoal ?? null);
  // Clearing the box on the way to another number takes the goal off and must not lose the rest.
  const lastGoal = useRef(goal);
  useEffect(() => {
    if (goal !== null) lastGoal.current = goal;
  }, [goal]);
  return (
    <>
      <label className="settings-row">
        <span>Daily goal on the 7-day limit, % a day</span>
        <input
          type="number"
          min={1}
          max={100}
          value={goal?.perDay ?? ""}
          onChange={(e) => {
            const value = e.target.valueAsNumber;
            if (e.target.value === "" || value === 0) void setUsageGoal(null);
            else if (Number.isInteger(value) && value >= 1 && value <= 100) void setUsageGoal({ perDay: value, notify: lastGoal.current?.notify ?? false, within: lastGoal.current?.within ?? 5 });
          }}
        />
      </label>
      <label className="settings-row">
        <span>Tell me when usage comes close to the goal</span>
        <input type="checkbox" disabled={!goal} checked={goal?.notify ?? false} onChange={(e) => goal && void setUsageGoal({ ...goal, notify: e.target.checked })} />
      </label>
      <label className="settings-row">
        <span>How close, in points</span>
        <input
          type="number"
          min={1}
          max={50}
          disabled={!goal?.notify}
          value={goal?.within ?? 5}
          onChange={(e) => {
            const value = e.target.valueAsNumber;
            if (goal && Number.isInteger(value) && value >= 1 && value <= 50) void setUsageGoal({ ...goal, within: value });
          }}
        />
      </label>
      {/* For a login with no plan bars (item 211): its bars show where the plan's would. */}
      {(["day", "week", "month"] as const).map((p) => (
        <SpendLimitRow key={p} period={p} />
      ))}
      <p className="settings-note">{SPEND_COUNTS}</p>
      <p className="settings-note">
        14% a day uses 98% of the plan in a week. The 7d bar shows what is left of today's goal in green, and what is over it in red. A day counts from when the 7-day window started, not from
        midnight. Usage is as of the CLI's last report, after a reply in a session Hive runs, and nothing is stopped by the goal.
      </p>
      <UsageLimitsTable />
    </>
  );
}

/** The folder Add project opens in. */
function ProjectsSettings() {
  const folder = useHive((s) => s.settings?.projectFolder ?? null);
  const setProjectFolder = useHive((s) => s.setProjectFolder);
  const chooseProjectFolder = useHive((s) => s.chooseProjectFolder);
  return (
    <>
      <div className="settings-row">
        <span>Add project opens in</span>
        <span className="settings-folder mono">{folder ?? "Wherever Windows opens it"}</span>
        <button type="button" className="button" onClick={() => void chooseProjectFolder()}>
          Choose…
        </button>
        {folder !== null && (
          <button type="button" className="button" onClick={() => void setProjectFolder(null)}>
            Reset
          </button>
        )}
      </div>
      {folder !== null && <p className="settings-note">A folder that is gone by then is passed over: the picker opens where Windows would.</p>}
      <ChatFolderSetting />
      <RailRecentSetting />
    </>
  );
}

/** The rail's recent filter (7b.47), as its clock button and that button's menu set it. */
function RailRecentSetting() {
  const recent = useHive((s) => s.settings?.railRecent ?? { on: false, days: 7 });
  const setRailRecent = useHive((s) => s.setRailRecent);
  return (
    <>
      <label className="settings-row">
        <span>The rail shows</span>
        <select
          aria-label="The rail shows"
          value={recent.on ? String(recent.days) : "all"}
          onChange={(e) => void setRailRecent(e.target.value === "all" ? { ...recent, on: false } : { on: true, days: Number(e.target.value) })}
        >
          <option value="all">All projects</option>
          {RAIL_RECENT_DAYS.map((d) => (
            <option key={d} value={d}>
              {`Projects active in the last ${daysWords(d)}`}
            </option>
          ))}
        </select>
      </label>
      <p className="settings-note">The clock button under the rail's arrow switches between all projects and the recent ones; right-click it to change the days. Pinned projects, a project running a session or waiting on you, and the one showing always stay.</p>
    </>
  );
}

/**
 * The folder new chats start in (7b.40): Hive's own `chat` folder, or one of the user's that
 * exists; the folders chats used before are listed, as their chats stay under Chat.
 */
function ChatFolderSetting() {
  const current = useHive((s) => s.overview?.chat.folder ?? null);
  const chosen = useHive((s) => s.settings?.chatFolder ?? null);
  const before = useHive((s) => s.settings?.chatFoldersBefore ?? NO_FOLDERS);
  const setChatFolder = useHive((s) => s.setChatFolder);
  const chooseChatFolder = useHive((s) => s.chooseChatFolder);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <>
      <div className="settings-row">
        <span>New chats start in</span>
        <span className="settings-folder mono">{current ?? "Hive's own chat folder"}</span>
        <button type="button" className="button" aria-label="Choose the folder new chats start in" onClick={() => void chooseChatFolder().then(setProblem)}>
          Choose…
        </button>
        {chosen !== null && (
          <button type="button" className="button" onClick={() => void setChatFolder(null).then(setProblem)}>
            Use the default
          </button>
        )}
      </div>
      {problem !== null && (
        <p className="settings-note warn" role="alert">
          {problem}
        </p>
      )}
      <p className="settings-note">Chats belong to no project. Choose a folder that already exists; Hive makes no folder outside its own.</p>
      {before.length > 0 && (
        <div className="settings-row">
          <span>Earlier chat folders</span>
          <ul className="settings-folders mono" aria-label="Earlier chat folders">
            {before.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
        </div>
      )}
      {before.length > 0 && <p className="settings-note">Their chats stay under Chat.</p>}
    </>
  );
}

const NO_FOLDERS: string[] = [];

/** Where Hive keeps its files (7b.46): beside the exe (portable), AppData, or a folder HIVE_DATA
 * names; on AppData, Make portable moves them beside the exe, Hive restarting to do it. */
function HomeFiles() {
  const [info, setInfo] = useState<HomeInfo | null>(null);
  const [moving, setMoving] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    ipc()
      .homeInfo()
      .then((i) => !gone && setInfo(i))
      .catch(() => {});
    return () => {
      gone = true;
    };
  }, []);
  if (info === null) return null;
  const kind = info.kind === "portable" ? "portable, beside hive-app.exe" : info.kind === "appData" ? "in AppData" : "in the folder HIVE_DATA names";
  const move = () => {
    setMoving(true);
    setFailed(null);
    ipc()
      .makePortable()
      .catch((e: unknown) => {
        setFailed(String(e));
        setMoving(false);
      });
  };
  return (
    <>
      <div className="settings-row">
        <span>Hive&apos;s files</span>
        <span className="settings-value mono" title={info.data}>
          {info.data}
        </span>
      </div>
      <p className="settings-note">{`Settings, layout, notes, task lists and the preview's browser profile, ${kind}.`}</p>
      {info.portable !== null && (
        <>
          <div className="settings-row">
            <span>Make portable</span>
            <button type="button" className="button" disabled={moving} onClick={move}>
              {moving ? "Restarting…" : "Make portable"}
            </button>
          </div>
          <p className="settings-note">
            {`Copies them to ${info.portable}, beside hive-app.exe, and restarts Hive there, so the folder holds everything and can be moved or copied whole. The AppData copies stay as they are, as a backup you can delete. Nothing may be running: no turn, no terminal command, no Remote Control and no unsaved editor.`}
          </p>
          {failed !== null && (
            <p className="settings-note warn" role="alert">
              {failed}
            </p>
          )}
        </>
      )}
    </>
  );
}

/** Hive's version and Claude Code's, Hive's files, and the licences (item 250). */
function About() {
  const [version, setVersion] = useState<string | null>(null);
  const cli = useHive((s) => s.cli.version);
  useEffect(() => {
    let gone = false;
    ipc()
      .hiveVersion()
      .then((v) => !gone && setVersion(v))
      .catch(() => {});
    return () => {
      gone = true;
    };
  }, []);
  const claude = cli.kind === "tested" || cli.kind === "untested" ? cli.version : cli.kind === "checking" ? "being checked" : "not found";
  return (
    <>
      <div className="settings-row">
        <span>Version</span>
        <span className="settings-value mono">{version === null ? "Hive" : `Hive ${version}`}</span>
      </div>
      <p className="settings-note">{`Claude Code ${claude}.`}</p>
      <HomeFiles />
      <Licences />
    </>
  );
}
