//! The IPC commands (the spec's forward contract: small, and additions earn their way in).
//! Each that reads core's state waits for the startup scan, then runs off the async threads;
//! the types are core's, and their TypeScript is generated into `ui/src/generated/core.ts`.

use std::sync::Arc;

use hive_core::layout::Cell;
use hive_core::overview::{CliStatus, Overview};
use hive_core::render::{PayloadRef, SessionFacts};
use hive_core::state::{Counters, SessionPage};
use hive_core::transcript::open::Payload;
use tauri::{AppHandle, State};

use crate::hive::Hive;

type Hold<'a> = State<'a, Arc<Hive>>;

#[tauri::command]
pub async fn overview(hive: Hold<'_>) -> Result<Overview, String> {
    hive.with_state(|state| state.overview()).await
}

#[tauri::command]
pub fn cli_status(hive: Hold<'_>) -> CliStatus {
    hive.cli_status()
}

#[tauri::command]
pub async fn counters(hive: Hold<'_>) -> Result<Counters, String> {
    hive.with_state(|state| state.counters()).await
}

#[tauri::command]
pub async fn place(hive: Hold<'_>, key: String, cell: Cell) -> Result<Overview, String> {
    hive.with_state(move |state| state.place(&key, cell)).await
}

#[tauri::command]
pub async fn set_hidden(hive: Hold<'_>, key: String, hidden: bool) -> Result<Overview, String> {
    hive.with_state(move |state| state.set_hidden(&key, hidden))
        .await
}

#[tauri::command]
pub async fn create_region(
    hive: Hold<'_>,
    name: String,
    cells: Vec<Cell>,
) -> Result<Overview, String> {
    let made = hive.with_state(move |state| state.create_region(&name, &cells));
    made.await?.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_region(
    hive: Hold<'_>,
    id: String,
    name: Option<String>,
    cells: Option<Vec<Cell>>,
) -> Result<Overview, String> {
    let updated =
        hive.with_state(move |state| state.update_region(&id, name.as_deref(), cells.as_deref()));
    updated.await?.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_region(hive: Hold<'_>, id: String) -> Result<Overview, String> {
    let deleted = hive.with_state(move |state| state.delete_region(&id));
    deleted.await?.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn tidy(hive: Hold<'_>) -> Result<Overview, String> {
    hive.with_state(|state| state.tidy()).await
}

/// The session's last page; its history is then read in the background.
#[tauri::command]
pub async fn open_session(
    app: AppHandle,
    hive: Hold<'_>,
    session: String,
) -> Result<SessionPage, String> {
    let id = session.clone();
    let (page, shared) = hive
        .with_window(move |window| window.open_session(&id))
        .await??;
    if !page.complete {
        hive.read_history(&app, session, shared);
    }
    Ok(page)
}

#[tauri::command]
pub async fn earlier(hive: Hold<'_>, session: String, before: u64) -> Result<SessionPage, String> {
    hive.with_window(move |window| window.earlier(&session, before))
        .await?
}

/// The last `count` items of an open session: the window the UI fetches again once the
/// history is read.
#[tauri::command]
pub async fn latest(hive: Hold<'_>, session: String, count: usize) -> Result<SessionPage, String> {
    hive.with_window(move |window| window.latest(&session, count))
        .await?
}

#[tauri::command]
pub async fn payload(
    hive: Hold<'_>,
    session: String,
    source: PayloadRef,
) -> Result<Payload, String> {
    hive.with_window(move |window| window.payload(&session, source))
        .await?
}

/// The whole patch an edit's tool row heads; `source` is its result's preview source.
#[tauri::command]
pub async fn patch(
    hive: Hold<'_>,
    session: String,
    source: PayloadRef,
) -> Result<Vec<String>, String> {
    hive.with_window(move |window| window.patch(&session, source))
        .await?
}

/// What an open session's history says beside its rows: the right panel's facts.
#[tauri::command]
pub async fn facts(hive: Hold<'_>, session: String) -> Result<SessionFacts, String> {
    hive.with_window(move |window| window.facts(&session))
        .await?
}

/// Opens a link from a transcript in the user's browser; only http, https and mailto links.
#[tauri::command]
pub async fn open_link(url: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || hive_platform::open_link(&url))
        .await
        .map_err(|e| format!("opening the link stopped: {e}"))?
        .map_err(|e| format!("cannot open that link: {e}"))
}
