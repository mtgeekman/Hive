//! Phase 7b.3 review findings in core: a newer Hive's settings file set aside when its fields did
//! not read (RV1).

use std::fs;

use hive_core::settings::SettingsStore;

/// RV1: the layout reads a newer Hive's file as far as it can and never sets it aside; the
/// settings set it aside when a field had a shape this Hive does not know.
#[test]
fn rv1_a_newer_hives_settings_are_never_set_aside_whatever_their_shape() {
    let dir = tempfile::tempdir().unwrap();
    let newer = r#"{"version": 99, "timelineZoom": {"px": 25}, "planUsage": [1, 2]}"#;
    fs::write(dir.path().join("settings.json"), newer).unwrap();
    let (mut store, notice) = SettingsStore::load(dir.path());
    assert!(notice.unwrap().contains("newer Hive"));
    let names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["settings.json"], "nothing moved aside");
    assert_eq!(store.settings().timeline_zoom, None);
    assert!(store.change(|s| s.timeline_zoom = Some(50)).is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("settings.json")).unwrap(),
        newer
    );
}
