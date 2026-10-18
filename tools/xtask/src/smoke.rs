//! `cargo xtask smoke`: the real-CLI smoke script (spec D15), run locally before a phase close,
//! a release or a CLI upgrade; never in CI (it needs the CLI's login and spends Haiku turns).
//!
//! Every check goes through Hive's own driver (`hive_protocol`), so the shipped code path is
//! what gets exercised. Each check is one short session sending what one Phase 0 probe sent,
//! which is also how this script is tested: the same checks run against fake-claude replaying
//! those probes ([`Target::Fake`]).
//!
//! | Check | Mirrors | Proves |
//! |---|---|---|
//! | version | - | `claude --version` is a tested version (or `--allow-untested`) |
//! | text | p10 | initialize, two turns in one process |
//! | allow / deny / always | p11 / p12 / p13 | permission answers; always-allow saves a rule and stops the second prompt |
//! | interrupt-tool / interrupt-text | p14b / p15b | Stop during a tool and during text; the process takes the next turn |
//! | resume | p21 | `--session-id`, `--resume`, `--fork-session` |
//!
//! Against the real CLI the permission checks also look at the sandbox: the allowed file
//! exists, the denied one does not, and the CLI saved the always-allow rule. `--dry-run` runs
//! the checks against fake-claude instead, spending nothing.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hive_protocol::driver::{ChildEventKind, run_cli};
use hive_protocol::event::{System, TurnResult};
use hive_protocol::version::detect;
use hive_protocol::{
    Answer, Child, ChildEvent, CliRequestKind, Driver, Event, Outbound, PermissionAnswer,
    PermissionRequest, Reply, Request, Requests, SessionStart, SpawnOptions, Support, UserInput,
};
use tokio::sync::mpsc;

/// The longest wait for any one thing; a Haiku turn took about 2 s in Phase 0.
const WAIT: Duration = Duration::from_secs(180);

/// Where each check's child runs.
pub enum Target {
    /// The real CLI, in the sandbox project, with Haiku and only the project's settings.
    Real { program: OsString, sandbox: PathBuf },
    /// fake-claude replaying, for each check, the probe it mirrors from `fixtures`
    /// (a `fixtures/cli-<version>` folder).
    Fake { program: PathBuf, fixtures: PathBuf },
}

impl Target {
    fn options(&self, probe: &str, proc_name: &str, session: Option<SessionStart>) -> SpawnOptions {
        match self {
            Self::Real { program, sandbox } => {
                let mut options = SpawnOptions::new(sandbox, session);
                options.program = program.clone();
                options.model = Some("haiku".into());
                options.extra_args = ["--strict-mcp-config", "--setting-sources", "project,local"]
                    .map(String::from)
                    .into();
                options.env = vec![("DISABLE_AUTOUPDATER".into(), "1".into())];
                options
            }
            Self::Fake { program, fixtures } => {
                let mut options = SpawnOptions::new(fixtures, session);
                options.program = program.into();
                options.env = vec![
                    ("FAKE_CLAUDE_FIXTURE".into(), self.fixture(probe).into()),
                    ("FAKE_CLAUDE_PROC".into(), proc_name.into()),
                ];
                options
            }
        }
    }

    fn fixture(&self, probe: &str) -> PathBuf {
        match self {
            Self::Fake { fixtures, .. } => fixtures.join("stream").join(format!("{probe}.jsonl")),
            Self::Real { .. } => PathBuf::new(),
        }
    }

    fn sandbox(&self) -> Option<&Path> {
        match self {
            Self::Real { sandbox, .. } => Some(sandbox),
            Self::Fake { .. } => None,
        }
    }
}

/// One check's outcome: a note on success, the reason on failure.
pub type Outcome = Result<String, String>;

/// Runs every check in order and returns each one's outcome. Stops after `version` if the CLI
/// is unusable or untested (unless `allow_untested`). `before_each` runs before every session
/// check (the real run resets the sandbox there).
pub async fn run_checks(
    target: &Target,
    allow_untested: bool,
    before_each: &dyn Fn() -> Result<(), String>,
) -> Vec<(&'static str, Outcome)> {
    let mut outcomes = vec![("version", check_version(target, allow_untested).await)];
    if outcomes[0].1.is_err() {
        return outcomes;
    }
    for name in [
        "text",
        "allow",
        "deny",
        "always",
        "interrupt-tool",
        "interrupt-text",
        "resume",
    ] {
        let outcome = match before_each() {
            Err(e) => Err(e),
            Ok(()) => match name {
                "text" => check_text(target).await,
                "allow" => check_allow(target).await,
                "deny" => check_deny(target).await,
                "always" => check_always(target).await,
                "interrupt-tool" => check_interrupt_tool(target).await,
                "interrupt-text" => check_interrupt_text(target).await,
                _ => check_resume(target).await,
            },
        };
        outcomes.push((name, outcome));
    }
    outcomes
}

async fn check_version(target: &Target, allow_untested: bool) -> Outcome {
    let (program, env): (OsString, Vec<(OsString, OsString)>) = match target {
        Target::Real { program, .. } => (
            program.clone(),
            vec![("DISABLE_AUTOUPDATER".into(), "1".into())],
        ),
        Target::Fake { program, .. } => (
            program.into(),
            vec![("FAKE_CLAUDE_FIXTURE".into(), target.fixture("p00").into())],
        ),
    };
    match detect(&program, &env).await {
        Support::Tested(v) => Ok(format!("{v}, a tested version")),
        Support::Untested(v) if allow_untested => Ok(format!("{v}, untested (allowed)")),
        Support::Untested(v) => Err(format!(
            "{v} is not a tested version; pass --allow-untested to run the checks anyway"
        )),
        Support::Unavailable(why) => Err(why),
    }
}

/// The real run also needs the CLI logged in; `claude auth status` says so.
pub async fn require_login(program: &OsString) -> Result<(), String> {
    let output = run_cli(program, &["auth", "status"], &[], WAIT)
        .await
        .map_err(|e| format!("cannot run claude auth status: {e}"))?;
    let status: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("claude auth status did not print JSON ({e})"))?;
    if status["loggedIn"] != true {
        return Err("the CLI is not logged in; run `claude auth login` first".into());
    }
    Ok(())
}

const ALLOW_PROMPT: &str = "Use the Bash tool to run exactly this command, nothing else: touch \
hive-probe-allow.txt  Then reply with the word: done";
const DENY_PROMPT: &str = "Use the Bash tool to run exactly this command, nothing else: touch \
hive-probe-deny.txt  If it is refused, reply with the word: refused";
const ALWAYS_PROMPT: &str = "Use the Bash tool to run exactly this command, nothing else: touch \
hive-probe-always.txt  Then reply with the word: done";
const AGAIN_PROMPT: &str = "Run the exact same Bash command again: touch hive-probe-always.txt  Then reply with the word: again";
const SLEEP_PROMPT: &str =
    "Use the Bash tool to run exactly: sleep 20 && echo finished  Then reply with its output.";
const COUNT_PROMPT: &str = "Without using any tools, write the numbers from 1 to 400 as plain \
text, one per line, with nothing else.";

async fn check_text(target: &Target) -> Outcome {
    let mut s = Session::start(target, "p10", "main", None).await?;
    let one = s.turn(Plan::say("Reply with exactly: ok")).await?;
    expect_reply(&one, "ok")?;
    let two = s.turn(Plan::say("Reply with exactly: two")).await?;
    expect_reply(&two, "two")?;
    s.close().await?;
    Ok("initialize and two turns in one process".into())
}

async fn check_allow(target: &Target) -> Outcome {
    let mut s = Session::start(target, "p11-permission-allow", "main", None).await?;
    let turn = s
        .turn(Plan::say(ALLOW_PROMPT).answer(&PermissionAnswer::allow))
        .await?;
    expect_one_bash_permission(&turn)?;
    expect_reply(&turn, "done")?;
    s.close().await?;
    expect_file(target, "hive-probe-allow.txt", true)?;
    Ok("asked once, allowed, the tool ran".into())
}

async fn check_deny(target: &Target) -> Outcome {
    let mut s = Session::start(target, "p12-permission-deny", "main", None).await?;
    let deny = |_: &PermissionRequest| PermissionAnswer::deny("Denied by the Hive smoke check.");
    let turn = s.turn(Plan::say(DENY_PROMPT).answer(&deny)).await?;
    expect_one_bash_permission(&turn)?;
    expect_reply(&turn, "refused")?;
    s.close().await?;
    expect_file(target, "hive-probe-deny.txt", false)?;
    Ok("asked once, denied, the model was told".into())
}

async fn check_always(target: &Target) -> Outcome {
    let mut s = Session::start(target, "p13-permission-always", "main", None).await?;
    let first = s
        .turn(Plan::say(ALWAYS_PROMPT).answer(&PermissionAnswer::allow_always))
        .await?;
    expect_one_bash_permission(&first)?;
    if !first.permissions[0].can_allow_always() {
        return Err("the permission request suggested no rule to save".into());
    }
    expect_reply(&first, "done")?;
    // The saved rule covers the same command: a second request fails the turn.
    let second = s.turn(Plan::say(AGAIN_PROMPT)).await?;
    expect_reply(&second, "again")?;
    s.close().await?;
    if let Some(sandbox) = target.sandbox() {
        let path = sandbox.join(".claude").join("settings.local.json");
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("the CLI saved no rule: cannot read {}: {e}", path.display()))?;
        if !text.contains("touch hive-probe-always.txt") {
            return Err(format!(
                "{} has no rule for the command: {text}",
                path.display()
            ));
        }
    }
    Ok("rule saved; the same command ran again without asking".into())
}

fn task_started(event: &Event) -> bool {
    matches!(event, Event::System(System::TaskStarted(_)))
}

fn text_streaming(event: &Event) -> bool {
    matches!(
        event,
        Event::Stream(line) if matches!(line.event, hive_protocol::event::StreamEvent::ContentBlockDelta { .. })
    )
}

async fn check_interrupt_tool(target: &Target) -> Outcome {
    // The probe stopped 1.5 s after the Bash tool's task started.
    let plan = Plan::say(SLEEP_PROMPT).interrupt(task_started, Duration::from_millis(1500));
    check_interrupt(target, "p14b", plan, "aborted_tools").await
}

async fn check_interrupt_text(target: &Target) -> Outcome {
    // The probe stopped 0.4 s into the text stream.
    let plan = Plan::say(COUNT_PROMPT).interrupt(text_streaming, Duration::from_millis(400));
    check_interrupt(target, "p15b", plan, "aborted_streaming").await
}

async fn check_interrupt(target: &Target, probe: &str, plan: Plan<'_>, reason: &str) -> Outcome {
    let mut s = Session::start(target, probe, "main", None).await?;
    let stopped = s.turn(plan).await?;
    if !matches!(stopped.interrupt, Some(Reply::Interrupt { .. })) {
        return Err(format!("no interrupt reply: {:?}", stopped.interrupt));
    }
    let got = stopped.result.terminal_reason.as_deref();
    if got != Some(reason) {
        return Err(format!("the turn ended with {got:?}, not {reason}"));
    }
    let after = s.turn(Plan::say("Reply with exactly: after")).await?;
    expect_reply(&after, "after")?;
    s.close().await?;
    Ok(format!("{reason}, then the next turn ran"))
}

async fn check_resume(target: &Target) -> Outcome {
    let chosen = SessionStart::new_session();
    let session = match target {
        Target::Real { .. } => Some(chosen.clone()),
        Target::Fake { .. } => None,
    };
    let mut first = Session::start(target, "p21-resume-fork", "main", session).await?;
    let turn = first
        .turn(Plan::say(
            "Remember the word quince. Reply with exactly: ok",
        ))
        .await?;
    expect_reply(&turn, "ok")?;
    let id = first
        .session_id
        .clone()
        .ok_or("system/init gave no session id")?;
    if let (Target::Real { .. }, SessionStart::New(chosen)) = (target, &chosen)
        && &id != chosen
    {
        return Err(format!("--session-id {chosen} ran as session {id}"));
    }
    first.close().await?;

    let mut resumed = Session::start(
        target,
        "p21-resume-fork",
        "b",
        Some(SessionStart::Resume(id.clone())),
    )
    .await?;
    let turn = resumed
        .turn(Plan::say("What word did I ask you to remember? One word."))
        .await?;
    expect_reply(&turn, "quince")?;
    if resumed.session_id.as_deref() != Some(id.as_str()) {
        return Err(format!(
            "--resume ran as {:?}, not {id}",
            resumed.session_id
        ));
    }
    resumed.close().await?;

    let mut fork = Session::start(
        target,
        "p21-resume-fork",
        "c",
        Some(SessionStart::Fork(id.clone())),
    )
    .await?;
    let turn = fork
        .turn(Plan::say("Same question: what word? One word."))
        .await?;
    expect_reply(&turn, "quince")?;
    if fork.session_id.is_none() || fork.session_id.as_deref() == Some(id.as_str()) {
        return Err(format!("--fork-session kept session {:?}", fork.session_id));
    }
    fork.close().await?;
    Ok("resumed and forked; both remembered the word".into())
}

fn expect_reply(turn: &Turn, word: &str) -> Result<(), String> {
    let text = turn.result.result.as_deref().unwrap_or_default();
    if turn.result.is_error == Some(true) || !text.to_lowercase().contains(word) {
        return Err(format!(
            "expected a reply with {word:?}, got {:?} ({:?}, {:?})",
            text, turn.result.subtype, turn.result.terminal_reason
        ));
    }
    Ok(())
}

fn expect_one_bash_permission(turn: &Turn) -> Result<(), String> {
    let tools: Vec<&str> = turn
        .permissions
        .iter()
        .map(|p| p.tool_name.as_str())
        .collect();
    if tools != ["Bash"] {
        return Err(format!(
            "expected one Bash permission request, got {tools:?}"
        ));
    }
    Ok(())
}

fn expect_file(target: &Target, name: &str, exists: bool) -> Result<(), String> {
    let Some(sandbox) = target.sandbox() else {
        return Ok(());
    };
    let path = sandbox.join(name);
    if path.exists() != exists {
        let state = if exists { "missing" } else { "present" };
        return Err(format!("{} is {state}", path.display()));
    }
    Ok(())
}

/// Picks the event a turn interrupts after.
type Trigger = fn(&Event) -> bool;

/// What one turn sends and how it answers.
struct Plan<'a> {
    text: &'a str,
    /// `None`: a permission request fails the turn.
    answer: Option<&'a dyn Fn(&PermissionRequest) -> PermissionAnswer>,
    /// Send an interrupt this long after the first event the predicate picks.
    interrupt: Option<(Trigger, Duration)>,
}

impl<'a> Plan<'a> {
    fn say(text: &'a str) -> Self {
        Self {
            text,
            answer: None,
            interrupt: None,
        }
    }

    fn answer(mut self, answer: &'a dyn Fn(&PermissionRequest) -> PermissionAnswer) -> Self {
        self.answer = Some(answer);
        self
    }

    fn interrupt(mut self, after: Trigger, delay: Duration) -> Self {
        self.interrupt = Some((after, delay));
        self
    }
}

struct Turn {
    result: TurnResult,
    permissions: Vec<PermissionRequest>,
    interrupt: Option<Reply>,
}

/// One child and its owner loop.
struct Session {
    _driver: Driver,
    events: mpsc::Receiver<ChildEvent>,
    child: Child,
    requests: Requests,
    session_id: Option<String>,
    /// Lines Hive could not fully read; a check with any fails.
    unknown: Vec<String>,
}

impl Session {
    async fn start(
        target: &Target,
        probe: &str,
        proc_name: &str,
        session: Option<SessionStart>,
    ) -> Result<Self, String> {
        let (mut driver, events) = Driver::new();
        let child = driver
            .spawn(&target.options(probe, proc_name, session))
            .map_err(|e| format!("cannot start the CLI: {e}"))?;
        let mut s = Self {
            _driver: driver,
            events,
            child,
            requests: Requests::default(),
            session_id: None,
            unknown: Vec::new(),
        };
        match s.request(Request::Initialize).await? {
            Reply::Initialize(_) => Ok(s),
            other => Err(format!("initialize replied {other:?}")),
        }
    }

    /// The next stdout event. The child exiting first is an error carrying its stderr.
    async fn next(&mut self) -> Result<Event, String> {
        loop {
            let event = tokio::time::timeout(WAIT, self.events.recv())
                .await
                .map_err(|_| format!("nothing from the CLI for {} s", WAIT.as_secs()))?
                .ok_or("the event channel closed")?;
            match event.kind {
                ChildEventKind::Event(event) => {
                    self.note(&event);
                    return Ok(event);
                }
                ChildEventKind::Oversize(len) => {
                    self.unknown.push(format!("a {len}-byte line, skipped"));
                }
                ChildEventKind::ReadError(e) => return Err(format!("reading stdout failed: {e}")),
                ChildEventKind::Exited(exit) => {
                    return Err(format!(
                        "the CLI exited early (code {:?}): {}",
                        exit.code,
                        exit.stderr_tail.trim()
                    ));
                }
            }
        }
    }

    fn note(&mut self, event: &Event) {
        if let Event::System(System::Init(init)) = event {
            self.session_id = init.session_id.clone();
        }
        if !event.is_fully_known() {
            let mut shown = format!("{event:?}");
            shown.truncate(300);
            self.unknown.push(shown);
        }
    }

    fn send(&self, message: &Outbound) -> Result<(), String> {
        self.child.send(message).map_err(|e| e.to_string())
    }

    async fn request(&mut self, request: Request) -> Result<Reply, String> {
        let (id, message) = self.requests.send(request);
        self.send(&message)?;
        loop {
            if let Event::ControlResponse(response) = self.next().await?
                && let Some(resolved) = self.requests.resolve(response)
                && resolved.request_id == id
            {
                return resolved.reply.map_err(|e| e.message);
            }
        }
    }

    /// Sends the plan's message and plays the turn out to its `result` (and to the interrupt's
    /// reply, if one was sent).
    async fn turn(&mut self, plan: Plan<'_>) -> Result<Turn, String> {
        self.send(&Outbound::User(UserInput::text(plan.text)))?;
        let mut permissions = Vec::new();
        let mut interrupt_id: Option<String> = None;
        let mut interrupt = None;
        let mut result = None;
        loop {
            if result.is_some() && (interrupt_id.is_none() || interrupt.is_some()) {
                break;
            }
            match self.next().await? {
                Event::ControlRequest(request) => {
                    // Requests of other kinds were answered by the driver.
                    if let CliRequestKind::CanUseTool(permission) = &request.kind {
                        let Some(answer) = plan.answer else {
                            return Err(format!(
                                "the CLI asked to use {} but this turn expects no permission request",
                                permission.tool_name
                            ));
                        };
                        self.send(&Outbound::Answer(Answer::permission(
                            &request,
                            answer(permission),
                        )))?;
                        permissions.push(permission.clone());
                    }
                }
                Event::ControlResponse(response) => {
                    if let Some(resolved) = self.requests.resolve(response)
                        && Some(&resolved.request_id) == interrupt_id.as_ref()
                    {
                        interrupt = Some(
                            resolved
                                .reply
                                .map_err(|e| format!("the interrupt failed: {}", e.message))?,
                        );
                    }
                }
                Event::Result(r) => result = Some(r),
                event if event.ends_turn() => {
                    return Err(format!(
                        "the turn ended with a result Hive could not read: {event:?}"
                    ));
                }
                event => {
                    if interrupt_id.is_none()
                        && let Some((after, delay)) = plan.interrupt
                        && after(&event)
                    {
                        tokio::time::sleep(delay).await;
                        let (id, message) = self.requests.send(Request::Interrupt);
                        self.send(&message)?;
                        interrupt_id = Some(id);
                    }
                }
            }
        }
        if plan.interrupt.is_some() && interrupt_id.is_none() {
            return Err("the turn ended before the moment to interrupt it".into());
        }
        Ok(Turn {
            result: result.expect("the loop ends only with a result"),
            permissions,
            interrupt,
        })
    }

    /// Closes stdin and waits for a clean exit; fails on any line Hive could not fully read.
    async fn close(mut self) -> Result<(), String> {
        self.child.shutdown(Duration::from_secs(10));
        let exit = loop {
            let event = tokio::time::timeout(WAIT, self.events.recv())
                .await
                .map_err(|_| "the CLI did not exit".to_owned())?
                .ok_or("the event channel closed")?;
            match event.kind {
                ChildEventKind::Exited(exit) => break exit,
                ChildEventKind::Event(event) => self.note(&event),
                ChildEventKind::Oversize(len) => {
                    self.unknown.push(format!("a {len}-byte line, skipped"));
                }
                ChildEventKind::ReadError(e) => return Err(format!("reading stdout failed: {e}")),
            }
        };
        if exit.code != Some(0) || exit.killed || !exit.problems.is_empty() {
            return Err(format!(
                "the CLI did not exit cleanly ({:?}, killed {}, {:?}): {}",
                exit.code,
                exit.killed,
                exit.problems,
                exit.stderr_tail.trim()
            ));
        }
        if !self.unknown.is_empty() {
            return Err(format!(
                "{} line(s) Hive could not fully read:\n    {}",
                self.unknown.len(),
                self.unknown.join("\n    ")
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fake_claude, repo};

    fn fake() -> Target {
        Target::Fake {
            program: fake_claude(),
            fixtures: repo().join("fixtures/cli-2.1.296"),
        }
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn every_check_passes_against_the_probes_it_mirrors() {
        let outcomes = block_on(run_checks(&fake(), false, &|| Ok(())));
        let names: Vec<&str> = outcomes.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            [
                "version",
                "text",
                "allow",
                "deny",
                "always",
                "interrupt-tool",
                "interrupt-text",
                "resume"
            ]
        );
        for (name, outcome) in &outcomes {
            assert!(outcome.is_ok(), "{name}: {outcome:?}");
        }
    }

    #[test]
    fn a_check_fails_when_the_cli_strays_from_what_it_expects() {
        // p12 recorded a deny, so answering allow makes fake-claude stop: the check fails.
        let outcome = block_on(async {
            let mut s = Session::start(&fake(), "p12-permission-deny", "main", None).await?;
            s.turn(Plan::say(DENY_PROMPT).answer(&PermissionAnswer::allow))
                .await
                .map(|_| ())
        });
        let error = outcome.unwrap_err();
        assert!(error.contains("exited early"), "{error}");
    }

    #[test]
    fn an_untested_version_stops_the_run_unless_allowed() {
        let tmp = tempfile::tempdir().unwrap();
        let fixtures = tmp.path().join("cli-2.1.300");
        fs::create_dir_all(fixtures.join("stream")).unwrap();
        fs::write(
            fixtures.join("index.json"),
            r#"{"cli_version": "2.1.300", "probes": {}}"#,
        )
        .unwrap();
        fs::write(fixtures.join("stream/p00.jsonl"), "").unwrap();
        let target = Target::Fake {
            program: fake_claude(),
            fixtures,
        };
        let stopped = block_on(run_checks(&target, false, &|| Ok(())));
        assert_eq!(stopped.len(), 1);
        assert!(
            stopped[0]
                .1
                .as_ref()
                .unwrap_err()
                .contains("--allow-untested")
        );
        let allowed = block_on(check_version(&target, true));
        assert_eq!(allowed, Ok("2.1.300, untested (allowed)".into()));
    }

    #[test]
    fn a_failed_reset_fails_each_check_without_running_it() {
        let outcomes = block_on(run_checks(&fake(), false, &|| Err("no sandbox".into())));
        assert_eq!(outcomes.len(), 8);
        assert!(outcomes[0].1.is_ok());
        assert!(
            outcomes[1..]
                .iter()
                .all(|(_, o)| o == &Err("no sandbox".into()))
        );
    }
}
