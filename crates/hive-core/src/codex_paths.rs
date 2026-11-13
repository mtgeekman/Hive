//! The only module that names Codex's data directory (the spec's pillar 1 amendment of 2026-11-11;
//! the `pillar-1-codex-paths` gate checks it). Hive reads Codex's rollouts and never writes any
//! file of Codex's: the CLI does every such write, and a session's settings go to `codex
//! app-server` as `-c` flags, never into its `config.toml`.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// The variable Codex reads its data directory from, when set.
const HOME_VAR: &str = "CODEX_HOME";

/// Codex's data directory: `CODEX_HOME` when set, as the CLI Hive starts reads it too (Hive passes
/// it through), else `%USERPROFILE%\.codex` on Windows and `$HOME/.codex` elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexRoot {
    dir: PathBuf,
}

impl CodexRoot {
    /// The current user's.
    pub fn for_current_user() -> Option<Self> {
        match std::env::var_os(HOME_VAR).filter(|v| !v.is_empty()) {
            Some(dir) => Some(Self::at(dir)),
            None => std::env::home_dir().map(|home| Self::at(home.join(".codex"))),
        }
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where the CLI keeps each thread's rollout: `sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`.
    pub fn sessions(&self) -> PathBuf {
        self.dir.join("sessions")
    }

    /// Whether `path` is inside the data directory: no act of Hive's may write there. Through
    /// [`crate::layout::inside`], so another spelling of a place inside it (case, `..`, a short
    /// name, a link) is inside it too (7b.27 review finding 9).
    pub fn holds(&self, path: &Path) -> bool {
        crate::layout::inside(path, &self.dir)
    }
}

/// The rollout files under `sessions`, as the CLI names them (`rollout-*.jsonl`, and
/// `rollout-*.jsonl.zst` for one Codex has compressed, 7b.28), in no order.
/// A folder that cannot be read is passed over, and said in `problems`.
pub fn rollout_files(sessions: &Path, problems: &mut Vec<String>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![sessions.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound && folder == sessions => return found,
            Err(e) => {
                problems.push(format!("{}: {e}", folder.display()));
                continue;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => folders.push(path),
                Ok(t) if t.is_file() => {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    if name.starts_with("rollout-")
                        && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
                    {
                        found.push(path);
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// Whether a rollout of thread `id` is under `root`'s sessions folder, plain or compressed: a
/// new thread's file appears with its first turn, and the index then lists it (7b.28).
pub fn holds_thread(root: &CodexRoot, id: &str) -> bool {
    let plain = format!("-{id}.jsonl");
    let packed = format!("-{id}.jsonl.zst");
    rollout_files(&root.sessions(), &mut Vec::new())
        .iter()
        .filter_map(|p| p.file_name()?.to_str())
        .any(|name| name.ends_with(&plain) || name.ends_with(&packed))
}

/// Opens a file of Codex's to read: never to write.
pub fn open(path: &Path) -> io::Result<File> {
    File::open(path)
}

/// Codex's own list of thread names (`session_index.jsonl`, one `{id, thread_name}` a line).
pub fn session_index(root: &CodexRoot) -> PathBuf {
    root.dir.join("session_index.jsonl")
}

/// Codex's own list of the models it offers (`models_cache.json`, 7b.31): read only, and only its
/// models (`engine::codex_models`); its `identity` is never read.
pub fn models_cache(root: &CodexRoot) -> PathBuf {
    root.dir.join("models_cache.json")
}

/// Whether Codex compressed this rollout (`.jsonl.zst`).
pub fn compressed(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "zst")
}

/// A rollout's lines in order, plain or compressed, each handed to `each` (without its newline)
/// until it answers `false` or `limit` bytes are read: an index read stops at what it needs
/// (7b.28 review finding 9). The bytes read.
pub fn read_rollout_lines(
    path: &Path,
    limit: usize,
    mut each: impl FnMut(&[u8]) -> bool,
) -> io::Result<usize> {
    let file = open(path)?;
    let mut reader: Box<dyn io::BufRead> = if compressed(path) {
        let decoder = ruzstd::decoding::StreamingDecoder::new(io::BufReader::new(file))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        Box::new(io::BufReader::new(decoder))
    } else {
        Box::new(io::BufReader::new(file))
    };
    let mut read = 0;
    let mut line = Vec::new();
    while read < limit {
        line.clear();
        let mut rest = io::Read::take(&mut reader, (limit - read) as u64);
        let n = io::BufRead::read_until(&mut rest, b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        read += n;
        let text = line.strip_suffix(b"\n").unwrap_or(&line);
        let text = text.strip_suffix(b"\r").unwrap_or(text);
        if !each(text) {
            break;
        }
    }
    Ok(read)
}

/// A rollout's text as bytes: the file itself, or a compressed one unpacked (7b.28). At most
/// `limit` bytes are returned, so a head read stops early; `None` reads it all.
pub fn read_rollout(path: &Path, limit: Option<usize>) -> io::Result<Vec<u8>> {
    let file = open(path)?;
    let cap = limit.map_or(u64::MAX, |l| l as u64);
    let mut out = Vec::new();
    if compressed(path) {
        let decoder = ruzstd::decoding::StreamingDecoder::new(io::BufReader::new(file))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        io::Read::read_to_end(&mut io::Read::take(decoder, cap), &mut out)?;
    } else {
        io::Read::read_to_end(&mut io::Read::take(file, cap), &mut out)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sessions_folder_is_under_the_data_directory() {
        let root = CodexRoot::at("C:/Users/me/.codex");
        assert_eq!(root.sessions(), Path::new("C:/Users/me/.codex/sessions"));
        assert!(root.holds(Path::new("C:/Users/me/.codex/config.toml")));
        assert!(!root.holds(Path::new("C:/Users/me/project")));
    }

    /// Review finding 9: another spelling of a place inside the data directory is inside it.
    #[test]
    fn another_spelling_of_the_data_directory_is_held_too() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join(".codex");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(tmp.path().join("proj")).unwrap();
        let root = CodexRoot::at(&data);
        let by_dots = tmp
            .path()
            .join("proj")
            .join("..")
            .join(".codex")
            .join("auth.json");
        assert!(root.holds(&by_dots), "{}", by_dots.display());
        let upper = PathBuf::from(data.to_string_lossy().to_uppercase()).join("config.toml");
        assert!(root.holds(&upper), "layout::inside folds case");
        assert!(!root.holds(&tmp.path().join("proj").join("x")));
    }

    #[test]
    fn rollouts_are_found_in_their_dated_folders_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let day = tmp.path().join("2026").join("11").join("11");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("rollout-2026-11-11T18-22-24-abc.jsonl"), "").unwrap();
        std::fs::write(day.join("notes.txt"), "").unwrap();
        std::fs::write(day.join("rollout-old.json"), "").unwrap();
        std::fs::write(day.join("rollout-2026-02-19T12-23-38-def.jsonl.zst"), "").unwrap();
        let mut problems = Vec::new();
        let found = rollout_files(tmp.path(), &mut problems);
        assert_eq!(
            found.len(),
            2,
            "a plain one and a compressed one: {found:?}"
        );
        assert!(problems.is_empty());
        assert!(rollout_files(&tmp.path().join("missing"), &mut problems).is_empty());
        assert!(
            problems.is_empty(),
            "no sessions folder yet is not a problem"
        );
    }

    const TEXT: &[u8] = b"{\"a\":1}\n{\"b\":2}\n";
    const FIRST: &[u8] = b"{\"a\":1}\n";

    /// [`TEXT`] as a zstd frame, made by Python's `compression.zstd` (level 3).
    const FRAME: &[u8] = &[
        0x28, 0xb5, 0x2f, 0xfd, 0x20, 0x10, 0x81, 0x00, 0x00, 0x7b, 0x22, 0x61, 0x22, 0x3a, 0x31,
        0x7d, 0x0a, 0x7b, 0x22, 0x62, 0x22, 0x3a, 0x32, 0x7d, 0x0a,
    ];

    #[test]
    fn a_compressed_rollout_reads_unpacked_and_a_limit_stops_it() {
        let tmp = tempfile::tempdir().unwrap();
        let zst = tmp.path().join("rollout-x.jsonl.zst");
        std::fs::write(&zst, FRAME).unwrap();
        assert_eq!(read_rollout(&zst, None).unwrap(), TEXT);
        assert_eq!(read_rollout(&zst, Some(8)).unwrap(), FIRST);
        let plain = tmp.path().join("rollout-x.jsonl");
        std::fs::write(&plain, TEXT).unwrap();
        assert_eq!(read_rollout(&plain, Some(8)).unwrap(), FIRST);
        std::fs::write(&zst, b"not zstd").unwrap();
        assert_eq!(
            read_rollout(&zst, None).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
