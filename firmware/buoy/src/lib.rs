//! Hardware-neutral Kivori Buoy firmware.
//!
//! Touch samples go into [`gesture`], [`app`] picks the picture and the sound, [`melody`] says what
//! the buzzer pin does, and [`screens`] draws on a [`canvas`] whose changed [`tiles`] are sent to the
//! panel. Pins and other hardware settings are in [`config`].
#![cfg_attr(not(test), no_std)]

pub mod app;
pub mod brightness;
pub mod canvas;
pub mod config;
pub mod font;
pub mod gesture;
pub mod link;
pub mod melody;
pub mod report;
pub mod screens;
pub mod tiles;
