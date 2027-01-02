//! The diagnostics DTO is what "Copy diagnostics" puts on the clipboard, so its keys are an
//! allowlist: anything that could identify a machine or a device must never appear in it.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use solmarin_desktop::config::ConfigStore;
use solmarin_desktop::device::session::SessionDiagnostics;
use solmarin_desktop::identity::{DeviceIdentity, IdentitySource};
use solmarin_desktop::ipc::dto::{capability_names, diagnostics_dto, DiagnosticsSnapshot};
use solmarin_model::Capabilities;

fn keys(value: &serde_json::Value, prefix: &str, out: &mut BTreeSet<String>) {
    if let serde_json::Value::Object(map) = value {
        for (key, child) in map {
            let path = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            out.insert(path.clone());
            keys(child, &path, out);
        }
    }
}

fn connected_snapshot(now: Instant) -> DiagnosticsSnapshot {
    let mut snapshot = DiagnosticsSnapshot::initial();
    snapshot.connection = "connected";
    snapshot.connection_generation = 7;
    snapshot.firmware_version = Some("0.4.0".to_string());
    snapshot.device_hash = Some("a1b2c3d4".to_string());
    snapshot.negotiated_caps = Capabilities::MASCOT_INTERACTION.union(Capabilities::DESK_STATUS_V1);
    snapshot.negotiated_minor = Some(4);
    snapshot.identity = Some(DeviceIdentity::legacy());
    snapshot.connected_since = Some(now - Duration::from_secs(90));
    snapshot.session = SessionDiagnostics {
        free_bytes: Some(200_000),
        last_pong: Some((now - Duration::from_millis(400), 10_000)),
        rtt_ms: Some(7),
        malformed_frames: 1,
        sequence_gaps: 2,
        device_errors: 3,
    };
    snapshot
}

#[test]
fn the_serialised_keys_are_exactly_the_allowlist() {
    let now = Instant::now();
    let dto = diagnostics_dto(&connected_snapshot(now), &ConfigStore::detached(), now);
    let value = serde_json::to_value(&dto).unwrap();
    let mut actual = BTreeSet::new();
    keys(&value, "", &mut actual);
    let expected: BTreeSet<String> = [
        "versions",
        "versions.app",
        "versions.firmware",
        "versions.protocol",
        "versions.negotiatedMinor",
        "versions.capabilities",
        "versions.deviceHash",
        "versions.identity",
        "versions.identity.product",
        "versions.identity.board",
        "versions.identity.hwRev",
        "versions.identity.source",
        "versions.identity.known",
        "connection",
        "connection.state",
        "connection.generation",
        "connection.connectedForSecs",
        "connection.reconnects",
        "connection.retryCount",
        "connection.lastPongAgeMs",
        "connection.rttMs",
        "health",
        "health.deviceUptimeMs",
        "health.freeBytes",
        "health.malformedFrames",
        "health.sequenceGaps",
        "health.deviceErrors",
        "host",
        "host.systemVolume",
        "host.appVolume",
        "host.media",
        "host.focus",
        "host.inputPermission",
        "config",
        "config.status",
        "config.schemaVersion",
        "config.customBindings",
        "config.macros",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    assert_eq!(actual, expected);
    for key in &actual {
        let lower = key.to_lowercase();
        assert!(
            !lower.contains("port") && !lower.contains("path") && !lower.contains("deviceid"),
            "{key} could identify a machine or device"
        );
    }
}

#[test]
fn a_disconnected_snapshot_reports_unknowns_as_null() {
    let now = Instant::now();
    let dto = diagnostics_dto(
        &DiagnosticsSnapshot::initial(),
        &ConfigStore::detached(),
        now,
    );
    let value = serde_json::to_value(&dto).unwrap();
    assert_eq!(value["versions"]["firmware"], serde_json::Value::Null);
    assert_eq!(value["health"]["freeBytes"], serde_json::Value::Null);
    assert_eq!(value["health"]["deviceUptimeMs"], serde_json::Value::Null);
    assert_eq!(value["connection"]["rttMs"], serde_json::Value::Null);
    assert_eq!(value["connection"]["state"], "disconnected");
}

#[test]
fn ages_and_uptime_are_worked_out_when_asked() {
    let now = Instant::now();
    let dto = diagnostics_dto(&connected_snapshot(now), &ConfigStore::detached(), now);
    assert_eq!(dto.connection.connected_for_secs, Some(90));
    assert_eq!(dto.connection.last_pong_age_ms, Some(400));
    assert_eq!(dto.health.device_uptime_ms, Some(10_400));
    assert_eq!(
        dto.versions.capabilities,
        vec!["mascotInteraction", "deskStatusV1"]
    );
}

#[test]
fn capability_names_follow_bit_order_and_skip_unset_bits() {
    assert!(capability_names(Capabilities::NONE).is_empty());
    assert_eq!(
        capability_names(Capabilities::CONTEXT_BUTTONS_V1.union(Capabilities::PHYSICAL_INPUT_V1)),
        vec!["physicalInputV1", "contextButtonsV1"]
    );
    assert_eq!(
        capability_names(Capabilities::HOST_TAKEOVERS_V1),
        vec!["hostTakeoversV1"]
    );
}

#[test]
fn internals_dto_keeps_unavailable_as_null_and_hides_a_stale_snapshot() {
    use solmarin_desktop::ipc::dto::device_internals_dto;
    use solmarin_model::internals::{ChipModel, DeviceInternals, ResetReason};

    let mut snapshot = connected_snapshot(Instant::now());
    snapshot.internals = Some(DeviceInternals {
        app_image_bytes: Some(700_000),
        chip_model: Some(ChipModel::Esp32C3),
        chip_revision: Some((0, 4)),
        reset_reason: Some(ResetReason::PowerOn),
        ..Default::default()
    });

    // A device that did not negotiate the capability reports nothing, whatever was cached.
    let dto = device_internals_dto(&snapshot, Instant::now());
    assert!(dto.connected && !dto.supported && dto.snapshot.is_none());

    snapshot.negotiated_caps = snapshot
        .negotiated_caps
        .union(Capabilities::DEVICE_INTERNALS_V1);
    assert!(
        !device_internals_dto(&snapshot, Instant::now()).supported,
        "raw negotiation cannot authorize internals"
    );
    snapshot.effective_caps = snapshot.negotiated_caps;
    let json = serde_json::to_value(device_internals_dto(&snapshot, Instant::now())).unwrap();
    assert_eq!(json["supported"], true);
    let internals = &json["snapshot"];
    assert_eq!(internals["appImageBytes"], 700_000);
    assert_eq!(internals["chipModel"], "esp32c3");
    assert_eq!(internals["chipRevision"]["minor"], 4);
    assert_eq!(internals["resetReason"], "powerOn");
    // Unmeasured is null, never 0.
    assert!(internals["temperatureDeciCelsius"].is_null());
    assert!(internals["busyPercent"].is_null());
    assert!(internals["framesIn"].is_null());

    // No answer yet on this connection.
    snapshot.internals = None;
    assert!(device_internals_dto(&snapshot, Instant::now())
        .snapshot
        .is_none());
}

#[test]
fn identity_shows_names_revision_and_source_and_never_guesses_unknown_numbers() {
    let now = Instant::now();
    let mut snapshot = connected_snapshot(now);
    let identity = |snapshot: &DiagnosticsSnapshot| {
        let dto = diagnostics_dto(snapshot, &ConfigStore::detached(), now);
        serde_json::to_value(&dto).unwrap()["versions"]["identity"].clone()
    };
    let legacy = identity(&snapshot);
    assert_eq!(legacy["product"], "Solmarin Capstan");
    assert_eq!(legacy["board"], "C3 SuperMini");
    assert_eq!(legacy["hwRev"], serde_json::Value::Null);
    assert_eq!(legacy["source"], "legacy");
    assert_eq!(legacy["known"], true);

    snapshot.identity = Some(DeviceIdentity {
        product: 9,
        board: 4,
        hw_rev: Some(2),
        source: IdentitySource::Chip,
    });
    let unknown = identity(&snapshot);
    assert_eq!(unknown["product"], "Unknown product (9)");
    assert_eq!(unknown["board"], "Unknown board (4)");
    assert_eq!(unknown["hwRev"], 2);
    assert_eq!(unknown["source"], "chip");
    assert_eq!(unknown["known"], false);

    snapshot.identity = None;
    assert_eq!(identity(&snapshot), serde_json::Value::Null);
}

#[test]
fn internals_age_comes_from_the_device_reply_and_generation_matches_the_base() {
    use solmarin_desktop::ipc::dto::device_internals_dto;
    let now = Instant::now();
    let mut snapshot = connected_snapshot(now);
    snapshot.effective_caps = Capabilities::DEVICE_INTERNALS_V1;
    snapshot.internals = Some(Default::default());
    snapshot.internals_received_at = Some(now - Duration::from_secs(6));
    let first = device_internals_dto(&snapshot, now);
    assert_eq!(first.snapshot_age_ms, Some(6000));
    assert_eq!(
        device_internals_dto(&snapshot, now + Duration::from_secs(2)).snapshot_age_ms,
        Some(8000)
    );
    assert_eq!(
        first.connection_generation,
        diagnostics_dto(&snapshot, &ConfigStore::detached(), now)
            .connection
            .generation
    );
    snapshot.connection = "disconnected";
    let ended = device_internals_dto(&snapshot, now);
    assert!(ended.snapshot.is_none() && ended.snapshot_age_ms.is_none());
}
