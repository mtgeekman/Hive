//! Hive's headless core: the session index, transcript reader and parser, render model,
//! transcript cache, layout store and the honeycomb's placement rules, Hive's own settings
//! ([`settings`]), the user's notes on each project ([`notes`]), live-elsewhere detection, the files a side job leaves ([`side_job`]), the
//! Hive view's model ([`overview`]),
//! the Focus view's ([`focus`]) and the window state the shell holds ([`state`]), the session
//! engine that runs Hive's own `claude` processes ([`engine`], with the warm pool's policy), the
//! preview pane's tools for those processes ([`preview_tools`]) and the tabs they and the user's
//! strip share ([`preview_tabs`]), the project's notes as tools for
//! them ([`project_tools`], which speaks through [`host_server`] as the preview's tools do) and the
//! projects' terminals ([`terminal`]).
//!
//! No Tauri dependency, and nothing here assumes Windows; Windows-only code belongs in
//! `hive-platform`. Only the [`claude_paths`] module names the Claude data directory, and
//! every file under it is opened through `claude_paths::open`, which is read-only.

pub mod agent_runs;
pub mod agent_tools;
pub mod agents;
pub mod agy;
pub mod agy_sessions;
pub mod agy_usage;
pub mod antigravity_paths;
pub mod cache;
pub mod chat;
pub mod claude_md;
pub mod claude_paths;
pub mod codex_paths;
pub mod elicit;
pub mod engine;
pub mod focus;
pub mod git;
pub mod grid;
pub mod home;
pub mod host_server;
pub mod inbox;
pub mod index;
pub mod layout;
pub mod links;
pub mod live;
pub mod local;
pub mod model_catalog;
pub mod notes;
pub mod overview;
pub mod page_health;
pub mod path_programs;
pub mod preview_tabs;
pub mod preview_tools;
pub mod project_files;
pub mod project_tools;
pub mod render;
pub mod sent_files;
pub mod settings;
pub mod side_job;
pub mod skill_fork;
pub mod skills;
pub mod spend;
pub mod spend_period;
pub mod state;
pub mod tasks;
pub mod terminal;
pub mod tool_catalog;
pub mod transcript;
pub mod typescript;
pub mod usage_limits;
mod versioned;
pub mod wind_down;
