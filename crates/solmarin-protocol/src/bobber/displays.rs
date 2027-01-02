//! Part 2 of the Bobber link, gated by `BOBBER_DISPLAYS_V1` and wire minor 7.
#![allow(missing_docs)]

use serde::{Deserialize, Serialize};
use solmarin_model::desk::{BRIGHTNESS_DEFAULT, BRIGHTNESS_STEPS};

use super::ACCOUNTS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Display {
    Usage,
    Clock,
    Agents,
    Focus,
    Music,
    Load,
}

impl Display {
    pub const ALL: [Self; 6] = [
        Self::Usage,
        Self::Clock,
        Self::Agents,
        Self::Focus,
        Self::Music,
        Self::Load,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UsageFace {
    #[default]
    LivingSeaB,
    LivingSeaA,
    Rings,
    FuelDial,
    AllAccounts,
    WillItLast,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClockFace {
    #[default]
    Digital,
    Hands,
    ClockWithUsage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hold {
    #[default]
    Quiet,
    Microphone,
    Lock,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClockFormat {
    #[default]
    System,
    TwelveHour,
    TwentyFourHour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplaySettings {
    pub order: [Display; 6],
    /// By display identity, independent of the customized order.
    pub enabled: [bool; 6],
    pub usage_face: UsageFace,
    pub clock_face: ClockFace,
    pub hold: Hold,
    pub by_itself: bool,
    pub welcome: bool,
    pub clock_format: ClockFormat,
    pub brightness: u8,
    pub volume: u8,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl DisplaySettings {
    pub const DEFAULT: Self = Self {
        order: Display::ALL,
        enabled: [true; 6],
        usage_face: UsageFace::LivingSeaB,
        clock_face: ClockFace::Digital,
        hold: Hold::Quiet,
        by_itself: true,
        welcome: true,
        clock_format: ClockFormat::System,
        brightness: BRIGHTNESS_DEFAULT,
        volume: 100,
    };

    pub fn valid(self) -> bool {
        self.order
            .iter()
            .fold(0_u8, |bits, &display| bits | 1 << display as u8)
            == (1 << Display::ALL.len()) - 1
            && self.enabled.into_iter().any(|enabled| enabled)
            && (1..=BRIGHTNESS_STEPS).contains(&self.brightness)
            && self.volume <= 100
    }

    pub const fn shows(self, display: Display) -> bool {
        self.enabled[display as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    pub session: u32,
    pub settings: DisplaySettings,
    pub twelve_hour: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LimitKind {
    Week,
    FiveHours,
    Other,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Forecast {
    #[default]
    Unavailable,
    Learning,
    Lasts,
    MayRunOut(u16),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDetail {
    pub headline: LimitKind,
    /// Minutes since local midnight.
    pub reset_minute: Option<u16>,
    pub reset_weekday: Option<u8>,
    pub forecast: Forecast,
    /// Local weekday (1–7), or 0 for Learning while waiting for a fresh reading.
    pub forecast_weekday: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDetails {
    pub session: u32,
    pub usage_seq: u16,
    pub accounts: [UsageDetail; ACCOUNTS],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaText([[u8; 32]; 2]);

impl MediaText {
    pub fn from_ascii(text: &str) -> Self {
        let mut result = Self::default();
        let mut output = result.0.as_flattened_mut().iter_mut();
        for (byte, next) in text
            .bytes()
            .filter(|b| (32..=126).contains(b))
            .zip(&mut output)
        {
            *next = byte;
        }
        if text.len() > 64 {
            result.0[1][31] = b'~';
        }
        result
    }

    pub fn text(&self) -> &str {
        let bytes = self.0.as_flattened();
        let end = bytes.iter().position(|&byte| !(32..=126).contains(&byte));
        core::str::from_utf8(&bytes[..end.unwrap_or(bytes.len())]).unwrap_or("")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaState {
    #[default]
    Unknown,
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media {
    pub session: u32,
    pub state: MediaState,
    pub title: MediaText,
    pub artist: MediaText,
}

/// A disposable, compressed default-output peak for the visible Music display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaLevel {
    pub session: u32,
    /// 0 is silence, 63 is maximum peak.
    pub peak: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Load {
    pub session: u32,
    pub cpu: Option<u8>,
    pub memory: Option<u8>,
    pub high: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub session: u32,
    pub id: u32,
    pub finished: u16,
    pub needs_you: u16,
    pub minutes: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlKind {
    PlayPause,
    Microphone,
    Lock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Control {
    pub session: u32,
    pub id: u32,
    pub kind: ControlKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentHost {
    Agent,
    Orca,
    WindowsTerminal,
    VsCode,
    Claude,
    Codex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlStatus {
    MediaDispatched,
    MicrophoneMuted,
    MicrophoneOn,
    Locked,
    Unconfirmed,
    Unavailable,
    AgentOpened(AgentHost),
    AgentAttention,
    MediaPlaying,
    MediaPaused,
    MediaNoChange,
    MediaNoPlayback,
    MediaNoReply,
}

impl ControlStatus {
    /// Result understood by peers without the media extension.
    pub const fn for_legacy_media(self) -> Self {
        match self {
            Self::MediaPlaying
            | Self::MediaPaused
            | Self::MediaNoChange
            | Self::MediaNoPlayback => Self::MediaDispatched,
            Self::MediaNoReply => Self::Unconfirmed,
            status => status,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlResult {
    pub session: u32,
    pub id: u32,
    pub status: ControlStatus,
}
