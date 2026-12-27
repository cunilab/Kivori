//! Schema migrations. Each step upgrades the raw JSON by one version, so an old file is read by
//! the code of its own era and only then by the current serde types.

use serde_json::Value;

use super::schema::{ConfigFile, CONFIG_VERSION};

/// Why a file could not be turned into a [`ConfigFile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    /// Not JSON, no usable version, a failed migration, or not valid for the current schema.
    Corrupt,
    /// Written by a newer build (a downgrade). Carries that build's version.
    Newer(u32),
}

/// One step: version `i + 1` to version `i + 2`.
type Migration = fn(Value) -> Result<Value, LoadError>;

fn v1_to_v2(mut raw: Value) -> Result<Value, LoadError> {
    raw.as_object_mut()
        .ok_or(LoadError::Corrupt)?
        .insert("version".into(), Value::from(2));
    Ok(raw)
}

fn v2_to_v3(mut raw: Value) -> Result<Value, LoadError> {
    raw.as_object_mut()
        .ok_or(LoadError::Corrupt)?
        .insert("version".into(), Value::from(3));
    Ok(raw)
}

fn v3_to_v4(mut raw: Value) -> Result<Value, LoadError> {
    raw.as_object_mut()
        .ok_or(LoadError::Corrupt)?
        .insert("version".into(), Value::from(4));
    Ok(raw)
}

const MIGRATIONS: &[Migration] = &[v1_to_v2, v2_to_v3, v3_to_v4];

/// Upgrades `raw` to the current version. Returns the config and, when a migration ran, the version
/// it started from.
///
/// # Errors
/// [`LoadError::Newer`] for a version above [`CONFIG_VERSION`]; [`LoadError::Corrupt`] otherwise.
pub fn migrate(raw: Value) -> Result<(ConfigFile, Option<u32>), LoadError> {
    migrate_with(raw, MIGRATIONS, CONFIG_VERSION)
}

/// [`migrate`] against an explicit chain and target version, so tests can inject steps.
pub(crate) fn migrate_with(
    mut raw: Value,
    migrations: &[Migration],
    current: u32,
) -> Result<(ConfigFile, Option<u32>), LoadError> {
    let version = raw
        .get("version")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v >= 1)
        .ok_or(LoadError::Corrupt)?;
    if version > current {
        return Err(LoadError::Newer(version));
    }
    for step in &migrations[(version - 1) as usize..(current - 1) as usize] {
        raw = step(raw)?;
    }
    // A development build once stored an `led` section; the strict schema would call it corrupt.
    if let Some(fields) = raw.as_object_mut() {
        fields.remove("led");
    }
    let mut file: ConfigFile = serde_json::from_value(raw).map_err(|_| LoadError::Corrupt)?;
    // A pre-v3 `heldRotate` was an unused shortcut pair. A v3 file stores the real binding.
    if version < 3 {
        file.drop_legacy();
    } else {
        file.drop_empty();
    }
    if file.version != current || file.display.validate().is_err() {
        return Err(LoadError::Corrupt);
    }
    Ok((file, (version < current).then_some(version)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::config::ProfileId;

    #[test]
    fn bad_buoy_fields_recover_individually() {
        use kivori_protocol::buoy::displays::{ClockFace, Display, Hold, UsageFace};
        let (file, _) = migrate(json!({
            "version": CONFIG_VERSION,
            "onboarding": {"completed": true},
            "buoy": {
                "order": ["clock", "clock", "bad", "focus"],
                "enabled": [false, false, false, false, false, false],
                "clockFace": "hands", "usageFace": "bad", "hold": "microphone",
                "byItself": false, "brightness": 0, "volume": 0
            }
        }))
        .unwrap();
        assert!(file.onboarding.completed);
        assert_eq!(file.buoy.clock_face, ClockFace::Hands);
        assert_eq!(file.buoy.usage_face, UsageFace::LivingSeaB);
        assert_eq!(file.buoy.hold, Hold::Microphone);
        assert!(!file.buoy.by_itself);
        assert_eq!(file.buoy.order[..2], [Display::Clock, Display::Focus]);
        assert!(file.buoy.shows(Display::Clock));
        assert_eq!(file.buoy.brightness, 5);
        assert_eq!(file.buoy.volume, 0);
        assert!(file.buoy.valid());
    }

    #[test]
    fn old_files_migrate_and_current_files_load_untouched() {
        let (old, from) = migrate(json!({ "version": 1 })).unwrap();
        assert_eq!(old, ConfigFile::default());
        assert_eq!(from, Some(1));
        let (migrated, from) = migrate(json!({ "version": 2 })).unwrap();
        assert_eq!(migrated, ConfigFile::default());
        assert_eq!(from, Some(2));
        let (file, from) = migrate(json!({ "version": 3 })).unwrap();
        assert_eq!(file, ConfigFile::default());
        assert_eq!(from, Some(3));
        let (file, from) = migrate(json!({ "version": 4 })).unwrap();
        assert_eq!(file, ConfigFile::default());
        assert_eq!(from, None);
    }

    #[test]
    fn a_version_2_file_without_overrides_keeps_mic_mute_and_view_switch() {
        let (file, from) = migrate(json!({
            "version": 2,
            "customProfiles": [{
                "id": "custom-1",
                "name": "Design",
                "apps": ["figma.exe"],
                "bindings": {
                    "press": { "action": { "kind": "playPause" } },
                    "buttons": [
                        { "press": { "action": { "kind": "previousTrack" } } },
                        { "press": { "action": { "kind": "playPause" } } },
                        { "press": { "action": { "kind": "nextTrack" } } }
                    ]
                }
            }]
        }))
        .unwrap();
        assert_eq!(from, Some(2));
        let resolved =
            crate::config::resolve::resolve(crate::desk::profile::builtins_for(false), &file)
                .unwrap();
        let general = &resolved.profiles[0];
        assert_eq!(
            general.bindings.buttons[1].hold.action,
            Some(crate::desk::Action::ToggleMicMute)
        );
        assert_eq!(
            general.bindings.double_press.action,
            Some(crate::desk::Action::SwitchView)
        );
        let custom = resolved.profiles.last().unwrap();
        assert_eq!(
            custom.bindings.press.action,
            Some(crate::desk::Action::PlayPause)
        );
        assert_eq!(
            custom.bindings.buttons[1].hold.action,
            Some(crate::desk::Action::ToggleMicMute),
            "a stored profile with no middle-hold override keeps mic mute"
        );
        assert_eq!(
            custom.bindings.double_press.action,
            Some(crate::desk::Action::SwitchView)
        );
    }

    #[test]
    fn a_stored_held_rotate_pair_is_dropped_on_load_and_leaves_no_empty_entry() {
        let (file, _) = migrate(json!({
            "version": 2,
            "profiles": {
                "general": { "heldRotate": { "kind": "systemVolume" } },
                "code": { "heldRotate": { "kind": "systemVolume" }, "inPinCycle": false },
            },
        }))
        .unwrap();
        assert!(
            !file.profiles.contains_key(&ProfileId::General),
            "an override that held only heldRotate is gone"
        );
        let code = &file.profiles[&ProfileId::Code];
        assert!(code.held_rotate.is_none());
        assert_eq!(code.in_pin_cycle, Some(false), "the rest is kept");
        let text = serde_json::to_string(&file).unwrap();
        assert!(
            !text.contains("{}") && !text.contains("heldRotate"),
            "{text}"
        );
    }

    #[test]
    fn a_version_3_held_rotate_is_a_binding_and_an_absent_one_is_the_picker() {
        let (kept, from) = migrate(json!({
            "version": 3,
            "profiles": {
                "general": { "heldRotate": { "kind": "systemVolume" } },
            },
        }))
        .unwrap();
        assert_eq!(from, Some(3));
        assert_eq!(
            kept.profiles[&ProfileId::General].held_rotate,
            Some(crate::config::RotateSpec::SystemVolume)
        );
        let (fresh, _) = migrate(json!({ "version": 3 })).unwrap();
        let resolved =
            crate::config::resolve::resolve(crate::desk::profile::builtins_for(false), &fresh)
                .unwrap();
        assert!(resolved
            .profiles
            .iter()
            .all(|p| p.held_rotate == crate::desk::profile::RotateBinding::ProfilePicker));
    }

    #[test]
    fn a_missing_zero_or_non_numeric_version_is_corrupt() {
        for raw in [
            json!({}),
            json!({ "version": 0 }),
            json!({ "version": "1" }),
            json!({ "version": -1 }),
            json!([]),
        ] {
            assert_eq!(migrate(raw).unwrap_err(), LoadError::Corrupt);
        }
    }

    #[test]
    fn a_newer_version_is_reported_with_its_number() {
        assert_eq!(
            migrate(json!({ "version": 99 })).unwrap_err(),
            LoadError::Newer(99)
        );
    }

    #[test]
    fn an_injected_hook_runs_and_reports_the_source_version() {
        // A pretend version 2 whose predecessor kept the buddy flag at the top level.
        fn v1_to_v2(mut raw: Value) -> Result<Value, LoadError> {
            let reactions = raw.as_object_mut().unwrap().remove("reactions");
            raw["buddy"] = json!({ "reactions": reactions, "intensity": "high" });
            raw["version"] = json!(2);
            Ok(raw)
        }
        let (file, from) =
            migrate_with(json!({ "version": 1, "reactions": false }), &[v1_to_v2], 2).unwrap();
        assert_eq!(from, Some(1));
        assert!(!file.buddy.reactions);
    }

    #[test]
    fn a_failing_hook_is_corrupt() {
        fn broken(_: Value) -> Result<Value, LoadError> {
            Err(LoadError::Corrupt)
        }
        assert_eq!(
            migrate_with(json!({ "version": 1 }), &[broken], 2).unwrap_err(),
            LoadError::Corrupt
        );
    }
}
