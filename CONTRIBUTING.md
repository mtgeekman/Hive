# Contributing to Hive

Pull requests are welcome. Every one gets a full review before it is merged, so expect questions
and changes, and expect it to take a little while.

## How a pull request lands

This GitHub repository is a copy. Hive is developed in a private repository, and this one is
rewritten from it on every push, so nothing is merged here directly. A pull request that passes
review is applied there, with you kept as the author of your commits, and comes back here with the
next push. The pull request is then closed with a link to the commit that carries it.

## Before you open one

- For anything larger than a small fix, open an issue first and say what you want to change and
  why, so we can agree on the approach before you write it.
- Keep a pull request to one change. A fix and a refactor are two pull requests.
- Add tests: a fix comes with a test that fails without it, a feature with tests for what it does
  and for its edge cases.
- Run the checks in the README's [Develop](README.md#develop) section. Some Rust tests need
  recordings of the CLI that this repository leaves out (the README says why); say in the pull
  request which ones you could not run, and they will be run in review.

## Rules the review holds a change to

- **The CLI is the engine.** Hive drives Claude Code, Codex and Antigravity; it never
  re-implements their agent loop, tools or session storage, and never writes their files.
  Hive writes only in its own data folder, plus the few places the README's
  [How it treats your data](README.md#how-it-treats-your-data) lists, each on the user's own act.
- **Views are free.** Switching a view or a project never starts or stops a process and never
  reads a transcript again that was already read.
- **Hive stays offline.** Hive's own code makes no network calls and has no telemetry. Fonts and
  assets are bundled.
- Windows-only code lives in `crates/hive-platform`, and the core crates carry no Tauri
  dependency. `cargo xtask gates` checks these and must be clean.
- The CLI's stream and transcript formats are undocumented and change between versions: a parser
  keeps a catch-all for unknown types and fields and never panics on them.

## Licence

By contributing you agree that your contribution is licensed under the [MIT License](LICENSE),
as Hive is.
