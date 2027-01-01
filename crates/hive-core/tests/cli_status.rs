//! The banners' data through fake-claude: an untested version and a logged-out CLI each show,
//! and a tested, logged-in CLI shows neither.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use hive_core::overview::{CliStatus, LoginState, VersionState, check_cli, check_login};

/// fake-claude from the same build. `cargo test --workspace` builds it before any test runs.
fn fake_claude() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let dir = deps.parent().unwrap().parent().unwrap();
    let exe = dir.join(format!("fake-claude{}", std::env::consts::EXE_SUFFIX));
    assert!(
        exe.is_file(),
        "{} is missing; run `cargo test --workspace` so it is built",
        exe.display()
    );
    exe
}

/// fake-claude's environment for a CLI of `version` whose `auth status` prints `auth`.
fn cli(dir: &Path, version: &str, auth: &str) -> Vec<(OsString, OsString)> {
    fs::create_dir_all(dir.join("stream")).unwrap();
    fs::write(
        dir.join("index.json"),
        format!(r#"{{"cli_version": "{version}"}}"#),
    )
    .unwrap();
    let fixture = dir.join("stream/none.jsonl");
    fs::write(&fixture, "").unwrap();
    let auth_file = dir.join("auth.json");
    fs::write(&auth_file, auth).unwrap();
    vec![
        ("FAKE_CLAUDE_FIXTURE".into(), fixture.into()),
        ("FAKE_CLAUDE_AUTH".into(), auth_file.into()),
    ]
}

#[tokio::test]
async fn a_tested_logged_in_cli_needs_no_banner() {
    let tmp = tempfile::tempdir().unwrap();
    let env = cli(tmp.path(), "2.1.296", r#"{"loggedIn": true}"#);
    assert_eq!(
        check_cli(fake_claude().as_os_str(), &env).await,
        CliStatus {
            version: VersionState::Tested {
                version: "2.1.296".into()
            },
            login: LoginState::LoggedIn {
                method: None,
                key_source: None,
                plan: None
            },
        }
    );
}

/// The header names what sessions bill: the claude.ai plan, or a key in their environment
/// (2.1.296's `auth status` shapes).
#[tokio::test]
async fn the_login_says_what_sessions_bill() {
    let tmp = tempfile::tempdir().unwrap();
    let key = r#"{"loggedIn": true, "authMethod": "api_key", "apiProvider": "firstParty",
        "apiKeySource": "ANTHROPIC_API_KEY"}"#;
    let env = cli(tmp.path(), "2.1.296", key);
    assert_eq!(
        check_login(fake_claude().as_os_str(), &env).await,
        LoginState::LoggedIn {
            method: Some("api_key".into()),
            key_source: Some("ANTHROPIC_API_KEY".into()),
            plan: None
        }
    );
    let plan = r#"{"loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "max"}"#;
    let env = cli(tmp.path(), "2.1.296", plan);
    assert_eq!(
        check_login(fake_claude().as_os_str(), &env).await,
        LoginState::LoggedIn {
            method: Some("claude.ai".into()),
            key_source: None,
            plan: Some("max".into())
        }
    );
}

#[tokio::test]
async fn an_untested_version_and_a_logged_out_cli_each_show() {
    let tmp = tempfile::tempdir().unwrap();
    let env = cli(tmp.path(), "2.1.300", r#"{"loggedIn": false}"#);
    let status = check_cli(fake_claude().as_os_str(), &env).await;
    assert_eq!(
        status.version,
        VersionState::Untested {
            version: "2.1.300".into(),
            tested: vec![
                "2.1.296".into(),
                "2.1.305".into(),
                "2.1.311".into(),
                "2.1.316".into(),
                "2.1.318".into(),
                "2.1.321".into(),
                "2.1.322".into(),
                "2.1.325".into(),
                "2.1.332".into(),
                "2.1.346".into(),
                "2.1.353".into(),
                "2.1.356".into(),
                "2.1.358".into()
            ]
        }
    );
    assert_eq!(status.login, LoginState::LoggedOut);
    let env = cli(tmp.path(), "2.1.300", r#"{"loggedIn": true}"#);
    let later = check_login(fake_claude().as_os_str(), &env).await;
    assert!(
        matches!(later, LoginState::LoggedIn { .. }),
        "a later check clears the login banner: {later:?}"
    );
}

#[tokio::test]
async fn a_cli_that_cannot_be_asked_is_unavailable_with_its_reason() {
    let missing = Path::new("no-such-claude.exe");
    let status = check_cli(missing.as_os_str(), &[]).await;
    let VersionState::Unavailable { reason } = status.version else {
        panic!("{status:?}")
    };
    assert!(reason.contains("cannot run"), "{reason}");
    let LoginState::Unavailable { reason } = status.login else {
        panic!()
    };
    assert!(reason.contains("cannot run"), "{reason}");
}
