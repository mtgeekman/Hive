//! The Settings page's local model servers (Phase 7b.26, item 258): the shell keeps a server's key
//! in the Windows Credential Manager on the user's Save (the spec's pillar 1 amendment of
//! 2026-11-11) and core keeps the rest. The key comes in from the Settings field and never goes
//! back out: the UI is told only whether one is saved.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use hive_core::local::LocalServer;
use hive_core::settings::Settings;

use crate::hive::Hive;

type Hold<'a> = tauri::State<'a, Arc<Hive>>;

/// The explanations asked for and not yet answered (7b.50), by the number the page gave each, with
/// what cancels it; one runs at a time, since a user's server slows as more do.
#[derive(Default)]
pub struct Explaining {
    asked: Mutex<HashMap<u32, Arc<AtomicBool>>>,
    turn: tokio::sync::Mutex<()>,
}

impl Explaining {
    fn asked(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Arc<AtomicBool>>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Has the server Settings picked explain `command`, on the user's click (`local::explain_command`).
#[tauri::command]
pub async fn explain_command(
    hive: Hold<'_>,
    explaining: tauri::State<'_, Explaining>,
    ask: u32,
    shell: Option<String>,
    command: String,
) -> Result<String, String> {
    let cancelled = Arc::new(AtomicBool::new(false));
    explaining.asked().insert(ask, cancelled.clone());
    let answer = explain(&hive, &explaining, shell, command, cancelled).await;
    explaining.asked().remove(&ask);
    answer
}

async fn explain(
    hive: &Hold<'_>,
    explaining: &Explaining,
    shell: Option<String>,
    command: String,
    cancelled: Arc<AtomicBool>,
) -> Result<String, String> {
    let _turn = explaining.turn.lock().await;
    if cancelled.load(Ordering::Relaxed) {
        return Err(hive_core::local::CANCELLED.into());
    }
    let server = hive
        .with_state(|state| {
            let id = state.settings().explain_server?;
            state.local_server(&id)
        })
        .await?
        .ok_or("Pick a local model to explain commands in Settings.")?;
    let program = crate::hive::program();
    tokio::task::spawn_blocking(move || {
        let key = hive_platform::read_key(&server.id)
            .map_err(|e| format!("Windows could not read the server's key: {e}"))?;
        hive_core::local::explain_command(
            &program,
            &server,
            key,
            shell.as_deref(),
            &command,
            &cancelled,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Ends the explanation the page numbered `ask`, or takes it out of the line.
#[tauri::command]
pub fn cancel_explain(explaining: tauri::State<'_, Explaining>, ask: u32) {
    if let Some(cancelled) = explaining.asked().get(&ask) {
        cancelled.store(true, Ordering::Relaxed);
    }
}

/// Picks the server that explains commands, or none.
#[tauri::command]
pub async fn set_explain_server(hive: Hold<'_>, id: Option<String>) -> Result<Settings, String> {
    hive.with_state(move |state| state.set_explain_server(id))
        .await?
}

/// What Save does with a server's key: keeps the one saved, replaces it, or removes it.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "key")]
pub enum KeyChange {
    Keep,
    Set(String),
    Remove,
}

/// Saves a server from the Settings page, and its key as `key` says.
#[tauri::command]
pub async fn save_local_server(
    hive: Hold<'_>,
    server: LocalServer,
    key: KeyChange,
) -> Result<Settings, String> {
    // Checked before the key is touched, so a refused server leaves the store as it was.
    let server = hive_core::local::check_server(server)?;
    // Core's copy and the engine's change together, as every setting with two copies does
    // (7b.43): two saves at once could otherwise reach them in opposite orders.
    let _both = hive.both_copies().await;
    let id = server.id.clone();
    let settings = hive
        .with_state(move |state| state.save_local_server(server))
        .await??;
    // Agents run on the servers as Settings keeps them (item 264).
    hive.engine()
        .local_servers(settings.local_servers.clone())
        .await?;
    tokio::task::spawn_blocking(move || match key {
        KeyChange::Keep => Ok(()),
        KeyChange::Set(secret) if secret.trim().is_empty() => hive_platform::remove_key(&id),
        KeyChange::Set(secret) => hive_platform::save_key(&id, secret.trim()),
        KeyChange::Remove => hive_platform::remove_key(&id),
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("The server was saved, but Windows refused its key: {e}"))?;
    Ok(settings)
}

/// Removes a server and its key. Its sessions' records stay, so they are refused rather than
/// resumed on the user's login (review finding 2); a session running on it carries on.
#[tauri::command]
pub async fn remove_local_server(hive: Hold<'_>, id: String) -> Result<Settings, String> {
    let _both = hive.both_copies().await;
    let gone = id.clone();
    tokio::task::spawn_blocking(move || hive_platform::remove_key(&gone))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Windows refused to remove the server's key: {e}"))?;
    let settings = hive
        .with_state(move |state| state.remove_local_server(&id))
        .await??;
    hive.engine()
        .local_servers(settings.local_servers.clone())
        .await?;
    Ok(settings)
}

/// Whether server `id` has a key saved; the key itself never leaves the shell.
#[tauri::command]
pub async fn local_key_saved(id: String) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || hive_platform::read_key(&id).map(|k| k.is_some()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Windows could not read the key store: {e}"))
}

/// Tests server `id` as saved, on the user's click: the server's reply, or why there was none.
#[tauri::command]
pub async fn test_local_server(hive: Hold<'_>, id: String) -> Result<String, String> {
    let wanted = id.clone();
    let server = hive
        .with_state(move |state| state.local_server(&wanted))
        .await?
        .ok_or_else(|| format!("Settings has no local server \"{id}\"."))?;
    let program = crate::hive::program();
    tokio::task::spawn_blocking(move || {
        let key = hive_platform::read_key(&server.id)
            .map_err(|e| format!("Windows could not read the server's key: {e}"))?;
        hive_core::local::test_server(&program, &server, key, hive_core::local::TEST_TIMEOUT)
    })
    .await
    .map_err(|e| e.to_string())?
}
