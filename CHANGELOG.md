# Changelog

What each release of Hive brought, newest first. Each entry is that release's notes, the
message of its annotated tag, which is also the GitHub release's text.

## 0.26.2 (2027-01-01)

Hive 0.26.2 makes sure Codex asks you, and not its own AI reviewer, before it acts, and uses less memory with many sessions open. Update if you use Codex 0.180.0.

- **Codex asks you again**. Codex 0.180.0 lets its own AI reviewer answer a permission request in some sessions, so a command could run without a card in Hive. Hive now tells Codex that you're the one who answers
- **A message you sent no longer stays at the bottom as "Sending"**, or stacks up there with others, in a session with a long history
- **Codex's "Reconnecting" notice clears** once Codex carries on, and an error from a Codex subagent no longer shows on the session that started it
- **Sending a message clears the last error** above the message box in Codex and Antigravity sessions, as it already did for Claude
- **Less memory with many sessions open**: 372 MB instead of 455 with ten open on the author's PC, by keeping the text of tool calls compressed
- **Codex's own reviewer no longer shows as a session**, or makes the folder it worked in show up as a project you didn't add
- Tested on Claude Code 2.1.358, Codex 0.180.0 and Antigravity 1.6.7

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332, 2.1.346, 2.1.353, 2.1.356 and 2.1.358, and shows a banner on any other version. It is tested on Codex 0.167.2, 0.169.0, 0.177.3, 0.179.0 and 0.180.0, and on Antigravity 1.5.18, 1.5.21, 1.5.23, 1.5.24, 1.5.30, 1.6.1, 1.6.2 and 1.6.7.

## 0.26.1 (2026-12-30)

Hive 0.26.1 brings its window back when the page inside it crashes or hangs, without ending your sessions.

- **A crashed page loads again by itself**. After three tries in five minutes Hive stops and asks you, so it doesn't loop on a PC that is out of memory
- **The window's X always works**. With something running and a page that doesn't answer, Hive asks in a Windows box after 3 seconds: Reload the page, Close Hive or Keep waiting. Before, X did nothing and your only way out was Task Manager
- **Your work keeps running** through a reload: sessions, agents, terminals and cards waiting on you. Message text and attachments you haven't sent, and unsaved text in an editor, are lost with the page
- **A log of these failures**, `page-failures.log` in Hive's data folder: what failed and what Hive did, with nothing from your sessions
- **Open in Explorer** shows a file inside a project's subfolder, instead of opening your OneDrive or Documents folder
- Closing a preview page's sign-in window with its X no longer closes Hive

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332, 2.1.346, 2.1.353 and 2.1.356, and shows a banner on any other version. It is tested on Codex 0.167.2, 0.169.0, 0.177.3 and 0.179.0, and on Antigravity 1.5.18, 1.5.21, 1.5.23, 1.5.24, 1.5.30, 1.6.1 and 1.6.2.

## 0.26.0 (2026-12-28)

Hive 0.26.0 lets a session leave you a message that waits for you, winds working sessions down at a usage limit you set, and folds runs of tool calls out of the way.

- **Messages**: a session can leave you a message that stays until you reply or dismiss it, for the decision that comes up an hour into a job you left running. The header counts them and the taskbar button flashes; nothing pops up. A reply goes to that session with the message quoted. Settings › Features switches it off
- **Usage limits of your own** in Settings › Usage: at a share you set, working sessions are told to finish their step, save and stop, and at a higher one Hive stops them. Past that, your own message asks first, with Send anyway. An Antigravity session can't be told while it works, so only the stop ends its turn
- **Fold tools**, by the message box, folds each run of tool calls to one line, for that session or a project's new ones. What Hive tells a session is one line too, and stays out of the list of your messages until you ask for it
- **Files a session sends you** show as a card in the chat: pictures as themselves, web pages to open in the preview, text to read in Hive, anything else by its folder. The card shows the file as it is now, not a copy
- **The session that started an agent decides** for every agent now, those started with edits or read only included, and sees more of a long request than its first 400 characters
- **Sessions and agents can check your usage limits** and when they reset
- **The right panel's width** can be dragged
- **Permission cards** name the engine an agent runs on, and an agent's bar the mode it was started with
- Going back: once this version has saved your settings, 0.25.0 can read them but not save changes to them

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332, 2.1.346, 2.1.353 and 2.1.356, and shows a banner on any other version. It is tested on Codex 0.167.2, 0.169.0, 0.177.3 and 0.179.0, and on Antigravity 1.5.18, 1.5.21, 1.5.23, 1.5.24, 1.5.30, 1.6.1 and 1.6.2.

## 0.25.0 (2026-12-22)

Hive 0.25.0 tells a session when an agent it started finishes, fails or needs permission, shows your repository's other worktrees, and can say in words what a command does.

- **Hive messages the session that started an agent** when the agent's turn ends, with its reply (up to 2,000 characters), or why it failed, a spent usage limit included. An agent waiting for permission is reported too: at once where that session decides, else after 30 seconds. The session no longer has to keep checking
- **Worktrees in the git pane**: a menu lists the repository's other worktrees with their branch and changes. Pick one to stage and commit in it, remove a clean one after a confirmation listing the ignored files that go with it, or clear entries whose folder is gone. Never by force, and Hive makes none
- **What a command does, in words**: Describe on a command's row shows the agent's own description. Explain, there and on a permission card, asks one of your local models, only on your click. Pick the model in Settings › Local models
- **Settings › Hive's tools** is grouped by what the tools are for, with a search and a switch for only those that ask you
- **Codex agents set to sandboxed** no longer ask at first: an agent checks that the Windows sandbox is set up before it starts
- **Agents and shells that had stopped** no longer show as running after a session's process restarted
- **A new subagent's tab** no longer opens on a run of messages copied from its parent session: they fold into one Background row
- The selected view, command and Instructions tab show their border colour again
- Tested on Claude Code 2.1.356, Codex 0.179.0 and Antigravity 1.6.2

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332, 2.1.346, 2.1.353 and 2.1.356, and shows a banner on any other version. It is tested on Codex 0.167.2, 0.169.0, 0.177.3 and 0.179.0, and on Antigravity 1.5.18, 1.5.21, 1.5.23, 1.5.24, 1.5.30, 1.6.1 and 1.6.2.

## 0.24.0 (2026-12-19)

Hive 0.24.0 lets the session that started an agent answer its requests and hear from it, and lists Hive's own tools in Settings.

- **The session that started it decides**: a fourth choice at the foot of Active agents. An agent started with everything still asks on its cards, and the session that started it sees each request and can allow it once or deny it, as you would; you can still answer first
- **Agents can write back**: every agent, on Codex, Antigravity or one of your own servers, can leave the session that started it a message. Nothing starts on that session's side: it reads the messages when it next checks on the agent
- **Full access covers Antigravity agents**: under "Run with full access, no asking", Hive answers what an Antigravity agent still asks, and its bar says it runs without asking. Antigravity has no sandbox, so "sandboxed" leaves its agents asking; a Codex agent set to sandboxed asks too until Codex reports its Windows sandbox set up
- **Settings › Hive's tools** lists every tool Hive gives its sessions, by server: what each does, who gets it and when, and whether it asks you, with the description the model reads one click away
- **Safer agent tools**: an Antigravity agent can reach only the tool server Hive gave it, and a message for a session no longer in Hive is refused
- Tested on Claude Code 2.1.353, Codex 0.179.0 and Antigravity 1.6.1

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332, 2.1.346 and 2.1.353, and shows a banner on any other version. It is tested on Codex 0.167.2, 0.169.0, 0.177.3 and 0.179.0, and on Antigravity 1.5.18, 1.5.21, 1.5.23, 1.5.24, 1.5.30 and 1.6.1.

## 0.23.1 (2026-12-15)

Hive 0.23.1 fixes a subagent showing twice in Active agents, and lets a project's agents run without asking.

- **Active agents**: a subagent its session messaged again no longer gets a second tab of the same name that finds no session. It happened once the session's process had started again since the subagent was launched; the messages now run in the subagent's own tab
- **Agents that run without asking**: at the foot of the Active agents pane, a project's agents started with everything can ask as before (the default), run sandboxed with nothing asked, or run with full access. A Codex agent sandboxed writes only in its folder, and anything outside it fails rather than asks; an agent's bar says when it runs without asking. Antigravity agents started with everything already ran in Auto, and agents on your own servers still ask
- **Codex's mode picker** has Sandboxed, no asking: the Default's sandbox, with nothing asked
- Tested on Claude Code 2.1.346, Codex 0.177.3 and Antigravity 1.5.30

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332 and 2.1.346, and shows a banner on any other version. It is tested on Codex 0.167.2, 0.169.0 and 0.177.3, and on Antigravity 1.5.18, 1.5.21, 1.5.23, 1.5.24 and 1.5.30.

## 0.23.0 (2026-12-15)

Hive 0.23.0 lets a message you send while Codex works join the turn it is running, as Claude Code's do, and shows the picture behind a Codex View image row.

- **Codex takes a message mid-turn**: a message you send, or an agent's message to a Codex agent, while Codex is working now joins the turn it is running, so Codex reads it at its next step instead of after it finishes. A wait on that message hears the reply of the turn it joined
- **Codex's View image** rows name the image and show the picture the model was given, as Claude Code's image reads do
- **A Codex pick made mid-turn**: changing the model, effort or mode while a Codex turn runs says it applies from your next message, since the running turn keeps the settings it started with
- **Coming back to a project** opens the session last open there, so a Codex agent's tab no longer comes back to an empty Active agents pane
- **The header** shows one Spend chip again; switching projects could leave a copy of it behind each time
- **Codex**: an item of a kind Hive does not know no longer shows as running forever
- serde_json and minimatch updated for four advisories
- Tested on Claude Code 2.1.346, Codex 0.177.3 and Antigravity 1.5.30

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332 and 2.1.346, and shows a banner on any other version. It is tested on Codex 0.167.2, 0.169.0 and 0.177.3, and on Antigravity 1.5.18, 1.5.21, 1.5.23, 1.5.24 and 1.5.30.

## 0.22.0 (2026-12-13)

Hive 0.22.0 can suggest your next message and compact an idle session by itself, narrows the rail to the projects you are working on, and lets a session read a page as markdown, by its headings.

- **Suggested next message**: turn it on in Settings and, after a turn, the empty message box shows what you might send next in grey; Tab takes it
- **Compact an idle session**: in Settings, Hive can compact a Claude or Codex session that has sat idle for the minutes you set (10 by default) with its context past that engine's mark; the compaction's row says it was automatic
- **The rail's clock** narrows it to the projects active in the last 1, 3, 7, 14 or 30 days, and back to all; right-click it, or use Settings › Projects, to pick the days. Pinned projects, those running or waiting on you, and the one showing always stay
- **Pages as markdown**: a session's page read can come as markdown, as an outline of the page's headings, or as one section of it, and a Markdown view in the preview shows the page as a session reads it
- **Restart session** on a session tab's right-click menu starts its process again, so it reads its MCP servers and environment anew
- **Active agents**: Show all is one table of every agent the session ran: how it stands, its kind, model, start and run time
- **The Repo button**'s arrow opens a GitLab repository's pipelines, jobs and artifacts, or a GitHub one's actions and releases
- **Codex**: a subagent's work no longer shows as its parent's, which could end the parent's turn early in Hive and point Stop at the subagent
- Tested on Claude Code 2.1.346, Codex 0.177.3 and Antigravity 1.5.30

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325, 2.1.332 and 2.1.346, and shows a banner on any other version. It is tested on Codex 0.167.2, 0.169.0 and 0.177.3, and on Antigravity 1.5.18, 1.5.21, 1.5.23, 1.5.24 and 1.5.30.

## 0.21.0 (2026-12-05)

Hive 0.21.0 is portable: its settings and the preview's browser profile live in a folder beside the program, so you can move or copy it whole. It also lets a project's sessions make a phase active without asking, and fixes two things on cards and banners that moved when they shouldn't.

- **Portable by default**: a first start keeps everything in a `HiveData` folder beside `hive-app.exe`: settings, layout, notes, task lists and the preview's browser profile. A Hive you already use keeps `%APPDATA%\Hive` until you click Make portable in Settings › About, which copies it beside the program and restarts there; the AppData copy stays as a backup. Where the program's folder can't be written, Hive keeps to AppData and says why
- **Tasks**: a switch at the foot of each project's Tasks pane, off by default, lets that project's sessions make a phase active without asking you on a card
- **Question cards** keep one size as you move over their options, so the options no longer slide under the pointer when one preview is longer than the next
- **The compact banner**'s Compact can't be clicked twice, and the banner comes back if the compaction is stopped or fails
- **Hive's own files** are closed to sessions' preview and to the file browser, even when the `HiveData` folder sits inside a project, and the file browser no longer makes a file or folder where Claude Code, Codex or Antigravity keep their own

---

**About this build**

- This is a single portable file, with no installer. Put it in a folder of its own: it keeps your layout, settings, notes, task lists and browser profile in `HiveData` beside it. A Hive you ran before keeps `%APPDATA%\Hive` until you click Make portable in Settings › About.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325 and 2.1.332, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0, and on Antigravity 1.5.18, 1.5.21, 1.5.23 and 1.5.24.

## 0.20.0 (2026-12-04)

Hive 0.20.0 adds Google's Antigravity CLI as a third engine beside Claude Code and Codex, and puts subagents' work on the timeline, right-click menus on the chat, and switches for the parts of Hive you don't use.

- **Antigravity sessions**: with Google's `agy` installed and logged in, the model picker lists its models, thinking levels and modes, and a session runs as an ACP client with all of Hive's tools. Past sessions open to Hive's own copy of their rows with nothing started; Load conversation and Load again replay agy's own record, Fork starts a new session from one, and Remove from Hive takes one off the list. Images agy makes show under the reply, and its limits show in the top bar
- **Agents on Antigravity**: a session can start an agent on an Antigravity model, as on your own servers or Codex, and agy's own helper agents show in Active agents while they run
- **The timeline**: a subagent's bar expands to show its own calls under the session's, and an Antigravity session's calls show on it, a running one before it ends
- **Right-click menus**: copy a message, or a reply as Markdown; open a tool call or copy its input; stage, unstage or see a git file's diff. The browser's own menu no longer shows over Hive, but a text box and selected text keep Cut, Copy and Paste
- **Switch off what you don't use**: the notes, the commands, the git pane and the preview each have a switch in Settings › Features, all on by default; off, sessions that start then aren't given that feature's tools, which saves tokens. The task lists are on by default now, and the Tasks button counts phases and items, as `p1 t7`
- **Active agents**: Show all lists every agent a session ran, and an agent's bar shows the model it asked for beside the one it ran on
- **Compacting**: past the mark you set, a banner over the message box can suggest Compact too
- **The terminal** no longer repeats its last lines when you resize it; it takes the new size once you stop dragging
- **The preview**: a page's sign-in pop-up opens as a small window that hands the sign-in back to the page, so signing in with Google and the like completes
- **Start in project** can make a new project from a folder, and permission cards name the engine asking and show the rule Always allow adds on the card

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager. It never writes Claude Code's, Codex's or Antigravity's files.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, Codex sessions need OpenAI's Codex CLI and Antigravity sessions Google's `agy`, each installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325 and 2.1.332, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0, and on Antigravity 1.5.18, 1.5.21, 1.5.23 and 1.5.24.

## 0.19.0 (2026-12-01)

Hive 0.19.0 starts faster and fixes the defects two outside reviews of 0.18.1 found, among them the file browser's Delete, which failed on every file.

- **A quicker start**: a typical launch takes about 480 ms, from about 640. Hive begins reading your projects before its window is up, so the hive is ready when the page asks for it
- **The file browser's Delete works**: it failed on every file with "Windows could not move them to the Recycle Bin". Text typed while a file was being saved is no longer lost either
- **The git pane**: a staged rename shows as a rename, with its diff, and unstages whole. A git whose hook leaves something running no longer holds the pane until that ends
- **Clean up sessions** has a Pick all button beside Pick none, and the pressed age button always says what is picked
- **Questions and editors**: two questions of the same words from a Codex session are answered apart, and unsaved edits to an agent are no longer lost when its pane closes
- **Tighter bounds for sessions' preview tools**: Hive's own window and file addresses that name no drive and no server are closed to them, and a session asking for a closed file is told it is closed, not that you will be asked. A link to a network share in a reply is not previewed
- **Tighter bounds for the file browser and the editors**: they keep out of Codex's folder, the CLI's config file and links that lead into Claude Code's data
- **Safer saves**: Hive's own files are flushed to disk when written, so a power loss is less likely to leave one half written

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325 and 2.1.332, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.18.1 (2026-11-29)

Hive 0.18.1 brings its dependencies up to date, fixing the security advisories in what it ships. Nothing you use changes.

- **Security fixes**: `cookie` 0.18.3 and `url` 2.5.9, the two packages with advisories that the Windows build contains (RUSTSEC-2026-0594, RUSTSEC-2026-0592)
- **Tauri 2.13**: the window and its web view move to Tauri 2.13, with wry 0.58
- **Everything else to its latest**: every Rust crate and npm package Hive builds with is on its newest release, except TypeScript, which stays on 6.0 until its lint tools support 7. One advisory is left, `chrono`'s (unmaintained, no fix), in a tool that only runs while Hive is built; the program itself does not contain it

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325 and 2.1.332, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.18.0 (2026-11-28)

Hive 0.18.0 adds chats: Claude sessions that belong to no project, for a quick question or the start of a plan you hand on to a project. Switching between the Hive view and a session is quicker too.

- **Chats**: the Chat entry at the top of the rail, or `Ctrl+Shift+N` from any view, starts a chat in plan mode, in a folder of its own: `%APPDATA%\Hive\chat`, or one of yours, picked in Settings › Projects. A chat gets the preview tools and can propose changes to your global CLAUDE.md, skills and agents; it has no project's notes, tasks, files, terminal or git, and stays on Claude
- **Hand a chat on to a project**: a chat reply's menu has Start in project, which opens a new session there with the reply in its message box, unsent, and Save to project notes, which shows the project's notes with the reply after them, saved only when you click Save
- **Quicker switching**: going from the Hive view into a session and back takes 37 ms at the 90th percentile, from about 55: the rail stays put between the two, and a session's rows open at the sizes they had
- **The git pane's History**: a commit whose details fail to read no longer hides the list of commits, and the pane's refresh tries it again

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325 and 2.1.332, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.17.1 (2026-11-27)

Hive 0.17.1 lets a session use the preview while you look at something else, lets it lay a page out at the size it needs to check, and runs on Claude Code 2.1.332. It is 0.17.0 built again: 0.17.0's Windows build stopped on two tests, and no release was made from it.

- **The preview works out of view**: a session's preview tools (a screenshot, a page read, a click or typing) work while another side pane is up, the preview is closed, you are in another project or view, or Hive is minimized
- **A page size for a session's checks**: a session can ask for a page laid out at a width and height, a phone's or a large screen's, and the page is scaled to fit inside the pane, which keeps its size and your divider where you left it. The pane's bar shows the size, and its × puts the page back to the pane's own. A screenshot of a scaled page says how its picture meets the page, so a session's clicks land
- **Claude Code 2.1.332** is a tested version, and Hive reads the new lines it writes
- **Agents Hive starts on your servers or Codex** leave Active agents once they have been done longer than Agents stay, as subagents do
- **The git pane's refresh** reads the Tags tab's list again, and a tag read that failed once no longer hides the list
- **Two tests made to fit the Windows build machine**, whose speed stopped 0.17.0's build; Hive itself is the same as 0.17.0

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325 and 2.1.332, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.17.0 (2026-11-26)

Hive 0.17.0 lets a session use the preview while you look at something else, lets it lay a page out at the size it needs to check, and runs on Claude Code 2.1.332.

- **The preview works out of view**: a session's preview tools (a screenshot, a page read, a click or typing) work while another side pane is up, the preview is closed, you are in another project or view, or Hive is minimized
- **A page size for a session's checks**: a session can ask for a page laid out at a width and height, a phone's or a large screen's, and the page is scaled to fit inside the pane, which keeps its size and your divider where you left it. The pane's bar shows the size, and its × puts the page back to the pane's own. A screenshot of a scaled page says how its picture meets the page, so a session's clicks land
- **Claude Code 2.1.332** is a tested version, and Hive reads the new lines it writes
- **Agents Hive starts on your servers or Codex** leave Active agents once they have been done longer than Agents stay, as subagents do
- **The git pane's refresh** reads the Tags tab's list again, and a tag read that failed once no longer hides the list

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322, 2.1.325 and 2.1.332, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.16.0 (2026-11-25)

Hive 0.16.0 makes Agent Instructions one of the side panes, adds Accept & Save to a session's proposed changes, shows which agents are running, and answers a Codex session's MCP questions on a card.

- **Agent Instructions is a side pane** like Active agents, Tasks, Git and the preview: one shows at a time, each header button opens its own, it takes their width, and each project keeps it open as you left it. Opening another pane keeps your unsaved edits for when you come back, and Esc typed in an editor no longer stops a turn
- **Accept & Save** on a session's proposed change to a CLAUDE.md, a skill or an agent writes the file at once, as Save would, while the editor holds nothing unsaved of that file (of any project's editor, for a global one). Accept still puts the change in the editor
- **Active agents** counts the agents running on its header button, and its tabs show which are running (a pulsing dot) and which have ended (dimmed, with how they ended)
- **A skill holding unsaved text** says so on its row in the skills list, even with its files folded away
- **A Codex session's MCP servers** can ask you questions on the same card as a Claude session's, and Codex's request to run an MCP tool comes as a permission card, whose Always remembers it for the session. A Codex session's MCP tool calls now show in its chat
- **Agents run in a subfolder** no longer make it a project of its own: a folder holding only agents' sessions stays out of the rail and the Hive view, its agents a click away in Active agents
- **One git status** for the Git button's menu, the git pane and the terminal's dock, so their counts agree, and the history refreshes after a pull, a fetch or a push from the menu
- **The Commands and More menus** close when something else takes the focus, so a dialog opened over them gets its Esc
- **Settings of a project that is gone** (its hidden sub-projects, folded parts, pinned and hidden tabs, preview tabs) are cleared at the next start

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, or Accept & Save on a session's card for one of those files, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322 and 2.1.325, and shows a banner on any other version, 2.1.330 included for now. It is tested on Codex 0.167.2 and 0.169.0.

## 0.15.0 (2026-11-20)

Hive 0.15.0 adds a menu to the Git button, answers your MCP servers' questions on a card, lets a session ask to make a task phase active, and makes Hive's own tools cost sessions far less of their context.

- **The Git button's arrow** opens a menu of Fetch, Pull and Push, with how far behind and ahead the branch is, and Commit…, which opens the git pane on its commit box. It says what git said and stays open until you close it
- **An MCP server's question** (MCP elicitation): when one of your servers asks you something mid-call, you get a card with the form it asked for (text, numbers, a check box, a choice of one or several), checked before it is sent. Decline says no. Hive used to refuse these
- **Hide a project's sub-projects** in the rail from its right-click menu; the choice is kept, and the project's row still says when a hidden sub-project's session needs you
- **Finished phases** in the Tasks pane stay hidden until Finished phases shows them
- **A session asks to make a phase active** on a card naming the phase and what is active now; accepted, it is your act, and other active phases stay active. Sessions also name items by their title, never an id you can't see
- **Hive's tools cost sessions less**: the preview and project servers' instructions are a third of their size; the CLAUDE.md, skill and agent tools are seven in place of eighteen; a page read answers 6,000 characters unless asked for more, and goes on from where it was cut; the console, agent replies and the skills list answer less by default; a screenshot's caption is short; and a session with no model server and no Codex is not given the agent tools. A session still running from before keeps the old tools until it restarts
- **The Commands menu** draws over a side pane's divider, whose highlight showed through it
- **The Focus view's Add project picker** matches the header's buttons, in place of a light system control

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322 and 2.1.325, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.14.1 (2026-11-16)

Hive 0.14.1 fixes two things in 0.14.0's Tasks pane.

- **Move to…** in an item's menu opens a dialog listing the other phases, each name whole, in place of one menu entry per phase, whose long names ran over each other
- **The Tasks pane's divider** drags to resize it, as the Active agents, git and preview panes' do

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322 and 2.1.325, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.14.0 (2026-11-16)

Hive 0.14.0 adds a task list for each project, shows Claude Code's Code Mode sessions properly, and is tested on Claude Code 2.1.325.

- **Task lists** (turn them on in Settings › Features; off by default): each project gets a queue of what is next, in phases and items, in a Tasks pane beside the chat. Each phase is a card with its progress; items are tagged Now, Next or Later, and say who added and changed them, you or a session, with a link to that session. Change, reorder, move, drop or delete anything; deleting a phase that still holds items asks first. A session reads and changes the list through its own tools, at once and with no card, and can never delete anything
- **Code Mode sessions** (Claude Code's experimental mode, turned on in a terminal): each script shows as one row, with its description, its code, its output and the tool calls it made under it. Hive can't resume a Code Mode session, so its banner offers Resume in the terminal, which runs the resume command with Code Mode on in the project's terminal
- **A Codex agent's bar** in Active agents shows the context it is using
- **Hive's records of agents and local-server sessions** are tidied at startup: those of sessions no longer on disk are dropped
- **Claude Code 2.1.325** is a tested version

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings, notes and task lists are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321, 2.1.322 and 2.1.325, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.13.1 (2026-11-15)

Hive 0.13.1 shows the images Codex makes, how much context each agent is using, and the week's Fable limit, with a project header that keeps its buttons in view. It is the first published release of 0.13.0's changes: 0.13.0's build stopped at a test that raced on a busy Linux runner, which 0.13.1 fixes, so 0.13.0 was never released.

- **Codex's generated images** show in the chat as a row with the picture, and a failed one says why
- **Agents' context in use:** each agent's bar in Active agents shows the context it is using as it runs, against the server's window for an agent on one of your own servers
- **The week's Fable limit** as a third bar in the top bar, beside the 5-hour and 7-day limits, once a session on Fable reports it. A session on another model keeps the last reading, marked with its time, until the week starts again
- **The project's header** runs across the chat and the pane beside it, so its buttons stay in view; only a narrow window folds them into More
- **Agents stay off the session tabs:** a session an agent tool started no longer shows as a tab of its own in the project; it stays in Active agents
- **Codex 0.169.0** is a tested Codex version, beside 0.167.2

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321 and 2.1.322, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.13.0 (2026-11-14)

Not released: the tag's build stopped at a test that raced on a busy Linux runner, fixed in 0.13.1, which carries these changes.

Hive 0.13.0 shows the images Codex makes, how much context each agent is using, and the week's Fable limit, with a project header that keeps its buttons in view.

- **Codex's generated images** show in the chat as a row with the picture, and a failed one says why
- **Agents' context in use:** each agent's bar in Active agents shows the context it is using as it runs, against the server's window for an agent on one of your own servers
- **The week's Fable limit** as a third bar in the top bar, beside the 5-hour and 7-day limits, once a session on Fable reports it. A session on another model keeps the last reading, marked with its time, until the week starts again
- **The project's header** runs across the chat and the pane beside it, so its buttons stay in view; only a narrow window folds them into More
- **Agents stay off the session tabs:** a session an agent tool started no longer shows as a tab of its own in the project; it stays in Active agents
- **Codex 0.169.0** is a tested Codex version, beside 0.167.2

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321 and 2.1.322, and shows a banner on any other version. It is tested on Codex 0.167.2 and 0.169.0.

## 0.12.1 (2026-11-13)

Hive 0.12.1 runs sessions on your own model servers and on OpenAI's Codex, beside Claude Code, and lets a session hand off to another model or start agents on one. It is the first published release of 0.12.0's changes: 0.12.0's build stopped at a test that failed on Linux, which 0.12.1 fixes, so 0.12.0 was never released.

- **Your own model servers:** add one in Settings' Local models (an address, a model id and a context window, with its key kept in the Windows Credential Manager, never in Hive's files) and Test it. A new session's model picker lists it beside Claude's models. A session on it runs your own `claude` against the server, counts tokens rather than dollars, and offers no Auto mode. Sessions at once caps how many run on a server: an idle one stops to make room, and a start is refused when every one is busy
- **Codex sessions:** with OpenAI's Codex CLI installed and logged in, the model picker lists Codex's models. Codex sessions sit in the Hive view beside Claude's and open from Codex's own files without starting anything. A live one streams, asks on cards for commands, file changes, permissions and questions, stops and resumes, with its model, effort and one of Read only, Default and Full access, which asks you first. Hive's preview and project tools work in new Codex sessions. Codex sessions take text only for now, and count tokens rather than dollars
- **Codex's plan limits** in the top bar beside Claude's, while Codex is on this machine
- **Continue on another model:** a session writes a handoff you can edit, and a new session starts with it on any Claude model, server or Codex model, from a Codex session too. The prompt it asks with is yours to change in Settings
- **Agents on other models:** a session can start an agent on one of your servers or a Codex model, after you allow it on a card the first time, and then watch it, message it, stop it, or compact a local one. Each agent has a tab in Active agents
- **Active agents' tabs** say when each agent started, how long it has run and its model, the newest on the left
- **Model lists before anything starts:** the picker reads Claude Code's and Codex's own lists of models, so it lists them before a session is running, and a running Codex session refreshes Codex's
- **A local model's thinking:** Show thinking on the Thinking row streams the model's reasoning as it writes
- **Search your messages:** the list of your own messages in a session has a search box, which searches each message's whole text
- **The git pane** sits beside the chat now, from the Git button in the project's header, one pane at a time with Agent Instructions, Active agents and the preview
- **Settings' default model** can be a Codex model
- **Codex 0.167.2** is the tested Codex version

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321 and 2.1.322, and shows a banner on any other version. It is tested on Codex 0.167.2.

## 0.12.0 (2026-11-13)

Not released: the tag's build stopped at a test that failed on Linux, fixed in 0.12.1, which carries these changes.

Hive 0.12.0 runs sessions on your own model servers and on OpenAI's Codex, beside Claude Code, and lets a session hand off to another model or start agents on one.

- **Your own model servers:** add one in Settings' Local models (an address, a model id and a context window, with its key kept in the Windows Credential Manager, never in Hive's files) and Test it. A new session's model picker lists it beside Claude's models. A session on it runs your own `claude` against the server, counts tokens rather than dollars, and offers no Auto mode. Sessions at once caps how many run on a server: an idle one stops to make room, and a start is refused when every one is busy
- **Codex sessions:** with OpenAI's Codex CLI installed and logged in, the model picker lists Codex's models. Codex sessions sit in the Hive view beside Claude's and open from Codex's own files without starting anything. A live one streams, asks on cards for commands, file changes, permissions and questions, stops and resumes, with its model, effort and one of Read only, Default and Full access, which asks you first. Hive's preview and project tools work in new Codex sessions. Codex sessions take text only for now, and count tokens rather than dollars
- **Codex's plan limits** in the top bar beside Claude's, while Codex is on this machine
- **Continue on another model:** a session writes a handoff you can edit, and a new session starts with it on any Claude model, server or Codex model, from a Codex session too. The prompt it asks with is yours to change in Settings
- **Agents on other models:** a session can start an agent on one of your servers or a Codex model, after you allow it on a card the first time, and then watch it, message it, stop it, or compact a local one. Each agent has a tab in Active agents
- **Active agents' tabs** say when each agent started, how long it has run and its model, the newest on the left
- **Model lists before anything starts:** the picker reads Claude Code's and Codex's own lists of models, so it lists them before a session is running, and a running Codex session refreshes Codex's
- **A local model's thinking:** Show thinking on the Thinking row streams the model's reasoning as it writes
- **Search your messages:** the list of your own messages in a session has a search box, which searches each message's whole text
- **The git pane** sits beside the chat now, from the Git button in the project's header, one pane at a time with Agent Instructions, Active agents and the preview
- **Settings' default model** can be a Codex model
- **Codex 0.167.2** is the tested Codex version

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, the git pane's buttons, and a local server's key, which Save in Settings' Local models keeps in the Windows Credential Manager.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH, and Codex sessions need OpenAI's Codex CLI, installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321 and 2.1.322, and shows a banner on any other version. It is tested on Codex 0.167.2.

## 0.11.0 (2026-11-11)

Hive 0.11.0 adds a git pane beside the terminal, opens files in the preview, and lets you edit, cancel or send now a message waiting behind a turn.

- **A git pane beside the terminal:** your own `git`, in the project's repository: the branch (switch or make one), Fetch, Pull (fast-forward only) and Push with how far ahead and behind you are, your changes to stage and commit, each file's diff, the history, and a Tags tab to make a tag (annotated or lightweight) and push one at a time. It folds to a strip while the terminal keeps the dock; the folded dock opens on a click anywhere on its bar and shows the branch and how much changed
- **Files in the preview:** type a path such as `F:\jobs\page.html`, or follow a link to one, and it opens in the preview, on your drives or a network share. A session opens files in its own project folder at once, asks you on a card for any other folder, and never reaches Claude Code's own data folder
- **A message waiting behind a turn:** Edit puts it back in the box above what you were typing, Cancel withdraws it, and Send now stops what Claude is doing and answers it at once
- **Spend that adds up:** Hive now lets each Claude process finish when it closes, so the process records what it spent; before, closing Hive cut that off. The spend limits say they count this machine's sessions, so an account's own figure can be higher
- **A forked skill's tab** in Active agents follows the skill as it works
- **The terminal** no longer repeats lines when you resize the dock
- **The Commands menu** and the header's More menu no longer open behind a page in the preview
- **Claude Code 2.1.321 and 2.1.322** are tested versions

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, turning on hive:// links, and the git pane's buttons.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in. The git pane needs `git` on your PATH.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318, 2.1.321 and 2.1.322, and shows a banner on any other version.

## 0.10.2 (2026-11-09)

Hive 0.10.2 gives each project its own side pane and is tested on Claude Code 2.1.321.

- **The preview and Active agents panes are per project:** opening one beside a project's sessions no longer opens it beside every other project's, and each project's pane is open or closed as you left it there. A page a session opens in another project's preview waits there for you, and closing a project's last preview tab closes only that project's pane
- **Claude Code 2.1.321:** Hive is tested on it, so that version shows no banner

---

**About this build**

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, and turning on hive:// links.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316, 2.1.318 and 2.1.321, and shows a banner on any other version.

## 0.10.1 (2026-11-09)

Hive 0.10.1 fixes two things in 0.10.0's agents views.

- **A message sent to a subagent shows in its transcript:** when a session sends one of its subagents a message (SendMessage), the subagent's own transcript now shows it, as "From the parent session", where before it showed nothing
- **The Active agents pane's divider drags:** it showed as movable but did not move; a drag, the arrow keys and a double click now resize the pane, as the preview's do

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, and turning on hive:// links.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316 and 2.1.318, and shows a banner on any other version.

## 0.10.0 (2026-11-08)

Hive 0.10.0 lets each terminal tab run the shell you choose, opens a session at its line from a hive:// link, puts Settings in sections, and shows a subagent picked up again as running.

- **A shell per terminal tab:** PowerShell 7, Windows PowerShell, Git Bash or Command Prompt, whichever you have. + opens your default from Settings, and the arrow beside it any of them. Each tab shows its shell's name in its colour, and Run clears a line you left unsent in that shell's own way
- **A command's shell:** a project's command can say the shell it needs, and Run sends it to a tab running that shell, or opens one
- **hive:// links:** a link to a session, such as a session-search hit, opens it in Hive at its line. Off until you turn it on in Settings, which writes the `hive` scheme's key for you in the registry; turning it off takes the key away. A session on another machine gets a card saying so
- **One Hive at a time:** starting Hive again brings the running one forward
- **Settings in sections:** Conversation, Sessions, Preview and links, Usage, Terminal, Projects, Agent Instructions and About, with a search across them all. The usage bars open Usage
- **A subagent picked up again:** one a session resumes with SendMessage shows as running again, with how many times it was resumed, and Open on the SendMessage row shows its whole transcript
- **A narrow chat header:** with a pane open on a smaller screen, the buttons that don't fit go into a More menu
- **Run on a proposed command:** its Typed mark goes once the line is gone, so you can type it again

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, moving sessions to the Recycle Bin, and turning on hive:// links.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316 and 2.1.318, and shows a banner on any other version.

## 0.9.0 (2026-11-06)

Hive 0.9.0 gives each project's terminal tabs and puts it under the message box, adds a pane to watch a session's agents side by side, and makes the Commands button and question cards quicker to use.

- **Terminal tabs:** up to eight shells per project, so an app can keep one busy while you use git or the tests in another. Run goes to the tab you are looking at, and closing a tab that runs something asks first
- **The terminal under the message box:** the project rail and the right panel now run the window's full height
- **Active agents:** a pane beside the chat with a tab for each subagent running or ended in the last minutes (15 by default, 10 to 30 in Settings)
- **A forked skill as it runs:** opening a running `code-review` or other forked skill shows its run, not just the session's rows
- **A quick menu on Commands:** the arrow beside the button lists the project's commands, sections as submenus, so a command is two clicks
- **Question cards:** your picks stay while you look at another session, and each question takes a note for Claude
- **Run on a plain code block** whose every line is a command on your PATH
- **Groups in the rail:** a hive-frame icon, and the group's projects set in

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, and moving sessions to the Recycle Bin.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316 and 2.1.318, and shows a banner on any other version.

## 0.8.0 (2026-11-06)

Hive 0.8.0 lets you change your project's files from the file browser, sets spend limits for an API or enterprise login, and fixes a long list of smaller things.

- **Change files in the file browser:** make a folder, rename, move, or delete to the Recycle Bin, and edit and save a text file; each asked first, inside the project's folder only. An edit not saved is kept until you come back to it
- **Spend limits:** for a login with no plan bars (an API key, an enterprise account), set a limit for a day, a week or a month; each shows as a bar, and past one, a new message asks before it goes
- **Search finds it all:** Ctrl+F finds text past the cut of a long command's output, and opens it there
- **Accepted changes wait safely:** changes you accept for files whose editor is not open each wait their turn, and Save is refused if the file changed meanwhile
- **A Bun or Volta install of Claude Code** is recognised as Hive's own, not as a session elsewhere
- **A named project keeps its tile** when you clean up all its sessions
- **Fixes:** text typed while a message is sending stays; a finding's file link opens at its line; an undo no longer leaves text selected; a card answered on your phone says so; a review's search, sent attachments, `!` commands and streamed text read right

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, a change in the file browser, and moving sessions to the Recycle Bin.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316 and 2.1.318, and shows a banner on any other version.

## 0.7.0 (2026-11-05)

Hive 0.7.0 puts your CLAUDE.md files, skills and agents in one place, groups projects in the rail, and lets the Focus view watch several projects at once.

- **Agent Instructions:** one pane beside a session for your CLAUDE.md files, skills and agents, each a tab. Edit your agents, or make a new one
- **Diff before you save:** each editor shows what you have not saved against the file, formatted or raw, beside the editor
- **Clearer proposals:** a change a session proposes marks just the words it changes, even in the formatted view
- **Groups in the rail:** your regions show there as groups, and you can make your own, fold them and pin them
- **Focus on several projects:** focus a group, or add projects, to watch their sessions on one field; each session's ring shows its subagents, a click away
- **The permission mode sticks:** a resumed session comes back in the mode it last ran in, and Settings has a default for new sessions
- **A repository link** beside the wiki link in a project's notes, filled from the folder's git origin if you like
- **Fixes:** a tool call opened inside a side job stays there, and a skill's front matter no longer shows as a heading

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md, skills or agents editor, and moving sessions to the Recycle Bin.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311, 2.1.316 and 2.1.318, and shows a banner on any other version.

## 0.6.0 (2026-11-05)

Hive 0.6.0 shows what a session wants to change in your CLAUDE.md or skills as a marked diff, keeps each session's panes as you left them, and makes switching into a session quicker on a large screen.

- **Proposal cards:** a change a session proposes to a CLAUDE.md or a skill comes with the session's own summary and a marked diff, formatted or raw
- **Each session's own panes:** the terminal, the CLAUDE.md editor and the skills pane stay open or closed per session when you switch away and back
- **Side jobs from the conversation:** Open on a subagent's or skill's row goes to its side job
- **Forked code reviews:** a review run as a forked skill shows its findings under its row, a click away
- **Settings:** how wide the conversation runs, and a context size past which Hive suggests Compact
- **Skills editor:** a skill's `.git` folder is left out, and an unsaved file's name is coloured instead of starred
- **Faster switching:** entering a session no longer parses its replies again each time, which brought the switch at 2560 x 1400 from 52 ms to 39 ms

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md or skills editor, and moving sessions to the Recycle Bin.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311 and 2.1.316, and shows a banner on any other version.

## 0.5.0 (2026-11-04)

Hive 0.5.0 adds sub-projects and your own project names, default model and effort for new sessions, a closer look at what fills a session's context, and Explorer from the project's files.

- **Sub-projects:** put a project inside another from a tile's or the rail's menu. It shows as a chip in its project's tile and under it in the rail, keeps its own sessions, and a toggle in the main project's tab bar shows its session tabs
- **Project names:** rename a project in Hive without touching its folder
- **New sessions:** set the model and effort they start with in Settings. A resumed or forked session keeps the model it ran on
- **What fills the context:** Details beside the skills, memory files, MCP tools and agents opens each list whole, with a filter and each entry's server, source or file
- **Project files:** a right click opens a file or folder in Explorer or copies its path, and a Markdown file opens formatted
- **Fixes:** the Context row's count sits beside its label, the notices now carry a licence file for every package, and a code block with no language label no longer offers Run on its lines

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md or skills editor, and moving sessions to the Recycle Bin.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311 and 2.1.316, and shows a banner on any other version.

## 0.4.0 (2026-11-02)

Hive 0.4.0 adds a skills editor, a way to clean up old sessions, a time on every message, and pasted images and long pastes that show as themselves.

- **Skills editor:** your global and project skills beside a session, every file in them, with syntax colours. A plugin's skills are read-only. A session can read them and propose changes as cards, and only your Save writes a file
- **Clean up sessions:** right-click a session's tab to move it, or every session older than 7, 30 or 90 days, to the Recycle Bin. You can restore them from there. A running session is never moved
- **Times:** each message and tool call shows when it was written
- **Attachments:** a pasted or attached image shows as a thumbnail in place of its name, and a paste of 2,000 characters or more becomes an attachment you can open again from the conversation
- **Smaller fixes:** the CLAUDE.md pane's divider drags, Run on a code block lines up with its command, Shift+Enter on a list no longer hides the new line, background shells no longer repeat in the Side jobs list, and a project counting a live process with no saved session says so

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Hive writes outside its own folders only on your own act: Save in the CLAUDE.md or skills editor, and moving sessions to the Recycle Bin.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311 and 2.1.316, and shows a banner on any other version.

## 0.3.0 (2026-11-02)

Hive 0.3.0 uses less of your 5-hour limit on a claude.ai login, shows a code review's report as a list, and adds Optimize to the CLAUDE.md editor. Hive is now under the MIT licence.

- **Less of the 5-hour limit:** on a claude.ai login, sessions now identify as `hive` in place of the CLI's default `sdk-cli`. In one test on one account, `sdk-cli` used about 1.5x as much of the 5-hour limit per token, with no difference to the weekly limit. Anthropic hasn't explained the gap, so it may not last. API-key logins keep the default
- **AI titles:** as a result of that change, new sessions get the CLI's own AI-written title, so tabs and rows read differently. Each title costs a small extra Haiku call
- **A code review's report:** a list of ranked findings in place of raw JSON, each with its file, its detail a click away, and whether it was fixed, skipped or not needed once that's known
- **Optimize:** a button on the CLAUDE.md pane asks an idle session to tighten the file. You can change what it asks in Settings, and its changes come back as cards for you to accept
- **Licences:** Hive is under the MIT licence, and Settings lists what ships with it

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Save writing the two CLAUDE.md files is the one place Hive writes outside its own folders. Everything else stays with the CLI.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311 and 2.1.316, and shows a banner on any other version.

## 0.2.0 (2026-11-02)

Hive 0.2.0 adds a CLAUDE.md editor you can work on with a session, a file browser, and a view of what you're spending.

- **CLAUDE.md viewer and editor:** read and edit the project's CLAUDE.md and your global one beside a session, with token estimates and undo. A session can read them and propose changes on a card; an accepted change goes into the editor unsaved, and only your Save writes the file
- **File browser:** the project's files in the right panel
- **Spend per project:** what a project's sessions have cost so far
- **Daily goal:** a goal marker on the 7-day usage limit, green while you have room and red once you're over
- **Run on a code block:** running a single line from a reply only types it in the project's terminal, and you press Enter. Running the whole block presses Enter for each line, after asking you first. Run clears anything left unsent at the prompt first
- **Long commands and running commands:** a shell call's sheet shows the whole command, and a running call's output as it arrives
- **Add project fixed:** it no longer fails once a preview page has been opened

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- Save writing the two CLAUDE.md files is the one place Hive writes outside its own folders. Everything else stays with the CLI.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311 and 2.1.316, and shows a banner on any other version.

## 0.1.0 (2026-11-01)

The first release of Hive, a Windows desktop GUI for Claude Code. Hive runs your own `claude` CLI, so your login, settings, permission rules, skills and MCP servers work as they already do.

- **The Hive view:** every project as a tile on a honeycomb, found from Claude Code's own session files, with live sessions glowing
- **A chat for long sessions:** permission and question cards, Stop, resume and fork, attachments, and search across a whole session
- **Side jobs and tool calls:** subagents, skills and background shells beside the conversation, with every tool call as a table or a timeline
- **The Focus view:** all of a project's sessions side by side, each ringed by its side jobs
- **Project tools:** a built-in terminal, notes, and commands in sections you can fold and drag
- **A browser preview:** tabs beside the conversation, which a session can use only on sites you allow
- **Remote Control:** carry on a session from your phone, with permissions answered there clearing from Hive straight away

- This is a single portable file, with no installer. Your layout, settings and notes are kept in `%APPDATA%\Hive`.
- It needs Windows with the WebView2 runtime (Windows 11 includes it) and Claude Code installed and logged in.
- The file isn't code-signed yet, so Windows SmartScreen may warn you the first time you run it.
- Hive is tested on Claude Code 2.1.296, 2.1.305, 2.1.311 and 2.1.316, and shows a banner on any other version.
