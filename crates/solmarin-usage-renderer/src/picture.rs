//! The complete view state consumed by the screen renderer.

use solmarin_protocol::bobber::displays::{Load, Media, UsageDetail, Welcome};
pub use solmarin_protocol::bobber::screen::Notice as Sign;
use solmarin_protocol::bobber::{Agents, Alert, LocalTime, Usage};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkState {
    #[default]
    Waiting,
    Connected(u32),
    Closed,
    Sleeping,
    UpdateApp,
    UpdateBobber,
    Updating,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    LivingSea,
    AllAccounts,
    Clock,
    Agents,
    SeaA,
    Rings,
    FuelDial,
    Forecast,
    Hands,
    ClockWithUsage,
    Focus,
    Music,
    Load,
}

/// Everything needed to draw, taken as a small copy before starting the display transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub link: LinkState,
    pub screen: Screen,
    pub account: usize,
    pub page: usize,
    pub show_date: bool,
    pub usage: Usage,
    pub has_usage: bool,
    pub agents: Option<Agents>,
    pub time: Option<LocalTime>,
    pub alert: Option<Alert>,
    pub sign: Option<Sign>,
    pub extras: Extras,
    pub motion: TouchMotion,
}

/// What a picture shows on top. Drawing and touch both take it from [`Picture::layer`], so a touch
/// cannot be for something that another thing covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// A passing sign, over everything else.
    Sign(Sign),
    /// The plain screen that says there is no link.
    Offline,
    Welcome(Welcome),
    Alert(Alert),
    Display(Screen),
}

impl Picture {
    pub fn layer(&self) -> Layer {
        if let Some(sign @ (Sign::FocusDone | Sign::FocusReset)) = self.sign {
            return Layer::Sign(sign);
        }
        let connected = matches!(self.link, LinkState::Connected(_));
        // Without the link only a running or paused focus timer is left to show.
        if !connected && !self.extras.focus.started {
            return Layer::Offline;
        }
        if let Some(sign) = self.sign {
            Layer::Sign(sign)
        } else if !connected {
            Layer::Display(Screen::Focus)
        } else if let Some(welcome) = self.extras.welcome {
            Layer::Welcome(welcome)
        } else if let Some(alert) = self.alert {
            Layer::Alert(alert)
        } else {
            Layer::Display(self.screen)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TouchMotion {
    #[default]
    Still,
    Nudge,
    Slide(i32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    pub detail: UsageDetail,
    pub twelve_hour: bool,
    pub focus: Focus,
    pub music: Option<Media>,
    pub music_level: u8,
    pub load: Option<Load>,
    pub memory: bool,
    pub welcome: Option<Welcome>,
    /// Asa's step on a display that has seen more readings than this picture shows, so that both
    /// draw her the same.
    pub sea_step: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    pub seconds: u16,
    pub running: bool,
    /// There is a timer to show on a powered board without the host.
    pub started: bool,
}
