//! Phase 7b.33's code review: the findings fixed in core, each test naming its finding.

use std::fs;

use hive_core::tasks::{self, Author, PhaseChange, Stamp, Status, TaskCall, TasksStore};

const P: &str = "E:/p";

fn user() -> Stamp {
    Stamp {
        by: Author::User,
        at_ms: 1,
    }
}

fn session() -> Stamp {
    Stamp {
        by: Author::Session { id: "s1".into() },
        at_ms: 2,
    }
}

/// Finding 1: a change that cannot be saved is refused whole, so the caller's error is true: a
/// retry adds no second copy.
#[test]
fn review_f1_a_change_that_cannot_be_saved_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("tasks.json"),
        r#"{"version": 99, "next": 3, "projects": {}}"#,
    )
    .unwrap();
    let (mut store, notice) = TasksStore::load(tmp.path());
    assert!(notice.is_some(), "a newer Hive's file");
    let refused = store.add_phase(P, "Fixes", Status::Planned, None, user());
    assert!(refused.unwrap_err().contains("not saved"));
    assert!(
        store.get(P).phases.is_empty(),
        "nothing held in memory either"
    );
    let again = tasks::run(
        &mut store,
        P,
        TaskCall::AddPhase {
            name: "Fixes".into(),
            position: None,
        },
        session(),
    );
    assert!(again.is_err());
    assert!(store.get(P).phases.is_empty(), "a retry adds nothing");
}

/// Finding 7: only the user's word makes a phase active; a session's update_phase may not.
#[test]
fn review_f7_a_session_cannot_make_a_phase_active() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut store, _) = TasksStore::load(tmp.path());
    let (phase, _) = store
        .add_phase(P, "Agent's", Status::Planned, None, session())
        .unwrap();
    let to = |status| TaskCall::UpdatePhase {
        phase: phase.id.clone(),
        change: PhaseChange {
            status: Some(status),
            ..Default::default()
        },
    };
    let refused = tasks::run(&mut store, P, to(Status::Active), session());
    assert!(refused.unwrap_err().contains("active"));
    assert_eq!(store.get(P).phases[0].status, Status::Planned);
    // Its other statuses still go, and the user's word makes it active.
    assert!(tasks::run(&mut store, P, to(Status::Done), session()).is_ok());
    let change = PhaseChange {
        status: Some(Status::Active),
        ..Default::default()
    };
    store.update_phase(P, &phase.id, change, user()).unwrap();
    assert_eq!(store.get(P).phases[0].status, Status::Active);
}
