//! The usage display's preferences have their own file beside `config.json`, with the same care:
//! written whole, each damaged value recovered alone, a newer file set aside, one way to save.

use std::fs;
use std::path::Path;

use solmarin_desktop::config::{ConfigError, ConfigFile, ConfigNotice, ConfigStore, Intensity};
use solmarin_protocol::bobber::displays::{ClockFace, Display, DisplaySettings, Hold, UsageFace};

const FILE: &str = "usage-display.json";

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn json(dir: &Path, name: &str) -> serde_json::Value {
    serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap()
}

/// Every value differs from its default.
fn preferences() -> DisplaySettings {
    DisplaySettings {
        order: [
            Display::Music,
            Display::Usage,
            Display::Clock,
            Display::Agents,
            Display::Focus,
            Display::Load,
        ],
        enabled: [true, true, false, true, true, false],
        usage_face: UsageFace::Rings,
        clock_face: ClockFace::Hands,
        hold: Hold::Lock,
        by_itself: false,
        welcome: false,
        clock_format: solmarin_protocol::bobber::displays::ClockFormat::TwentyFourHour,
        brightness: 2,
        volume: 30,
    }
}

/// What an earlier test build wrote: version 3 plus its display section, at version 4.
fn test_build_file(section: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec_pretty(&serde_json::json!({
        "version": 4,
        "asa": {"reactions": false, "intensity": "low"},
        "customProfiles": [
            {"id": "custom-1", "name": "Notes", "apps": ["notepad.exe"], "bindings": {}}
        ],
        "onboarding": {"completed": true},
        "bobber": section,
    }))
    .unwrap()
}

#[test]
fn preferences_live_in_their_own_file_and_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ConfigStore::open(dir.path());
    assert_eq!(store.usage_display(), DisplaySettings::DEFAULT);
    assert!(names(dir.path()).is_empty(), "opening writes nothing");

    store.save_usage_display(preferences()).unwrap();
    assert_eq!(names(dir.path()), [FILE]);
    assert_eq!(json(dir.path(), FILE)["version"], 1);
    assert_eq!(store.usage_display(), preferences());
    assert_eq!(store.resolved().usage_display, preferences());
    assert_eq!(store.revision(), 1);

    // Saving the shared settings touches neither the other file nor the preferences in use.
    let bytes = fs::read(dir.path().join(FILE)).unwrap();
    let next = store.edited(|file| file.asa.intensity = Intensity::High);
    store.save(next).unwrap();
    assert_eq!(fs::read(dir.path().join(FILE)).unwrap(), bytes);
    assert_eq!(store.resolved().usage_display, preferences());
    assert!(!fs::read_to_string(dir.path().join("config.json"))
        .unwrap()
        .contains("bobber"));

    let reopened = ConfigStore::open(dir.path());
    assert_eq!(reopened.usage_display(), preferences());
    assert_eq!(reopened.resolved().usage_display, preferences());
    assert_eq!(reopened.notice(), None);
    assert!(!reopened.usage_display_recovered());
}

#[test]
fn an_invalid_or_failed_save_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ConfigStore::open(dir.path());
    store.save_usage_display(preferences()).unwrap();
    let bytes = fs::read(dir.path().join(FILE)).unwrap();

    let invalid = DisplaySettings {
        brightness: 0,
        ..preferences()
    };
    assert!(matches!(
        store.save_usage_display(invalid),
        Err(ConfigError::Invalid(_))
    ));
    // The new bytes go to a temporary file first; here that file cannot be made.
    fs::create_dir(dir.path().join("usage-display.json.tmp")).unwrap();
    assert_eq!(
        store.save_usage_display(DisplaySettings::DEFAULT),
        Err(ConfigError::Io)
    );
    assert_eq!(fs::read(dir.path().join(FILE)).unwrap(), bytes);
    assert_eq!(store.usage_display(), preferences());
    assert_eq!(store.revision(), 1);
}

#[test]
fn each_damaged_preference_recovers_alone() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(FILE),
        serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "order": ["clock", "clock", "bad", "focus"],
            "enabled": [false, false, false, false, false, false],
            "clockFace": "hands", "usageFace": "bad", "hold": "microphone",
            "byItself": false, "brightness": 0, "volume": 0
        }))
        .unwrap(),
    )
    .unwrap();
    let store = ConfigStore::open(dir.path());
    let read = store.usage_display();
    assert_eq!(read.clock_face, ClockFace::Hands);
    assert_eq!(read.usage_face, UsageFace::LivingSeaB);
    assert_eq!(read.hold, Hold::Microphone);
    assert!(!read.by_itself);
    assert!(read.welcome, "a missing value takes its default");
    assert_eq!(read.order[..2], [Display::Clock, Display::Focus]);
    assert!(read.shows(Display::Clock), "something stays on");
    assert_eq!((read.brightness, read.volume), (5, 0));
    assert!(read.valid());
    assert!(!store.usage_display_recovered(), "nothing was set aside");
}

#[test]
fn a_newer_or_unreadable_file_is_set_aside_and_never_overwritten() {
    for (original, tag) in [
        (
            br#"{"version":2,"volume":10,"later":true}"#.as_slice(),
            "v2-",
        ),
        (b"damaged".as_slice(), "corrupt-"),
        (br#"{"volume":10}"#.as_slice(), "corrupt-"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), original).unwrap();
        let mut store = ConfigStore::open(dir.path());
        assert_eq!(store.usage_display(), DisplaySettings::DEFAULT);
        assert!(store.usage_display_recovered());
        assert_eq!(
            store.notice(),
            None,
            "the controls were not reset, so their page does not say so"
        );
        let kept = names(dir.path());
        assert!(
            kept.len() == 1 && kept[0].starts_with(&format!("usage-display.{tag}")),
            "{kept:?}"
        );
        assert_eq!(fs::read(dir.path().join(&kept[0])).unwrap(), original);

        store.save_usage_display(preferences()).unwrap();
        assert_eq!(fs::read(dir.path().join(&kept[0])).unwrap(), original);
    }
}

#[test]
fn a_test_build_file_moves_its_display_section_and_returns_to_version_3() {
    let dir = tempfile::tempdir().unwrap();
    let original = test_build_file(serde_json::to_value(preferences()).unwrap());
    fs::write(dir.path().join("config.json"), &original).unwrap();

    let store = ConfigStore::open(dir.path());
    assert_eq!(store.usage_display(), preferences());
    assert_eq!(store.resolved().usage_display, preferences());
    assert_eq!(store.file().custom_profiles[0].apps, ["notepad.exe"]);
    assert_eq!(store.file().asa.intensity, Intensity::Low);
    assert!(store.file().onboarding.completed);
    assert_eq!(store.notice(), Some(ConfigNotice::Migrated));
    let shared = json(dir.path(), "config.json");
    assert_eq!(shared["version"], 3);
    assert!(shared.get("bobber").is_none(), "{shared}");
    assert_eq!(
        fs::read(dir.path().join("config.v4.bak")).unwrap(),
        original
    );

    let reopened = ConfigStore::open(dir.path());
    assert_eq!(reopened.usage_display(), preferences());
    assert_eq!(reopened.file(), store.file());
    assert_eq!(reopened.notice(), None);
}

#[test]
fn a_damaged_value_in_a_test_build_file_costs_only_that_value() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("config.json"),
        test_build_file(serde_json::json!({"volume": 30, "brightness": 99})),
    )
    .unwrap();
    let store = ConfigStore::open(dir.path());
    assert_eq!(store.usage_display().volume, 30);
    assert_eq!(store.usage_display().brightness, 5);
    assert_eq!(store.file().custom_profiles.len(), 1);
}

#[test]
fn a_test_build_file_does_not_replace_preferences_already_in_their_own_file() {
    let dir = tempfile::tempdir().unwrap();
    ConfigStore::open(dir.path())
        .save_usage_display(preferences())
        .unwrap();
    // The test build knows no other file, so after going back to it, it writes its defaults.
    let original = test_build_file(serde_json::to_value(DisplaySettings::DEFAULT).unwrap());
    fs::write(dir.path().join("config.json"), &original).unwrap();
    let store = ConfigStore::open(dir.path());
    assert_eq!(store.usage_display(), preferences());
    assert_eq!(json(dir.path(), "config.json")["version"], 3);
    assert_eq!(
        fs::read(dir.path().join("config.v4.bak")).unwrap(),
        original
    );
}

#[test]
fn the_shared_file_keeps_the_display_section_until_the_new_file_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let original = test_build_file(serde_json::to_value(preferences()).unwrap());
    fs::write(dir.path().join("config.json"), &original).unwrap();
    let blocked = dir.path().join("usage-display.json.tmp");
    fs::create_dir(&blocked).unwrap();

    let mut store = ConfigStore::open(dir.path());
    assert_eq!(store.usage_display(), preferences());
    assert_eq!(fs::read(dir.path().join("config.json")).unwrap(), original);
    // A save of anything else would drop the section, so it is refused too.
    let next = store.edited(|file| file.asa.reactions = true);
    assert_eq!(store.save(next.clone()), Err(ConfigError::Io));
    assert_eq!(fs::read(dir.path().join("config.json")).unwrap(), original);

    fs::remove_dir(&blocked).unwrap();
    store.save(next).unwrap();
    let reopened = ConfigStore::open(dir.path());
    assert_eq!(reopened.usage_display(), preferences());
    assert!(reopened.file().asa.reactions);
}

#[test]
fn a_version_4_file_that_is_not_the_test_builds_is_left_for_the_newer_app() {
    for original in [
        br#"{"version":4}"#.as_slice(),
        br#"{"version":4,"somethingNew":true,"bobber":{}}"#.as_slice(),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config.json"), original).unwrap();
        let store = ConfigStore::open(dir.path());
        assert_eq!(store.notice(), Some(ConfigNotice::RecoveredNewerVersion));
        assert_eq!(store.file(), &ConfigFile::default());
        let kept = names(dir.path());
        assert!(
            kept.len() == 1 && kept[0].starts_with("config.v4-"),
            "{kept:?}"
        );
        assert_eq!(fs::read(dir.path().join(&kept[0])).unwrap(), original);
    }
}

#[test]
fn resetting_controls_preserves_the_usage_display_and_its_next_save() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ConfigStore::open(dir.path());
    let next = store.edited(|file| file.asa.intensity = Intensity::High);
    store.save(next).unwrap();
    store.save_usage_display(preferences()).unwrap();
    let path = dir.path().join("usage-display.json");
    let original = fs::read(&path).unwrap();

    store.reset().unwrap();
    assert_eq!(store.usage_display(), preferences());
    assert_eq!(store.resolved().usage_display, preferences());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!dir.path().join("usage-display.before-reset.json").exists());
    let mut reopened = ConfigStore::open(dir.path());
    assert_eq!(reopened.usage_display(), preferences());
    assert_eq!(reopened.file().asa.intensity, Intensity::Normal);
    let mut changed = reopened.usage_display();
    changed.volume = 45;
    reopened.save_usage_display(changed).unwrap();
    assert_eq!(ConfigStore::open(dir.path()).usage_display(), changed);
    assert_eq!(
        json(dir.path(), "config.before-reset.json")["asa"]["intensity"],
        "high"
    );
}
