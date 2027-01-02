# Hive

**A Windows desktop GUI for [Claude Code](https://claude.com/product/claude-code).** Every project you have worked on is a tile on a honeycomb, and every session opens as a chat you can read, steer and approve from one window, without a terminal for each.

![The Hive view: projects as hex tiles on a honeycomb, coloured by project, with live sessions glowing](.github/assets/hive.png)

Hive doesn't reimplement Claude Code. It runs your own `claude` CLI as child processes and gives it a better front end, so your login, settings, permission rules, skills and MCP servers all work as they already do. A session can also run on a model server of your own, through `claude`, on OpenAI's Codex, through your own `codex`, or on Google's Antigravity, through your own `agy`.

> **Status:** in daily use by its author and still changing quickly. It is Windows only. Download it from [Releases](https://github.com/mtgeekman/Hive/releases), or build it from source.

## What it does

### See everything at a glance

Hive finds your projects from Claude Code's own session files, so there is nothing to import. Arrange the tiles and group them into painted regions, or let Hive tidy them by activity. The rail beside the chat shows those regions as groups, and groups of your own, which fold and pin. Give a project a name of your own, or put one inside another as a sub-project, shown in its tile and under it in the rail; a right click on the project in the rail hides or shows its sub-projects, and its row still says when one of them needs you. The clock under the rail's arrow narrows it to the projects active in the last 1, 3, 7, 14 or 30 days and back to all; pinned projects, those running or waiting on you, and the one showing always stay. Live sessions glow, and a badge on the taskbar tells you when one needs you. `Ctrl+K` jumps to any project or session.

### A chat built for long sessions

![A session in the chat: the conversation, a permission card asking to run cargo test, and a right panel with the session's side jobs, tool calls and the project's files](.github/assets/chat.png)

- **Permission cards** with Deny, Allow once and Always allow, and **Stop** whenever you need it. A card names the engine asking, and the rule Always allow would add is on the card, not crammed into the button.
- **Side jobs** (subagents and skills) listed beside the conversation, each opening to show what it did, also from its row in the conversation; a background shell's output opens from its row.
- **A suggested next message**, once you turn it on in Settings: after a turn, the empty message box shows what you might send next in grey, and Tab takes it.
- **Restart session** on a session tab's right-click menu starts its process again, so it reads its MCP servers and environment anew.
- **Resume or fork** any session, and pick the model, effort and permission mode from the message box. The picker lists Claude's models before any session is running. New sessions start on the model, effort and permission mode you set in Settings, and a resumed session comes back in the mode it last ran in.
- **Search the whole session** with `Ctrl+F`, not only the rows on screen, even in transcripts hundreds of megabytes long.
- **Right-click menus of Hive's own**: copy a message, or a reply as Markdown; open a tool call or copy its input; stage, unstage or see the diff of a git file. The browser's own menu (Back, Refresh, Print) never shows over Hive; a text box and selected text keep Cut, Copy and Paste.
- **A message sent while Claude works** waits behind the turn, and you can **Edit** it (it comes back to the box), **Cancel** it, or **Send now**, which stops what Claude is doing and answers it at once.
- **Attachments**: drop or paste files and images on the message box, each image shown as itself. A long paste becomes an attachment you can open again from the conversation.
- **Files a session sends you** show as a card in the chat: pictures as themselves, a web page to open in the preview pane, Markdown and text to read in Hive, anything else by its name and folder. Hive reads each where the session saved it and keeps no copy.
- **Runs of tool calls fold to one line**, once you turn on Fold tools by the message box, so a reply doesn't get lost between them. The choice is the session's, and a new one follows its project. Questions, review findings and files sent to you never fold.
- **The project's header** runs across the chat and the pane beside it, so its buttons stay in view; only a narrow window folds them into More.
- **A time on every message and tool call**, with the date when it isn't today. The list of your own messages in a session has a search box that searches each message's whole text. What Hive itself tells a session (news of an agent, a usage limit) shows as one line you can open, and stays out of that list until you ask for it.
- **Usage limits of your own**, in Settings › Usage: for each engine's 5-hour and weekly limit, a share at which working sessions are told to finish their step, save and stop, and a higher one at which Hive stops them. Past that, a message of yours asks first, and Send anyway lets that session go on. Only the limits a session's model uses count for it, and one the engine doesn't report can't be checked. An Antigravity session can't be told while it works, so only the stop ends its turn.
- **Your plan's usage limits** in the top bar, with the week's Fable limit as a third bar once a Fable session reports it, and a breakdown of what fills the context, each list of skills, memory files, MCP tools and agents a click from its whole, with a filter. Past a context size you set, Hive suggests Compact, and can also put a banner over the message box, with Compact and Dismiss. It can also compact a Claude or Codex session by itself once it has sat idle for the minutes you set past its engine's mark, and the row says so.

### Questions you can answer properly

![A question card: Claude asks which error a missing stash should return, with options, a code preview of the option and a box for your own answer](.github/assets/question.png)

When Claude asks you something, you get a real card with the options, a preview of each (the card keeps one size as you move between them), room for your own answer and a note beside each answer. Your picks stay put while you look at another session. When one of your MCP servers asks you something mid-call, you get a card with the form it asked for, and it receives what you fill in, or that you declined, in a Codex session too.

### Every tool call, on the record

![The tool calls sheet: totals by tool, a filter bar and a table of the session's calls with their timing and outcome](.github/assets/calls.png)

Open any tool call to read it whole, see a session's calls as a table or a timeline, filter them, and follow a changed file through each of its edits. On the timeline, a subagent's bar expands to show its own calls under the session's, read only when you ask.

### Watch a project's sessions together

![The Focus view: a project's sessions as large hexes, each ringed by its side jobs, with details of the selected session](.github/assets/focus.png)

The Focus view puts all of one project's sessions side by side, each ringed by its subagents, so you can tell at a glance what is running, what has finished and what is waiting on you. Click a subagent to see what it did. Focus a group from the rail, or add projects, to watch several projects' sessions on one field.

### The commands that matter, one click away

![The Commands dialog: a project's commands grouped into sections that fold, each with Copy and Run buttons](.github/assets/commands.png)

Keep each project's commands in sections you can fold and drag, and run them in that project's built-in terminal, from the dialog or from the quick menu on the Commands button's arrow. Sessions can propose new commands, and nothing changes until you accept. A proposed command can be typed into the terminal for you to try, but Hive never presses Enter on it.

### Your own models, Codex and Antigravity

- **Your own model servers**, added in Settings' Local models: an address, a model id and a context window, with the key kept in the Windows Credential Manager and never in Hive's files, and a Test button. A new session's model picker lists them beside Claude's models. A session on one runs your own `claude` against the server, counts tokens rather than dollars, and offers no Auto mode. Sessions at once caps how many run on a server: an idle one stops to make room, and a start is refused when every one is busy. Show thinking on the Thinking row streams the model's reasoning as it writes.
- **Codex sessions**, with OpenAI's Codex CLI installed and logged in. The model picker lists Codex's models, read from Codex's own list, and Codex sessions sit in the Hive view beside Claude's, opening from Codex's own files without starting anything. A live one streams, asks on cards for commands, file changes, permissions, questions and running an MCP server's tool (Always remembers it for the session), stops and resumes, with its model, effort and one of Read only, Default, Sandboxed, no asking (the Default's sandbox with nothing asked) and Full access, which asks you first. Hive's preview and project tools work in new Codex sessions. Codex's plan limits show in the top bar beside Claude's. An image Codex generates shows in the chat as a row with its picture, and so does one it views. A message you send while Codex works joins the turn it is running, which Codex reads at its next step; a model, effort or mode you pick mid-turn applies from your next message. Codex sessions take text only for now, and count tokens rather than dollars.
- **Antigravity sessions**, with Google's Antigravity CLI (`agy`) installed and logged in. The model picker lists agy's models, thinking levels and modes, and Hive talks to `agy acp` as an ACP client, with all of Hive's tools in the session. Hive keeps its own copy of each session's rows, so a past one opens with nothing started; Load conversation (or Load again) replays agy's own record, Fork starts a new session from one, and Remove from Hive takes one off Hive's list, its copies to the Recycle Bin, while agy keeps the conversation. Images agy makes show under the reply. Antigravity's limits show in the top bar, read after a turn from `agy usage`. A helper agy starts of its own shows in Active agents while it runs.
- **Continue on another model:** a session writes a handoff you can edit, and a new session starts with it on any Claude model, server or Codex model. The prompt it asks with is yours to change in Settings.
- **Agents on other models:** a session can start an agent on one of your servers, a Codex model or an Antigravity model, after you allow it on a card the first time, and then watch it, message it, stop it, or compact a local one. Each agent has a tab in Active agents, whose bar shows how much context the agent is using (against the server's window for a local one). At the foot of that pane you choose, per project, whether its agents ask you, whether those started with everything run sandboxed or with full access with nothing asked, or whether the session that started an agent answers what it asks, whatever the agent was started with, allowing it once or denying it (you can still answer first). Every agent can leave the session that started it a message, which it reads when it next checks on the agent or when the agent's turn ends. Hive messages that session itself when an agent finishes, fails (a spent usage limit included) or waits for permission, with the agent's reply or why it failed, so it need not keep checking. An agent's session stays off the project's session tabs; a folder holding only agents' sessions doesn't show as a project of its own.

### Messages that wait for you

A session can leave you a message that stays until you deal with it, for the decision or surprise an hour into a job you left running. The Messages button in the header counts them, the taskbar button flashes, and nothing pops up over your work. The pane lists every project's messages in one place, over the right panel: reply there and your answer goes to the session with the message quoted, or go to where in the chat it was left, or dismiss it. A session with one already waiting is shown it before it can leave another, so the same thing isn't said twice. Settings › Features switches it off.

### A task list for each project

![The Tasks pane beside a session: the active phase as a card with its progress and its items tagged Now, Next and Later, and a planned phase below](.github/assets/tasks.png)

Each project gets a queue of what is next, in phases and items, in a Tasks pane beside the chat, on by default (Settings › Features turns it off). The header's Tasks button counts the phases with open items and those items, as `p1 t7`. Each phase is a card with its progress, the active one marked; finished phases stay out of the way until Finished phases shows them. Items are tagged Now, Next or Later and say who added and last changed them, you or a session, with a link to that session. Change, reorder, move, drop or delete anything; deleting a phase that still holds items asks first. A session reads the work in hand and changes the list through its own tools, at once and with no card, and can never delete anything. Only you make a phase active: a session asks on a card, and the phases already active stay so, unless you turn on the switch at the foot of the project's Tasks pane, which lets its sessions make a phase active without asking.

### Your project's git, beside the chat

![The git pane beside a session: staged and unstaged changes with their line counts, and the Git button's menu open with Fetch, Pull 1, Push 2 and Commit](.github/assets/git.png)

The Git button in the project's header opens a pane run by your own `git`: the branch (switch or make one), Fetch, Pull and Push with how far behind and ahead you are, your changes to stage and commit, each file's diff, the history, and tags to make and push one at a time. When the repository has other worktrees, a Worktrees menu lists each with its branch and changes: pick one to stage and commit in it, or remove a clean one after a confirmation that lists the ignored files going with it. Hive never forces a removal, and makes no worktrees. Its arrow opens a quick menu of Fetch, Pull, Push and Commit…, and the terminal's folded dock shows the branch and how much changed.

### Chats, for a question or the start of a plan

The Chat entry at the top of the rail, or `Ctrl+Shift+N` from any view, starts a chat: a Claude session that belongs to no project, in plan mode, for a quick question or a plan you haven't given a home yet. Chats run in a folder of their own, `chat` in Hive's folder or one of yours picked in Settings › Projects, and never show as a tile. A chat can use the preview and propose changes to your global CLAUDE.md, skills and agents, and has no project's notes, tasks, files, terminal or git. When a plan is ready, a reply's menu hands it on: Start in project opens a new session in the project you pick, or a new project from a folder, with the reply in its message box, unsent, and Save to project notes adds it to that project's notes once you click Save.

### And also

- **See Hive's tools**: Settings › Hive's tools lists every tool Hive gives its sessions, grouped by what they are for, with who gets each group and when, and a label on each tool that asks you. A search finds one, a switch leaves only those that ask, and the description the model reads is a click away.
- **What a command does, in words**: Describe on a command's row shows the agent's own description in its place. Explain, there and on a permission card, has one of your local models say what the command does and changes, only when you click it. Pick the model in Settings › Local models; a model can be wrong, so a card always keeps the command itself in view.
- **Switch off what you don't use**: the notes, the commands, the git pane, the preview and the messages from sessions each have a switch in Settings › Features, all on by default. Off, a feature's buttons go, and sessions that start then aren't given its tools, which saves tokens in each prompt.
- **A built-in terminal** for each project, under the message box, on `` Ctrl+` ``, with up to eight tabs, each its own shell: leave an app running in one and use git in another. A tab can run PowerShell 7, Windows PowerShell, Git Bash or Command Prompt, whichever you have, and a project's command can say which shell it needs. Each session keeps its own terminal open or closed as you left it.
- **Code Mode sessions**, from Claude Code's experimental mode in a terminal: each script is one row with its description, its code, its output and the tool calls it made. Hive can't resume one itself, so its banner offers Resume in the terminal, with Code Mode on.
- **Run on a code block** in a reply, including a plain one whose lines are all commands on your PATH: running a single line only types it, and you press Enter. Running the whole block presses Enter for each line, after asking you first.
- **Active agents** beside a session: a tab for each subagent that is running or ended in the last minutes, newest on the left, so you can watch several side by side. A running agent's tab pulses and an ended one is dimmed with how it ended, and the header's button counts the agents running. Each tab says when the agent started, how long it has run and its model, and the model it asked for when that was named. Show all lists every agent the session ran, an earlier run's too, as one table of how each stands, its kind, model, start and run time. A subagent a session picks up again with SendMessage shows as running again.
- **hive:// links**: a link to a session, such as a session-search hit, opens it in Hive at its line, once you turn the links on in Settings. A second start of Hive brings the running one forward.
- **Agent Instructions** beside a session, one of its side panes: your CLAUDE.md files, skills and agents, each a tab, with token estimates, undo and a diff of what you have not saved against the file. Optimize asks the session to tighten a CLAUDE.md, in words you can change in Settings. Sessions can read all three and propose changes as cards, each with the session's summary and a marked diff that picks out the changed words; Accept puts a change in the editor, and Accept & Save writes it at once while the editor holds nothing unsaved of that file. A plugin's skills and agents are read-only; you can make new agents.
- **Clean up old sessions**: move one, all of them, or those older than a week, a month or three months, to the Recycle Bin, where you can restore them. A running session never goes.
- **A code review's report** as a ranked list, each finding with its file, its detail a click away, and how it went once that's known. A review run as a forked skill shows its findings under its row, a click away, and its run as it goes.
- **A file browser** in the right panel: a Markdown file opens formatted, and a right click opens a file or folder in Explorer, copies its path, or makes a folder, renames, moves or deletes it (to the Recycle Bin). A text file can be edited and saved there, and an edit you have not saved waits for you.
- **Spend per project**, a **daily goal** on the 7-day limit, and **spend limits** for a day, a week or a month when you log in with an API key or an enterprise account. They count what the CLI recorded in this machine's sessions, so your account's own figure can be higher.
- **A right panel as wide as you like**: drag its edge, or double-click it for the usual width.
- **Sessions can check your usage**: a tool tells a session or an agent how much of its plan's limits is used and when each resets, another engine's too for a session.
- **Lean tools for sessions**: Hive's preview and project tools cost a session less of its context. Their instructions are a third of the size, the CLAUDE.md, skill and agent tools are seven in place of eighteen, a page read answers 6,000 characters unless asked for more, and can come as markdown, as an outline of the page's headings, or as one section of it, and the agent tools are left out when there is nothing to run an agent on.
- **A browser preview** beside the conversation, with tabs, which sessions can drive through Hive's own tools. It opens web pages and files, on your drives or a network share, and a page's sign-in pop-up opens as a small window that hands the sign-in back to the page. Sites other than your own machine, and files outside a session's project folder, need your approval on a card; Claude Code's own data folder is closed to sessions. A session's preview tools work while the preview is out of view or Hive is minimized, and a session can lay a page out at a width and height it asks for, scaled to fit inside the pane, which keeps its size; the bar shows the size and puts the page back on a click. A Markdown view shows the page as a session reads it, with its headings down the side. Each project keeps its side pane (the preview, Active agents, Tasks, git or Agent Instructions) open or closed as you left it, one at a time and all one width.
- **Project notes, a wiki link and a repository link**, which sessions can read, and can change only if you accept. Hive can fill the repository link from the folder's git origin, and for a GitLab or GitHub repository the Repo button's arrow opens its pipelines, jobs and artifacts, or its actions and releases.
- **Remote Control** for a session Hive runs, so you can carry on from your phone. A permission you answer there clears from Hive at once.
- **A settings page** in sections, with a search, for the conversation's font, size, width and background, the terminal's key and shell, and more.

## How it treats your data

- **The CLI is the engine.** Hive never touches the agent loop, tools or context. It never writes Claude Code's transcripts, settings or permission rules, nor Codex's or Antigravity's files: the CLI does every such write, and a test checks that Hive leaves Claude Code's files unchanged. Of Antigravity's files, Hive reads only an image agy made for a session it lists.
- **Hive's own files stay in its own folder**: settings, layout, notes, task lists and the preview's browser profile in a `HiveData` folder beside `hive-app.exe`, so the folder can be moved or copied whole. A Hive you already use keeps `%APPDATA%\Hive` (caches in `%LOCALAPPDATA%\Hive`) until you click Make portable in Settings › About, which copies it beside the exe and restarts; where the exe's folder can't be written, Hive uses AppData and says so. Chats run in a `chat` folder there, or in a folder of yours that already exists; Hive makes no folder outside its own. There are eight exceptions, each your own act. Your Save in the CLAUDE.md editor writes the project's `CLAUDE.md` or your global one. Your Save in the skills editor writes a file that is already in one of your skills. Your Save in the agents editor writes one of your agents, or a new one. Your change in the file browser (a folder, a rename, a move, a delete to the Recycle Bin, or a text file's Save) stays inside the project's folder and never touches Claude Code's own, Codex's, or the CLI's config file. Clean up moves a session's files to the Recycle Bin, never while it is running. And turning on hive:// links in Settings writes the `hive` scheme's key for you in the registry (`HKCU\Software\Classes\hive`), which turning them off takes away. The git pane's buttons (stage, commit, switch or make a branch, make a tag, pull) run your own `git` in the project's repository, never one inside or holding Claude Code's folder. And Save in Settings' Local models keeps a server's key in the Windows Credential Manager, as `Hive/local-server/<id>`. A session can only propose a change to a CLAUDE.md, a skill or an agent, which goes into the editor unsaved, or is saved at once if you click Accept & Save on its card.
- **Sessions say they're Hive's.** On a claude.ai login, Hive starts `claude` with `CLAUDE_CODE_ENTRYPOINT=hive`, in place of the CLI's default `sdk-cli`. In one test on one account, `sdk-cli` used about 1.5x as much of the 5-hour limit per token. Anthropic hasn't explained that gap, so it may not last. Any other login keeps the default.
- **Hive's code makes no network calls and has no telemetry.** Fonts and assets are bundled, and CI fails on a remote address in the frontend. Your conversations go through the `claude` CLI as they always do, a session on your own server through `claude` too, a Codex session through your `codex`, and an Antigravity session through your `agy`. Antigravity's limits are read through `agy usage`, which sends what your Antigravity account's own telemetry setting allows. A page you open in the preview pane is your own browsing. The git pane's Fetch, Pull and Push run your own `git` against origin, only when you click them.
- **A page that fails doesn't take your work with it.** Your sessions and terminals run outside the page you see, so when it crashes Hive loads it again and they carry on. If it stops answering, the window's X offers to reload it. Only text you haven't sent or saved is lost. Hive notes each failure in `page-failures.log` in its folder.
- **Switching views costs nothing.** Changing view or project never starts or stops a process, and never parses an already read transcript again.

## Performance

Hive is meant to stay quick with thousands of sessions on disk, and it has budgets that a bench holds it to. Measured on the author's machine, on their real data, at 2560 x 1400:

| | Measured (p90) | Budget |
| --- | --- | --- |
| Launch to interactive | 1,054 ms | 800 ms |
| Switching view | 46 ms | 50 ms |
| Opening a session, to its newest row | 176 ms | 300 ms |
| Memory with 10 sessions open | 381 MB | 400 MB |

These were taken with a game engine and Blender working on the same machine, and launch is over its budget: half the launches took 815 ms or less. On an idle PC 0.26.1 took 638 ms. This release launches about as fast as the build before its memory work when the two take turns. With the largest session, a very long one, open as well, memory is 416 MB of its own budget of 500.

## Getting started

### You'll need

- Windows, with the WebView2 runtime. Hive is developed on Windows 11, which includes it, and hasn't been tried on Windows 10
- [Claude Code](https://claude.com/product/claude-code), installed and logged in. Hive is tested on versions 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332, 2.1.346, 2.1.353, 2.1.356 and 2.1.358, and shows a banner on any other version
- For Codex sessions, OpenAI's Codex CLI, installed and logged in (optional). Hive is tested on Codex 0.167.2, 0.169.0, 0.177.3, 0.179.0 and 0.180.0
- For Antigravity sessions, Google's Antigravity CLI (`agy`), installed and logged in (optional). Hive is tested on agy 1.5.18, 1.5.21, 1.5.23, 1.5.24, 1.5.30, 1.6.1, 1.6.2 and 1.6.7

### Download

Get `Hive-<version>.exe` from [Releases](https://github.com/mtgeekman/Hive/releases) and run it. It is a single portable file with no installer: put it in a folder of its own, and it keeps your layout, settings, notes, task lists and browser profile in a `HiveData` folder beside it. A Hive you already ran keeps using `%APPDATA%\Hive` until you click Make portable in Settings › About. It isn't code-signed yet, so Windows SmartScreen may warn you the first time.

### Build from source

You'll also need [Rust](https://rustup.rs) with the MSVC Build Tools (the repository pins the toolchain, so run `rustup toolchain install` once in the clone) and [Node.js](https://nodejs.org) 24.

```powershell
git clone https://github.com/mtgeekman/Hive.git
cd Hive/ui
npm ci --ignore-scripts
npm run tauri -- build --no-bundle
```

That builds `target\release\hive-app.exe`. To run it from a stable location, so that later builds don't have to replace a running copy:

```powershell
cargo xtask promote    # copies it to %LOCALAPPDATA%\Programs\Hive\hive-app.exe
```

To try a build beside the Hive you already use, with its own copy of your layout, settings and notes:

```powershell
cargo xtask try
```

### Develop

```powershell
cd ui
npm run dev            # the UI in a plain browser, against a fake backend with demo projects
npm run tauri -- dev   # the whole app, with live reload
```

| Check | Command |
| --- | --- |
| Rust tests | `cargo test --workspace` |
| UI tests | `npm test` in `ui/` |
| Typecheck and lint | `npm run typecheck` and `npm run lint` in `ui/` |
| The project's rule gates | `cargo xtask gates` |
| A session against the real CLI (spends a little usage) | `cargo xtask smoke` |

Tests never call the real CLI. They replay recordings of it through a stand-in, `fake-claude`. Those recordings hold Claude Code's own text, so they aren't in this repository, and the tests that need them fail here; the full suite runs in the private repository this one is mirrored from. Building and running Hive doesn't need them.

To send a change, see [CONTRIBUTING.md](CONTRIBUTING.md).

## How it is built

Hive is a Rust core with a React and TypeScript UI, on [Tauri 2](https://tauri.app).

| Path | What it holds |
| --- | --- |
| `crates/hive-protocol` | The CLI's stream-json and control-channel types, Codex's `app-server` messages, Antigravity's ACP messages, and the process driver |
| `crates/hive-core` | Session index, transcript reader, session engine, layout, settings, notes and task lists. Headless, with no Tauri |
| `crates/hive-platform` | All the Windows-only code: process trees, the taskbar badge, the folder picker |
| `src-tauri` | The thin shell that turns the core into commands and events |
| `ui` | The React front end |
| `tools` | Dev tools: `fake-claude`, `fake-codex` and `fake-agy`, the benches, the fixture recorders and the gates |

The CLI's stream format isn't a documented API and changes between versions, so every parser has a catch-all for what it doesn't recognize and never panics on it. New CLI versions are recorded and replayed before they join the tested list.

## Notes

The screenshots use the app's built-in demo data. This is an independent project, not affiliated with or endorsed by Anthropic. "Claude" and "Claude Code" are Anthropic's names for its products.

Hive is under the [MIT licence](LICENSE). What ships with it is listed, with each licence, in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) and on the settings page.
