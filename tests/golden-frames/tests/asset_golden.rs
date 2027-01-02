//! T049 — asset-backed golden frames: rasterize + compile the 6 layered mascot scenes, render each from
//! the compiled blob, and assert committed frame-hashes (SC-005) + that scenes are distinct.
//!
//! Regenerate the committed hashes deliberately if the scene art or renderer changes (Principle III).

use solmarin_asset_compiler::compile_default_blob;
use solmarin_assets::AssetBlob;
use solmarin_framebuffer::TileBand;
use solmarin_model::{CompanionState, Rect, Rgb565};
use solmarin_renderer::{frame_hash, render_scene};

const DIM: u16 = 240;

// Committed golden frame-hashes (FNV-1a over RGB565 LE bytes); see manifest.toml.
const H_BOOTING: u64 = 0x1005_BDC9_634F_8FF9;
const H_IDLE: u64 = 0x4CE5_74F3_5181_8BE1;
const H_HAPPY: u64 = 0xBF17_82BD_7ADA_122C;
const H_BUSY: u64 = 0x3B6C_0290_322F_C20A;
const H_SLEEPING: u64 = 0x73FA_0910_F16D_ADA2;
const H_OFFLINE: u64 = 0xD25B_06E2_1E58_2B11;

fn render_state_hash(state: CompanionState) -> u64 {
    let blob = compile_default_blob();
    let asset = AssetBlob::parse(&blob).unwrap();
    let scene = asset.scene(state).unwrap();
    let mut buf = vec![Rgb565::from_raw(0); DIM as usize * DIM as usize];
    let mut band = TileBand::new(Rect::new(0, 0, DIM, DIM), &mut buf).unwrap();
    render_scene(&asset, scene, 0, &mut band).unwrap();
    frame_hash(&buf)
}

#[test]
fn asset_scenes_render_to_committed_hashes() {
    let cases = [
        (CompanionState::Booting, H_BOOTING),
        (CompanionState::Idle, H_IDLE),
        (CompanionState::Happy, H_HAPPY),
        (CompanionState::Busy, H_BUSY),
        (CompanionState::Sleeping, H_SLEEPING),
        (CompanionState::Offline, H_OFFLINE),
    ];
    for (state, expected) in cases {
        assert_eq!(render_state_hash(state), expected, "{state:?}");
    }
}

#[test]
fn distinct_scenes_have_distinct_hashes() {
    let all: [u64; 6] = CompanionState::ALL.map(render_state_hash);
    for i in 0..all.len() {
        for j in (i + 1)..all.len() {
            assert_ne!(all[i], all[j], "scenes {i} and {j} must render differently");
        }
    }
}

#[test]
fn motion_and_interrupted_transitions_match_reviewed_pixels() {
    use solmarin_model::MascotAnimator;
    let bytes = compile_default_blob();
    let blob = AssetBlob::parse(&bytes).unwrap();
    let mut animator = MascotAnimator::new(CompanionState::Idle, 0);
    animator.set_state(CompanionState::Happy, 100);
    animator.set_state(CompanionState::Sleeping, 250);
    for (ms, expected) in [
        (250, 0x50308A90E52B07AD),
        (400, 0x5AF423C3827F61D5),
        (600, 0xC2AC528DF5E4E4AB),
        (849, 0xCDDDFB59983ADE6F),
        (850, 0x73FA0910F16DADA2),
    ] {
        let mut pixels = vec![Rgb565::from_raw(0); 240 * 240];
        let mut band = TileBand::new(Rect::new(0, 0, 240, 240), &mut pixels).unwrap();
        solmarin_renderer::render_pose(
            &blob,
            blob.scene(animator.target()).unwrap(),
            &animator.pose_at(ms),
            &mut band,
        )
        .unwrap();
        assert_eq!(
            frame_hash(&pixels),
            expected,
            "interrupted transition at {ms}"
        );
    }
    for (state, ms, expected) in [
        (CompanionState::Idle, 600, 0x4CE574F351818BE1),
        (CompanionState::Idle, 3600, 0x4CE574F351818BE1),
        (CompanionState::Idle, 21227, 0x5811D21412992B21),
        (CompanionState::Idle, 21377, 0x542C8F870BEF4875),
        (CompanionState::Idle, 21457, 0x14B0FCECBA4A82B5),
        (CompanionState::Idle, 22277, 0xD4C2266D6C0946E1),
        (CompanionState::Happy, 300, 0x630210123A7CC379),
        (CompanionState::Sleeping, 1200, 0x73FA0910F16DADA2),
    ] {
        let mut pixels = vec![Rgb565::from_raw(0); 240 * 240];
        let mut band = TileBand::new(Rect::new(0, 0, 240, 240), &mut pixels).unwrap();
        render_scene(&blob, blob.scene(state).unwrap(), ms, &mut band).unwrap();
        assert_eq!(frame_hash(&pixels), expected, "{state:?} at {ms}");
    }
}

#[test]
fn social_reactions_render_distinct_faces_from_the_same_semantic_state() {
    use solmarin_model::{MascotExpression, MascotPose};

    let bytes = compile_default_blob();
    let blob = AssetBlob::parse(&bytes).unwrap();
    let scene = blob.scene(CompanionState::Idle).unwrap();
    let render = |pose| {
        let mut pixels = vec![Rgb565::from_raw(0); 240 * 240];
        let mut band = TileBand::new(Rect::new(0, 0, 240, 240), &mut pixels).unwrap();
        solmarin_renderer::render_pose(&blob, scene, &pose, &mut band).unwrap();
        frame_hash(&pixels)
    };

    let idle_pose = MascotPose::for_state(CompanionState::Idle);
    let idle = render(idle_pose);
    let mut affectionate_pose = idle_pose;
    affectionate_pose.expression = MascotExpression::Affectionate;
    let affectionate = render(affectionate_pose);
    let mut surprised_pose = idle_pose;
    surprised_pose.expression = MascotExpression::Surprised;
    let surprised = render(surprised_pose);

    assert_ne!(affectionate, idle);
    assert_ne!(surprised, idle);
    assert_ne!(surprised, affectionate);
}
