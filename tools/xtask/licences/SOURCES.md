# Licence files supplied by hand

Packages whose published crate carries no licence file. `cargo xtask notices` uses the file here
named `<package>@<version>.txt` when the package has none of its own, and the `licence-notices`
gate fails when a file here names a version no longer locked, so an upgrade fetches the new
version's file. Each was taken from the project's own repository on 2026-11-03 (Phase 7b.19,
item 177); Hive's code fetches nothing.

| File | Taken from |
| --- | --- |
| `alloc-stdlib@0.3.0.txt` | https://github.com/dropbox/rust-alloc-no-stdlib/blob/0.3.0/LICENSE (the same text as `alloc-no-stdlib` ships) |
| `selectors@0.41.0.txt` | https://www.mozilla.org/media/MPL/2.0/index.txt, the MPL-2.0 the crate declares; the crate's source is at https://github.com/servo/stylo, whose files carry their own notices |
| `ts-rs@12.0.1.txt`, `ts-rs-macros@12.0.1.txt` | https://github.com/Aleph-Alpha/ts-rs/blob/v12.0.0/LICENSE (12.0.1 has no tag; the file is unchanged on `main`) |
| `webview2-com@0.39.1.txt`, `webview2-com-macros@0.8.1.txt`, `webview2-com-sys@0.39.1.txt` | https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE (the repository has no tags; the file is unchanged since 2021) |
