//! Report of the visible layer. Only data used to draw that layer comes back over the link.

#![allow(missing_docs)]

use serde::{Deserialize, Serialize};

use crate::bobber::displays::{
    ClockFace, ControlStatus, Load, Media, UsageDetail, UsageFace, Welcome,
};
use crate::bobber::{Account, Agents, Alert, LocalTime, ResultKind, Usage};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub session: u32,
    /// Wraps on overflow and starts at zero for each negotiated connection.
    pub taps: u32,
    /// Device time at the frame's draw, for matching the renderer's animation phase.
    pub drawn_ms: u32,
    pub face: Face,
    pub motion: Motion,
    pub surface: Surface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Face {
    Usage(UsageFace),
    Clock(ClockFace),
    Agents,
    Focus,
    Music,
    Load,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Motion {
    #[default]
    Still,
    Nudge,
    SlideNear,
    SlideFar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notice {
    Quiet,
    Awake,
    Tickle,
    Pending,
    NotConfirmed,
    Result(ResultKind),
    FocusDone,
    Control(ControlStatus),
    FocusReset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // The device cannot allocate.
pub enum Surface {
    Notice(Notice),
    Alert(Alert),
    Welcome(Welcome),
    Usage {
        readings: Option<Usage>,
        account: u8,
        page: u8,
        detail: UsageDetail,
        local: Option<LocalTime>,
        twelve_hour: bool,
    },
    Clock {
        local: Option<LocalTime>,
        date: bool,
        twelve_hour: bool,
        account: Option<Account>,
    },
    Agents {
        readings: Option<Agents>,
        page: u8,
    },
    Focus {
        seconds: u16,
        running: bool,
        started: bool,
    },
    Music(Option<Media>),
    Load {
        reading: Option<Load>,
        memory: bool,
    },
    /// Music preview with a live peak when both peers support the media extension.
    MusicMeter {
        media: Media,
        peak: u8,
    },
    /// [`Self::Usage`] with Asa's step on the living sea, which the reading alone does not tell.
    /// Sent when both peers support `USAGE_STEP_V1`.
    UsageStep {
        readings: Option<Usage>,
        account: u8,
        page: u8,
        detail: UsageDetail,
        local: Option<LocalTime>,
        twelve_hour: bool,
        step: u8,
    },
}
