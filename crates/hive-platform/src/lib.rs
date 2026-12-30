//! The only crate in Hive allowed to depend on the `windows` or `windows-sys` crates, and the only
//! one allowed to hold `cfg(windows)` code, bar one split in the shell: `src-tauri/src/preview.rs`
//! hands a preview page's WebView2 controller to `capture_preview` or `devtools_call` (7b.37)
//! under one `cfg(windows)` and one `cfg(not(windows))`. `cargo xtask gates` fails on either anywhere else.

mod ask;
mod bridge;
mod capture;
mod credentials;
mod devtools;
mod drive;
mod fonts;
mod held;
mod instance;
mod link;
mod memory;
mod os;
mod processes;
mod recycle;
mod reveal;
mod scheme;
mod shell;
mod tree;
mod window;

pub use ask::{Question, ask};
pub use bridge::{Connection, bridge_pipe_name, relay, serve};
pub use capture::Captured;
#[cfg(windows)]
pub use capture::{Controller, capture_preview};
pub use credentials::{TARGET_PREFIX, read_key, remove_key, save_key};
pub use devtools::Called;
#[cfg(windows)]
pub use devtools::devtools_call;
pub use drive::is_network_drive;
pub use fonts::installed_fonts;
pub use held::held_open;
pub use instance::{MESSAGE_MAX, hand_over, hands_over, listen, pipe_name};
pub use link::{MAX_LINK, check_link, open_link};
pub use memory::{ProcessMemory, TreeMemory, private_working_set};
pub use os::windows_build;
pub use processes::{console_programs, processes_named, processes_started_by, wait_for_exit};
pub use recycle::recycle;
pub use reveal::{explorer_argument, reveal};
pub use scheme::{
    SCHEME_KEY, open_command, register_scheme, registered_program, unregister_scheme,
};
pub use shell::{
    ClearLine, SHELL_IDS, Shell, claude_on_path, default_shell, find_on_path, git_root, shells,
};
pub use tree::{ProcessTree, no_window, prepare};
pub use window::{BADGE_SIZE, HONEY, badge_pixels, pick_folder, send_to_bottom, set_badge};
