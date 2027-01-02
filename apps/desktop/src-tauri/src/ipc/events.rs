//! Redacted native → webview events (contracts/ipc.md §2). Payloads are the safe DTOs only — never
//! raw serial bytes or hardware identifiers. All the semantic changes the UI needs (connection /
//! compatible / incompatible / disconnect / reconnect / desired / reported) are surfaced through the
//! single three-axis `connection://status` event; typed session activity (including lifecycle changes)
//! through `activity-log://event`.

use solmarin_model::input::Direction;
use tauri::{AppHandle, Emitter};

use crate::activity::ActivityEvent;
use crate::input::LogicalInput;
use crate::ipc::dto::{
    self, ActivityEventDto, ConfigDto, ConnectionStatusDto, DeskStatusDto, FirmwareOfferDto,
    SerialAccessDto, StartupSettingsDto,
};

/// Event name for connection-snapshot changes.
pub const CONNECTION_STATUS: &str = "connection://status";
/// Event name for desk projection changes (mode, monitoring, last action).
pub const DESK_STATUS: &str = "desk://status";
/// Event name for one detent of the real knob, so the window can move with it. The payload is 1
/// (clockwise) or -1.
pub const KNOB_TURN: &str = "knob://turn";
/// Event name for a saved or reset config.
pub const CONFIG_CHANGED: &str = "config://changed";
/// Event name for a changed launch-at-login entry (from the tray or the Device page).
pub const STARTUP_CHANGED: &str = "startup://changed";
/// Event name for a changed firmware update offer (ADR-0015, step 6).
pub const FIRMWARE_OFFER: &str = "firmware://offer";
/// Event name asking the window to show the firmware offer dialog (the tray's "Update Solmarin
/// firmware…").
pub const FIRMWARE_OFFER_SHOW: &str = "firmware://show-offer";
/// Event name for a changed USB access state (Linux: permission to open the device).
pub const SERIAL_ACCESS: &str = "serial-access://changed";
/// Event name for typed session activity records.
pub const ACTIVITY_LOG_EVENT: &str = "activity-log://event";
/// Accounts, usage and agent sessions changed (ADR-0020).
pub const AI_SNAPSHOT: &str = "ai://snapshot";

/// The payload passed to Tauri when a native activity record is emitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityLogEmission {
    pub name: &'static str,
    pub payload: ActivityEventDto,
}

/// Broadcasts the latest connection snapshot to the webview.
pub fn emit_status(app: &AppHandle, status: &ConnectionStatusDto) {
    let _ = app.emit(CONNECTION_STATUS, status);
}

/// Converts one recorded activity entry into its live Tauri emission contract.
#[must_use]
pub fn activity_log_emission(event: &ActivityEvent) -> ActivityLogEmission {
    ActivityLogEmission {
        name: ACTIVITY_LOG_EVENT,
        payload: dto::activity_event(event),
    }
}

/// Broadcasts the AI accounts, their usage and the agent sessions to the webview.
pub fn emit_ai_snapshot(app: &AppHandle, snapshot: &crate::ai::service::Snapshot) {
    let _ = app.emit(AI_SNAPSHOT, snapshot);
}

/// Broadcasts a typed activity record to the webview.
pub fn emit_activity_log(app: &AppHandle, event: &ActivityEvent) {
    let emission = activity_log_emission(event);
    let _ = app.emit(emission.name, &emission.payload);
}

/// Broadcasts the latest desk projection to the webview.
pub fn emit_desk_status(app: &AppHandle, status: &DeskStatusDto) {
    let _ = app.emit(DESK_STATUS, status);
}

/// The direction to tell the webview about, for an input that is a turn of the knob.
#[must_use]
pub fn knob_turn(input: &LogicalInput) -> Option<i8> {
    match input {
        LogicalInput::Detent { direction, .. } | LogicalInput::PressedDetent { direction, .. } => {
            Some(match direction {
                Direction::Cw => 1,
                Direction::Ccw => -1,
            })
        }
        _ => None,
    }
}

/// Tells the webview that the real knob turned; other inputs say nothing.
pub fn emit_knob_turn(app: &AppHandle, input: &LogicalInput) {
    if let Some(direction) = knob_turn(input) {
        let _ = app.emit(KNOB_TURN, direction);
    }
}

/// Broadcasts the config after every successful save or reset.
pub fn emit_config_changed(app: &AppHandle, config: &ConfigDto) {
    let _ = app.emit(CONFIG_CHANGED, config);
}

/// Broadcasts the launch-at-login state the OS now reports, whoever changed it.
pub fn emit_startup_changed(app: &AppHandle, settings: &StartupSettingsDto) {
    let _ = app.emit(STARTUP_CHANGED, settings);
}

/// Broadcasts the USB access state whenever it changes.
pub fn emit_serial_access(app: &AppHandle, access: &SerialAccessDto) {
    let _ = app.emit(SERIAL_ACCESS, access);
}

/// Broadcasts the firmware update offer whenever it changes.
pub fn emit_firmware_offer(app: &AppHandle, offer: &FirmwareOfferDto) {
    let _ = app.emit(FIRMWARE_OFFER, offer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_event_name_is_the_one_the_webview_listens_for() {
        assert_eq!(STARTUP_CHANGED, "startup://changed");
    }

    #[test]
    fn only_a_turn_of_the_knob_is_passed_on_with_its_direction() {
        let turn = |direction| LogicalInput::Detent {
            gesture_id: 1,
            direction,
        };
        assert_eq!(knob_turn(&turn(Direction::Cw)), Some(1));
        assert_eq!(knob_turn(&turn(Direction::Ccw)), Some(-1));
        let held = LogicalInput::PressedDetent {
            gesture_id: 2,
            direction: Direction::Ccw,
        };
        assert_eq!(knob_turn(&held), Some(-1));
        assert_eq!(knob_turn(&LogicalInput::Press { gesture_id: 3 }), None);
    }

    #[test]
    fn the_serial_access_event_name_is_the_one_the_webview_listens_for() {
        assert_eq!(SERIAL_ACCESS, "serial-access://changed");
    }
}
