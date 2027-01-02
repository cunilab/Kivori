//! Hardware-neutral Solmarin Bobber firmware.
//!
//! Touch samples go into [`gesture`], [`app`] picks the picture and the sound, [`melody`] says what
//! the buzzer pin does, and [`screens`] draws on a [`canvas`] whose changed [`tiles`] are sent to the
//! panel. Pins and other hardware settings are in [`config`].
#![cfg_attr(not(test), no_std)]

pub mod account;
pub mod app;
pub mod brightness;
pub mod config;
pub mod gesture;
pub mod link;
pub mod melody;
pub mod outbox;
pub mod tiles;

pub use solmarin_usage_renderer::{canvas, font, report, screens};
