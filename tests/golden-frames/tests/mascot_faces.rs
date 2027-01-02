//! Issue #13: Asa's observed-state faces. One Idle-scene frame per new face (plus the
//! celebrate frame: Happy face with the deep press), pinned here and in `manifest.toml`
//! `[mascot_faces]`. Export reviewable PNG sources with `--example mascot_review`.

use solmarin_asset_compiler::compile_default_blob;
use solmarin_assets::AssetBlob;
use solmarin_framebuffer::TileBand;
use solmarin_model::mascot::HAPPY_PRESS_Q8;
use solmarin_model::{CompanionState, MascotExpression, MascotPose, Rect, Rgb565};
use solmarin_renderer::{frame_hash, render_pose, render_scene};

fn render(blob: &AssetBlob, state: CompanionState, pose: &MascotPose) -> Vec<Rgb565> {
    let mut pixels = vec![Rgb565::from_raw(0); 240 * 240];
    let mut band = TileBand::new(Rect::new(0, 0, 240, 240), &mut pixels).unwrap();
    render_pose(blob, blob.scene(state).unwrap(), pose, &mut band).unwrap();
    pixels
}

fn idle_with(expression: MascotExpression, press_q8: i32) -> MascotPose {
    let mut pose = MascotPose::for_state(CompanionState::Idle);
    pose.expression = expression;
    pose.press_q8 = press_q8;
    pose
}

#[test]
fn observed_state_faces_render_to_committed_hashes() {
    let bytes = compile_default_blob();
    let blob = AssetBlob::parse(&bytes).unwrap();
    let cases = [
        ("error", MascotExpression::Error, 0, 0xD255_D708_9C88_B491),
        (
            "strained",
            MascotExpression::Strained,
            0,
            0x1459_603A_2C9D_D3B2,
        ),
        ("muted", MascotExpression::Muted, 0, 0xF5A3_4CD4_7E68_2EEF),
        (
            "listening",
            MascotExpression::Listening,
            0,
            0x3015_6225_73EF_AEA1,
        ),
        (
            "attentive",
            MascotExpression::Attentive,
            0,
            0xB8B0_D0D1_0955_8E48,
        ),
        (
            "mic_muted",
            MascotExpression::MicMuted,
            0,
            0xDEB9_D5A4_C04D_0551,
        ),
        (
            "celebrate",
            MascotExpression::Happy,
            HAPPY_PRESS_Q8,
            0xBF17_82BD_7ADA_122C,
        ),
    ];
    let mut seen = Vec::new();
    for (name, expression, press, expected) in cases {
        let hash = frame_hash(&render(
            &blob,
            CompanionState::Idle,
            &idle_with(expression, press),
        ));
        assert_eq!(hash, expected, "{name}");
        assert!(!seen.contains(&hash), "{name} repeats another face");
        seen.push(hash);
    }
}

/// Connection truth (invariant 21): a disconnected asa must never be mistaken for a sleeping
/// one, so the two must differ in the eye region of their rendered scenes.
#[test]
fn offline_and_sleeping_differ_in_the_eye_region() {
    let bytes = compile_default_blob();
    let blob = AssetBlob::parse(&bytes).unwrap();
    let scene = |state| {
        let mut pixels = vec![Rgb565::from_raw(0); 240 * 240];
        let mut band = TileBand::new(Rect::new(0, 0, 240, 240), &mut pixels).unwrap();
        render_scene(&blob, blob.scene(state).unwrap(), 0, &mut band).unwrap();
        pixels
    };
    let (offline, sleeping) = (
        scene(CompanionState::Offline),
        scene(CompanionState::Sleeping),
    );
    // Both eyes' crops: x88..152, y96..136 (before the body's own pose offset).
    let differing = (96..136)
        .flat_map(|y| (88..152).map(move |x| y * 240 + x))
        .filter(|&i| offline[i] != sleeping[i])
        .count();
    assert!(differing > 100, "only {differing} eye pixels differ");
}
