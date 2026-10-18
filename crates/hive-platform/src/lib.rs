//! The only crate in Hive allowed to hold `cfg(windows)` code or depend on the `windows` or
//! `windows-sys` crates; `cargo xtask gates` fails on either anywhere else.

mod tree;

pub use tree::{ProcessTree, prepare};
