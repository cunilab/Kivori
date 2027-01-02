//! Converts between the device's renderer inputs and the negotiated screen report.

use crate::picture::{Focus, Layer, LinkState, Picture, Screen, Sign, TouchMotion};
use solmarin_protocol::bobber::displays::{ClockFace, UsageFace};
use solmarin_protocol::bobber::screen::{Face, Motion, Report, Surface};

/// `extended` and `stepped` say that the peer negotiated `USAGE_MEDIA_V1` and `USAGE_STEP_V1`.
pub fn capture(
    picture: &Picture,
    drawn_ms: u32,
    taps: u32,
    extended: bool,
    stepped: bool,
) -> Option<Report> {
    let LinkState::Connected(session) = picture.link else {
        return None;
    };
    let selected_face = face(picture.screen);
    let surface = match picture.layer() {
        Layer::Offline => return None,
        // A 0.1.1 app can already show the reset timer values.
        Layer::Sign(Sign::FocusReset) if !extended => Surface::Focus {
            seconds: picture.extras.focus.seconds,
            running: false,
            started: false,
        },
        Layer::Sign(Sign::Control(status)) if !extended => {
            Surface::Notice(Sign::Control(status.for_legacy_media()))
        }
        Layer::Sign(sign) => Surface::Notice(sign),
        Layer::Alert(alert) => Surface::Alert(alert),
        Layer::Welcome(welcome) => Surface::Welcome(welcome),
        Layer::Display(screen) => match face(screen) {
            Face::Usage(_) => {
                let readings = picture.has_usage.then_some(picture.usage);
                let (account, page) = (picture.account as u8, picture.page as u8);
                let (detail, local) = (picture.extras.detail, picture.time);
                let twelve_hour = picture.extras.twelve_hour;
                match picture.extras.sea_step.filter(|_| stepped) {
                    Some(step) => Surface::UsageStep {
                        readings,
                        account,
                        page,
                        detail,
                        local,
                        twelve_hour,
                        step,
                    },
                    None => Surface::Usage {
                        readings,
                        account,
                        page,
                        detail,
                        local,
                        twelve_hour,
                    },
                }
            }
            Face::Clock(clock) => Surface::Clock {
                local: picture.time,
                date: picture.show_date,
                twelve_hour: picture.extras.twelve_hour,
                account: picture
                    .usage
                    .accounts
                    .get(picture.account)
                    .copied()
                    .filter(|_| clock == ClockFace::ClockWithUsage && picture.usage.count != 0),
            },
            Face::Agents => Surface::Agents {
                readings: picture.agents,
                page: picture.page as u8,
            },
            Face::Focus => Surface::Focus {
                seconds: picture.extras.focus.seconds,
                running: picture.extras.focus.running,
                started: picture.extras.focus.started,
            },
            Face::Music => match picture.extras.music {
                Some(media) if extended && picture.extras.music_level > 0 => Surface::MusicMeter {
                    media,
                    peak: picture.extras.music_level,
                },
                media => Surface::Music(media),
            },
            Face::Load => Surface::Load {
                reading: picture.extras.load,
                memory: picture.extras.memory,
            },
        },
    };
    Some(Report {
        session,
        taps,
        drawn_ms,
        face: selected_face,
        motion: match picture.motion {
            TouchMotion::Still => Motion::Still,
            TouchMotion::Nudge => Motion::Nudge,
            TouchMotion::Slide(7) => Motion::SlideFar,
            TouchMotion::Slide(_) => Motion::SlideNear,
        },
        surface,
    })
}

pub fn picture(report: &Report) -> Option<Picture> {
    let mut picture = Picture {
        link: LinkState::Connected(report.session),
        screen: screen(report.face),
        motion: match report.motion {
            Motion::Still => TouchMotion::Still,
            Motion::Nudge => TouchMotion::Nudge,
            Motion::SlideFar => TouchMotion::Slide(7),
            Motion::SlideNear => TouchMotion::Slide(3),
        },
        ..Picture::default()
    };
    let surface = match report.surface {
        Surface::UsageStep {
            readings,
            account,
            page,
            detail,
            local,
            twelve_hour,
            step,
        } => {
            picture.extras.sea_step = Some(step);
            Surface::Usage {
                readings,
                account,
                page,
                detail,
                local,
                twelve_hour,
            }
        }
        surface => surface,
    };
    match (report.face, surface) {
        (_, Surface::Notice(sign)) => picture.sign = Some(sign),
        (_, Surface::Alert(alert)) => picture.alert = Some(alert),
        (_, Surface::Welcome(welcome)) => picture.extras.welcome = Some(welcome),
        (
            Face::Usage(_),
            Surface::Usage {
                readings,
                account,
                page,
                detail,
                local,
                twelve_hour,
            },
        ) => {
            picture.has_usage = readings.is_some();
            picture.usage = readings.unwrap_or_default();
            let count = picture
                .usage
                .accounts
                .len()
                .min(usize::from(picture.usage.count));
            picture.usage.count = count as u8;
            picture.account = usize::from(account).min(count.saturating_sub(1));
            picture.page = usize::from(page).min(count.div_ceil(3).saturating_sub(1));
            picture.extras.detail = detail;
            picture.time = local;
            picture.extras.twelve_hour = twelve_hour;
        }
        (
            Face::Clock(_),
            Surface::Clock {
                local,
                date,
                twelve_hour,
                account,
            },
        ) => {
            picture.time = local;
            picture.show_date = date;
            picture.extras.twelve_hour = twelve_hour;
            if let Some(account) = account {
                picture.usage.count = 1;
                picture.usage.accounts[0] = account;
            }
        }
        (Face::Agents, Surface::Agents { readings, page }) => {
            picture.agents = readings;
            picture.page = usize::from(page);
        }
        (
            Face::Focus,
            Surface::Focus {
                seconds,
                running,
                started,
            },
        ) => {
            picture.extras.focus = Focus {
                seconds,
                running,
                started,
            };
        }
        (Face::Music, Surface::Music(media)) => picture.extras.music = media,
        (Face::Music, Surface::MusicMeter { media, peak }) => {
            picture.extras.music = Some(media);
            picture.extras.music_level = peak.min(63);
        }
        (Face::Load, Surface::Load { reading, memory }) => {
            picture.extras.load = reading;
            picture.extras.memory = memory;
        }
        _ => return None,
    }
    Some(picture)
}

fn face(screen: Screen) -> Face {
    match screen {
        Screen::LivingSea => Face::Usage(UsageFace::LivingSeaB),
        Screen::SeaA => Face::Usage(UsageFace::LivingSeaA),
        Screen::Rings => Face::Usage(UsageFace::Rings),
        Screen::FuelDial => Face::Usage(UsageFace::FuelDial),
        Screen::AllAccounts => Face::Usage(UsageFace::AllAccounts),
        Screen::Forecast => Face::Usage(UsageFace::WillItLast),
        Screen::Clock => Face::Clock(ClockFace::Digital),
        Screen::Hands => Face::Clock(ClockFace::Hands),
        Screen::ClockWithUsage => Face::Clock(ClockFace::ClockWithUsage),
        Screen::Agents => Face::Agents,
        Screen::Focus => Face::Focus,
        Screen::Music => Face::Music,
        Screen::Load => Face::Load,
    }
}

fn screen(face: Face) -> Screen {
    match face {
        Face::Usage(UsageFace::LivingSeaB) => Screen::LivingSea,
        Face::Usage(UsageFace::LivingSeaA) => Screen::SeaA,
        Face::Usage(UsageFace::Rings) => Screen::Rings,
        Face::Usage(UsageFace::FuelDial) => Screen::FuelDial,
        Face::Usage(UsageFace::AllAccounts) => Screen::AllAccounts,
        Face::Usage(UsageFace::WillItLast) => Screen::Forecast,
        Face::Clock(ClockFace::Digital) => Screen::Clock,
        Face::Clock(ClockFace::Hands) => Screen::Hands,
        Face::Clock(ClockFace::ClockWithUsage) => Screen::ClockWithUsage,
        Face::Agents => Screen::Agents,
        Face::Focus => Screen::Focus,
        Face::Music => Screen::Music,
        Face::Load => Screen::Load,
    }
}
