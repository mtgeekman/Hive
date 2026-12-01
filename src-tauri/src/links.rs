//! One Hive per data folder, and `hive://` links (Phase 7b.24, item 244, decided with the user
//! 2026-11-07). Before the window opens, `claim` hands what this start was given (a link, or
//! nothing) to a Hive already running on the same data folder, which then exits this one; else it
//! listens for later starts. A later start's message lands in `Followed`: a link is kept for the UI
//! to take (it is told to look), and either brings the window forward.
//!
//! The bench never claims: it runs beside the user's Hive on scratch folders of its own.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver};

use hive_core::links::{self, Followed};
use tauri::{AppHandle, Emitter, Manager};

/// Tells the UI a followed link waits for it (`take_links`).
pub const LINK_EVENT: &str = "hive-link";

/// What this start does: run, with later starts' messages coming on the receiver, or stop, having
/// handed them to the Hive that runs.
pub enum Claim {
    Run(Option<Receiver<String>>),
    HandedOver,
}

/// `%APPDATA%\Hive`, or the folder `HIVE_DATA` names: where this start's layout, settings and
/// notes are, as Tauri's own lookup (the app's identifier) finds it once it runs.
pub fn data_folder() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from)?;
    Some(crate::bench::data_folder(roaming.join("Hive")))
}

/// Hands this start's link (or `show`) to the Hive on the same data folder, if one runs; else
/// listens for later starts. With no data folder, or in the bench, every start runs.
pub fn claim(link: Option<&str>) -> Claim {
    if crate::bench::enabled() {
        return Claim::Run(None);
    }
    let Some(data) = data_folder() else {
        return Claim::Run(None);
    };
    claim_on(&data, link)
}

fn claim_on(data: &Path, link: Option<&str>) -> Claim {
    let name = hive_platform::pipe_name(data);
    let message = link.map_or_else(|| links::SHOW.to_owned(), |l| format!("open {l}"));
    if hive_platform::hand_over(&name, &message).is_ok() {
        return Claim::HandedOver;
    }
    let listen = || {
        let (tx, rx) = mpsc::channel();
        hive_platform::listen(&name, move |m| {
            let _ = tx.send(m);
        })
        .map(|()| rx)
    };
    match listen() {
        Ok(rx) => Claim::Run(Some(rx)),
        // Another start won the name between the two calls: it runs, and takes this one's word.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if hive_platform::hand_over(&name, &message).is_ok() {
                Claim::HandedOver
            } else {
                // The Hive that held the name ended before it could be told: this start is the
                // one that runs, so it listens, once more (7b.43). It ran unheard before, and a
                // later start then ran beside it on the same folder.
                Claim::Run(listen().ok())
            }
        }
        // A pipe that cannot be made leaves this Hive running alone, as before item 244.
        Err(_) => Claim::Run(None),
    }
}

/// The links followed and not yet taken by the UI, oldest first.
#[derive(Default)]
pub struct Waiting(Mutex<Vec<Followed>>);

impl Waiting {
    fn push(&self, followed: Followed) {
        let mut all = self.0.lock().unwrap_or_else(|p| p.into_inner());
        // A burst of clicks keeps the last few, not every one.
        if all.len() >= 8 {
            all.remove(0);
        }
        all.push(followed);
    }

    fn take(&self) -> Vec<Followed> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

/// Keeps this start's own link, and serves the messages of later starts on a thread of its own:
/// each brings the window forward, and a link is kept and the UI told.
pub fn serve(app: &AppHandle, first: Option<String>, later: Option<Receiver<String>>) {
    app.manage(Waiting::default());
    if let Some(link) = first
        && let Some(followed) = links::followed(&format!("open {link}"))
    {
        app.state::<Waiting>().push(followed);
    }
    let Some(later) = later else {
        return;
    };
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("hive-links".into())
        .spawn(move || {
            for message in later {
                if let Some(followed) = links::followed(&message) {
                    app.state::<Waiting>().push(followed);
                    let _ = app.emit(LINK_EVENT, ());
                }
                forward(&app);
            }
        });
}

/// The window brought forward, as a second start of Hive asks.
fn forward(app: &AppHandle) {
    if let Some(window) = app.get_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The links followed since the UI last asked, each placed in the project holding its session.
#[tauri::command]
pub async fn take_links(
    hive: tauri::State<'_, std::sync::Arc<crate::hive::Hive>>,
    waiting: tauri::State<'_, Waiting>,
) -> Result<Vec<Followed>, String> {
    let taken = waiting.take();
    hive.with_state(move |state| {
        taken
            .into_iter()
            .map(|f| match f {
                Followed::Link { link } => Followed::Link {
                    link: state.place_link(link),
                },
                refused => refused,
            })
            .collect()
    })
    .await
}

/// A `hive://` link clicked in the chat, read and placed as a followed one is.
#[tauri::command]
pub async fn read_link(
    hive: tauri::State<'_, std::sync::Arc<crate::hive::Hive>>,
    text: String,
) -> Result<Followed, String> {
    let followed = match links::parse(&text) {
        Ok(link) => Followed::Link { link },
        Err(why) => {
            return Ok(Followed::Refused {
                text: text.chars().take(200).collect(),
                why,
            });
        }
    };
    hive.with_state(move |state| match followed {
        Followed::Link { link } => Followed::Link {
            link: state.place_link(link),
        },
        refused => refused,
    })
    .await
}

/// Where the line `uuid` of open session `session` shows, its history read whole first.
#[tauri::command]
pub async fn locate_line(
    hive: tauri::State<'_, std::sync::Arc<crate::hive::Hive>>,
    session: String,
    uuid: String,
) -> Result<Option<links::LinePlace>, String> {
    hive.with_window(move |window| window.locate_line(&session, &uuid))
        .await?
}

/// Turns `hive://` links on or off (item 244): on writes the scheme's key for this program, off
/// takes it away, then the setting is kept. The user's own act on the Settings page (spec
/// amendment 2026-11-07); nothing else writes the key.
#[tauri::command]
pub async fn set_hive_links(
    hive: tauri::State<'_, std::sync::Arc<crate::hive::Hive>>,
    on: bool,
) -> Result<hive_core::settings::Settings, String> {
    if on {
        let exe =
            std::env::current_exe().map_err(|e| format!("cannot find Hive's program: {e}"))?;
        hive_platform::register_scheme(hive_platform::SCHEME_KEY, &exe)
            .map_err(|e| format!("Windows refused hive:// links: {e}"))?;
    } else {
        hive_platform::unregister_scheme(hive_platform::SCHEME_KEY)
            .map_err(|e| format!("Windows refused to take hive:// links away: {e}"))?;
    }
    hive.with_state(move |state| state.set_hive_links(on))
        .await?
}

/// Hive's own version, as this program was built: the Settings page's About.
#[tauri::command]
pub fn hive_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The program `hive://` links start, when they are registered: the Settings page says when it is
/// not this one (a build tried beside Hive, or Hive moved).
#[tauri::command]
pub fn hive_links_program() -> Option<String> {
    hive_platform::registered_program(hive_platform::SCHEME_KEY).map(|p| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second start on a data folder hands its link to the first; one on another folder runs.
    #[test]
    fn a_second_start_on_the_same_data_folder_hands_over_and_another_folder_runs() {
        if !hive_platform::hands_over() {
            return;
        }
        let dir = tempfile_like("claim");
        let Claim::Run(Some(first)) = claim_on(&dir, None) else {
            panic!("the first start runs and listens");
        };
        assert!(matches!(
            claim_on(&dir, Some("hive://session/abc")),
            Claim::HandedOver
        ));
        assert_eq!(
            first
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            "open hive://session/abc"
        );
        assert!(matches!(claim_on(&dir, None), Claim::HandedOver));
        assert_eq!(
            first
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            links::SHOW
        );
        let other = tempfile_like("claim-other");
        assert!(matches!(claim_on(&other, None), Claim::Run(Some(_))));
    }

    fn tempfile_like(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("hive-{tag}-{}", std::process::id()))
    }
}
