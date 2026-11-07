//! The only crate in Hive allowed to depend on the `windows` or `windows-sys` crates, and the only
//! one allowed to hold `cfg(windows)` code, bar one split in the shell: `src-tauri/src/preview.rs`
//! hands a preview page's WebView2 controller to `capture_preview` under one `cfg(windows)` and
//! one `cfg(not(windows))`. `cargo xtask gates` fails on either anywhere else.

mod capture;
mod fonts;
mod link;
mod memory;
mod processes;
mod recycle;
mod reveal;
mod shell;
mod tree;
mod window;

pub use capture::Captured;
#[cfg(windows)]
pub use capture::{Controller, capture_preview};
pub use fonts::installed_fonts;
pub use link::{MAX_LINK, check_link, open_link};
pub use memory::{ProcessMemory, TreeMemory, private_working_set};
pub use processes::{console_programs, processes_named, processes_started_by};
pub use recycle::recycle;
pub use reveal::{explorer_argument, reveal};
pub use shell::{
    ClearLine, SHELL_IDS, Shell, claude_on_path, default_shell, find_on_path, git_root, shells,
};
pub use tree::{ProcessTree, prepare};
pub use window::{BADGE_SIZE, HONEY, badge_pixels, pick_folder, send_to_bottom, set_badge};
