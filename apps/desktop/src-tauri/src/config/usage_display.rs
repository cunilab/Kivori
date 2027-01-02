//! The usage display's preferences: `usage-display.json`, beside `config.json`.
//!
//! They are not part of `config.json`: a released app reads that file strictly, and would set the
//! whole of it aside for one field it does not know. [`super::store::ConfigStore`] owns both files.
//!
//! A damaged value recovers alone and takes its default. Adding a field needs a new [`VERSION`], or
//! an older app would drop it on its next save.

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use solmarin_model::desk::BRIGHTNESS_STEPS;
use solmarin_protocol::bobber::displays::{Display, DisplaySettings};

use super::migrate::LoadError;

/// The version this build reads and writes.
pub(super) const VERSION: u32 = 1;

#[derive(Serialize)]
struct Saved {
    version: u32,
    #[serde(flatten)]
    settings: DisplaySettings,
}

/// The bytes of the file that holds `settings`.
pub(super) fn serialize(settings: DisplaySettings) -> Option<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(&Saved {
        version: VERSION,
        settings,
    })
    .ok()?;
    bytes.push(b'\n');
    Some(bytes)
}

/// Reads the file.
///
/// # Errors
/// [`LoadError::Newer`] for a later version; [`LoadError::Corrupt`] without a usable version.
pub(super) fn parse(bytes: &[u8]) -> Result<DisplaySettings, LoadError> {
    let raw: Value = serde_json::from_slice(bytes).map_err(|_| LoadError::Corrupt)?;
    let version = raw
        .get("version")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v >= 1)
        .ok_or(LoadError::Corrupt)?;
    if version > VERSION {
        return Err(LoadError::Newer(version));
    }
    Ok(recover(&raw))
}

/// Every value that can be read is kept; every other one takes its default.
pub(super) fn recover(raw: &Value) -> DisplaySettings {
    fn value<T: DeserializeOwned>(raw: &Value, field: &str, default: T) -> T {
        raw.get(field)
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or(default)
    }

    let defaults = DisplaySettings::DEFAULT;
    let mut order = [None; Display::ALL.len()];
    let mut count = 0;
    for display in raw
        .get("order")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| serde_json::from_value::<Display>(item.clone()).ok())
        .chain(Display::ALL)
    {
        if !order.contains(&Some(display)) {
            order[count] = Some(display);
            count += 1;
        }
    }
    let order =
        order.map(|display| display.expect("the canonical order supplies missing displays"));
    let mut enabled = defaults.enabled;
    if let Some(saved) = raw.get("enabled").and_then(Value::as_array) {
        for (enabled, item) in enabled.iter_mut().zip(saved) {
            *enabled = item.as_bool().unwrap_or(*enabled);
        }
    }
    if enabled.iter().all(|&enabled| !enabled) {
        enabled[order[0] as usize] = true;
    }
    let brightness = value(raw, "brightness", defaults.brightness);
    let volume = value(raw, "volume", defaults.volume);
    DisplaySettings {
        order,
        enabled,
        usage_face: value(raw, "usageFace", defaults.usage_face),
        clock_face: value(raw, "clockFace", defaults.clock_face),
        hold: value(raw, "hold", defaults.hold),
        by_itself: value(raw, "byItself", defaults.by_itself),
        welcome: value(raw, "welcome", defaults.welcome),
        clock_format: value(raw, "clockFormat", defaults.clock_format),
        brightness: if (1..=BRIGHTNESS_STEPS).contains(&brightness) {
            brightness
        } else {
            defaults.brightness
        },
        volume: if volume <= 100 {
            volume
        } else {
            defaults.volume
        },
    }
}
