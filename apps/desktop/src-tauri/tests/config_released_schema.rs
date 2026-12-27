//! The released app and this build share one `config.json`. What this build writes there must stay
//! readable by the released app, or going back to it replaces the person's settings with defaults.

use std::fs;
use std::path::Path;

use kivori_desktop::config::{
    ActionSpec, ConfigStore, DisplaySettings, Intensity, MacroSpec, ProfileId, SecondaryView,
    SlotSpec, StepSpec, View,
};

/// `config/schema.rs` exactly as released in app 0.3.1: the reader people go back to.
#[path = "fixtures/released_config_schema.rs"]
#[allow(dead_code, clippy::all, clippy::pedantic)]
mod released;

fn released_reads(dir: &Path) -> released::ConfigFile {
    let text = fs::read_to_string(dir.join("config.json")).unwrap();
    let file: released::ConfigFile = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("the released app cannot read this file: {error}\n{text}"));
    file.validate()
        .unwrap_or_else(|error| panic!("the released app refuses this file: {error}\n{text}"));
    file
}

fn save_personal_settings(store: &mut ConfigStore) {
    store.add_custom_profile("notepad.exe", "Notes").unwrap();
    store
        .save_macro(MacroSpec {
            id: "macro-1".into(),
            name: "Pause".into(),
            steps: vec![StepSpec::Action {
                action: ActionSpec::PlayPause,
            }],
        })
        .unwrap();
    let next = store.edited(|file| {
        file.profiles.entry(ProfileId::General).or_default().press = Some(SlotSpec {
            action: Some(ActionSpec::Macro {
                id: "macro-1".into(),
            }),
            label: Some("Mine".into()),
        });
        file.display = DisplaySettings {
            default_view: View::Clock,
            secondary_view: SecondaryView::Cycle,
            brightness: 2,
        };
        file.buddy.intensity = Intensity::High;
        file.onboarding.completed = true;
        file.updates.auto_check = false;
    });
    store.save(next).unwrap();
}

#[test]
fn what_this_build_saves_is_read_by_the_released_app() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ConfigStore::open(dir.path());
    save_personal_settings(&mut store);
    let read = released_reads(dir.path());
    assert_eq!(read.custom_profiles.len(), 1);
    assert_eq!(read.macros.len(), 1);
    assert_eq!(read.display.brightness, 2);
    assert!(read.onboarding.completed && !read.updates.auto_check);

    store.reset().unwrap();
    assert!(released_reads(dir.path()).custom_profiles.is_empty());
}

#[test]
fn a_migrated_file_is_read_by_the_released_app() {
    for original in [
        r#"{"version":1,"onboarding":{"completed":true}}"#,
        r#"{"version":3,"buddy":{"reactions":false,"intensity":"low"}}"#,
        // An earlier test build of the display link wrote its preferences into the shared file.
        r#"{"version":4,"buddy":{"reactions":false,"intensity":"low"},"buoy":{"volume":30}}"#,
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config.json"), original).unwrap();
        let store = ConfigStore::open(dir.path());
        let read = released_reads(dir.path());
        assert_eq!(
            read.buddy.reactions,
            store.file().buddy.reactions,
            "{original}"
        );
    }
}
