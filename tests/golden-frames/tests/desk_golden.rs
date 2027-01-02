//! Pins the M1 desk views (`solmarin_renderer::desk`) to committed frame hashes. Goldens are
//! committed deliberately: a rendering change fails here until the new hashes are reviewed (see
//! the `desk_review` example) and pinned in this table and `manifest.toml` `[desk_frames]`.

use solmarin_golden_frames::{desk_frames, render_desk};
use solmarin_renderer::frame_hash;

const GOLDEN: &[(&str, u64)] = &[
    ("asa_hold_ring_30", 0xC4DA_09F2_7144_AB1F),
    ("asa_hold_ring_70", 0x4D8E_5E7A_4C43_922C),
    ("asa_hold_ring_ready", 0x0A32_8C7A_069A_FA4C),
    ("asa_hold_ring_long_label", 0xAC0E_036E_ADC5_9DB9),
    ("picker_auto", 0x9B35_D389_48D1_B5D9),
    ("picker_pin1", 0x68FD_305C_4A32_3FD1),
    ("picker_pin2", 0x8942_5D92_4E41_C6A8),
    ("picker_long_name", 0x2BBD_4579_20E2_D18B),
    ("picker_pin1_waiting", 0xAAB1_3692_2C4A_E6E4),
    ("picker_pin1_confirmed", 0x31C0_5DA4_7A9B_95BF),
    ("picker_auto_confirmed", 0x9848_4799_57CB_38D7),
    ("picker_pin1_unconfirmed", 0x0A4F_954C_D078_4D19),
    ("picker_slide_mid", 0x9C5D_6B46_1B31_7540),
    ("clock_0941_30s", 0x5402_0BAF_E0FB_0715),
    ("clock_0941_next_second", 0xD1B7_7945_6308_0861),
    ("clock_unknown", 0x85B0_ED42_2E72_C4AD),
    ("volume_42", 0xC90F_2FDD_43D0_42EA),
    ("volume_100_muted", 0x50B8_BEBD_FB37_A594),
    ("volume_unknown", 0xE32D_89FD_F6C5_34D1),
    ("volume_overlay_unverified_75", 0xFAC2_27FA_056B_933E),
    ("media_playing", 0x08D2_8270_A2B5_6EC7),
    ("media_paused", 0x2549_FB99_2245_0210),
    ("media_stopped", 0xFDFC_4104_1706_09E0),
    ("media_unknown", 0x6A49_82EC_05B5_6C36),
    ("system_normal", 0x6F4D_8040_01AA_41A5),
    ("system_high_load", 0x030F_69B9_ED44_1A93),
    ("system_unknown", 0xC200_8F81_95EF_7E80),
    ("recovery_0", 0xD05B_3D45_E683_200E),
    ("recovery_50", 0xACC6_1769_1949_7960),
    ("recovery_100", 0xBC6E_8499_4253_EFEC),
    ("updating", 0x1AFB_0595_2DA2_CC96),
    ("wrong_board", 0x6E99_B2D9_266B_23C9),
    ("asa_load_pressed", 0x2659_8E13_3F93_120D),
    ("asa_indicators", 0xCD52_C629_E2EC_638F),
    ("asa_mic_muted", 0x4DA2_116D_4C0E_145D),
    ("asa_mic_live", 0xBE28_9326_D571_3656),
    ("asa_controls", 0x8DAA_91B0_5F60_D255),
    ("asa_buttons", 0xE72B_3425_C17A_3E2E),
    ("asa_profile", 0x7AB0_7B36_85E2_30C9),
    ("asa_pinned_switch_down", 0x99AB_7A77_A8D0_2376),
    ("asa_controls_long_and_empty", 0x3CFA_378B_9F69_9818),
    ("feedback_state_confirmed", 0xE916_C5EB_869A_91FB),
    ("feedback_execution_confirmed", 0x9C16_B6E7_4ABB_F97C),
    ("feedback_unverified", 0x0A12_C272_E8DF_C796),
    ("feedback_error", 0x4671_DE78_9822_FE88),
    ("feedback_processing_0", 0xFFB3_9627_530C_3C2B),
    ("feedback_processing_300", 0xACE1_B719_6DBC_0857),
    ("clock_chips", 0xDC92_09C4_A955_B779),
    ("volume_preview_58", 0x5933_5B12_9E59_A590),
    ("asa_volume_takeover_confirmed_58", 0x43C5_D54B_FA18_05F5),
    ("media_playing_info", 0xAFDA_31BB_252C_2DA9),
    ("media_long_title_0", 0x4C21_CC44_CFE7_8F71),
    ("media_long_title_4000", 0xA785_00F9_49DA_A340),
    ("media_paused_info", 0xC9B5_DAFC_C3A4_D8B0),
    ("system_history", 0x8BD7_E8CE_1B22_FB9B),
    ("system_history_high_load", 0x4450_6F36_D620_C537),
    ("asa_status_row", 0x9AEF_1326_AF6B_9EBA),
    ("switch_clock_to_volume_mid", 0xEDFF_7DF5_3B31_FA82),
    ("switch_media_to_system_mid", 0x0776_1B61_99AE_82C4),
    ("switch_asa_to_clock_mid", 0x9AF6_7412_AA4F_2FBB),
];

#[test]
fn desk_frame_hashes_match_manifest() {
    for (name, frame) in desk_frames() {
        let expected = GOLDEN
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("{name} has no pinned hash"))
            .1;
        assert_eq!(frame_hash(&render_desk(&frame)), expected, "{name}");
    }
}

#[test]
fn every_pinned_hash_has_a_frame() {
    let frames = desk_frames();
    for (name, _) in GOLDEN {
        assert!(frames.iter().any(|(n, _)| n == name), "{name} is stale");
    }
}

#[test]
fn desk_frames_are_pairwise_distinct() {
    let hashes: Vec<_> = desk_frames()
        .iter()
        .map(|(n, f)| (*n, frame_hash(&render_desk(f))))
        .collect();
    for (i, (a, ha)) in hashes.iter().enumerate() {
        for (b, hb) in &hashes[i + 1..] {
            assert_ne!(ha, hb, "{a} and {b} render identically");
        }
    }
}
