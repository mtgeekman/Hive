//! Facts about the CLI's on-disk layout, shared by the synthetic generator and the recorder.

/// The CLI's project folder name for a working directory: every non-alphanumeric character
/// becomes `-`. The mapping is lossy (Phase 0 survey), so nothing should map back.
pub fn folder_name(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_follow_the_cli_mapping() {
        assert_eq!(folder_name("E:\\Development\\Hive"), "E--Development-Hive");
        assert_eq!(
            folder_name("E:\\Development\\Hive-sandbox"),
            "E--Development-Hive-sandbox"
        );
        assert_eq!(
            folder_name("C:\\Users\\USER\\src\\iris.08"),
            "C--Users-USER-src-iris-08"
        );
        assert_eq!(
            folder_name("E:\\Development\\beacon app 01"),
            "E--Development-beacon-app-01"
        );
    }
}
