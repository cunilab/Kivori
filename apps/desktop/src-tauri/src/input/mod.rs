//! Input ingress: turns wire `InputEvent`s into validated `LogicalInput`.
//!
//! Two independent freshness rules (design spec section 4.1):
//!   1. the event's session MUST be the current session nonce;
//!   2. a gesture MUST have been observed to start in THIS session.
//!
//! Rule 1 alone is sufficient against a complete stale pair; rule 2 is retained as
//! defence in depth against intra-session reordering.
//!
//! A third rule is about age, not identity ([`freshness`], issue #26): a discrete action older
//! than [`MAX_ACTION_AGE`] when the desktop is about to run it is dropped. Ordinary detents and
//! gesture boundaries are always delivered; held-rotation shortcuts use discrete freshness.

use solmarin_model::input::Direction;
use solmarin_protocol::message::{ControlId, InputEvent, InputKind, CONTEXT_BUTTONS};
use std::collections::HashMap;

pub mod freshness;
pub use freshness::{DeviceClock, Freshness, MAX_ACTION_AGE};

/// A validated, session-fresh input, ready for later tasks to bind to an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicalInput {
    /// A gesture has begun.
    GestureStarted {
        /// The gesture identifier assigned by the device for this gesture.
        gesture_id: u16,
    },
    /// A rotation started while the knob switch is pressed.
    PressedGestureStarted { gesture_id: u16 },
    /// One completed, validated logical detent within an open gesture.
    Detent {
        /// The gesture this detent belongs to.
        gesture_id: u16,
        /// The direction of the detent.
        direction: Direction,
    },
    /// A shortcut detent while the knob is pressed; subject to action freshness.
    PressedDetent {
        gesture_id: u16,
        direction: Direction,
    },
    /// A gesture has ended.
    GestureEnded {
        /// The gesture identifier that ended.
        gesture_id: u16,
    },
    /// A short press of the push switch: one discrete action, already release-qualified by the
    /// device.
    Press {
        /// The device's identifier for this press.
        gesture_id: u16,
    },
    /// A Hold of the push switch, released before recovery took the gesture.
    Hold {
        /// The device's identifier for this press.
        gesture_id: u16,
    },
    /// Two short presses in a row (next display view).
    DoublePress {
        /// The device's identifier for this pair.
        gesture_id: u16,
    },
    /// A short press of contextual button `button` (0..3, left to right).
    ButtonPress {
        button: u8,
        /// The device's identifier for this press.
        gesture_id: u16,
    },
    /// A Hold of contextual button `button`.
    ButtonHold {
        button: u8,
        /// The device's identifier for this press.
        gesture_id: u16,
    },
}

impl LogicalInput {
    /// Whether this input triggers a one-shot action, so it is dropped when it arrives too old.
    /// Gesture boundaries and normal rotation detents are never discrete; held detents fire
    /// shortcuts and must not execute after their freshness window.
    #[must_use]
    pub const fn is_discrete(&self) -> bool {
        !matches!(
            self,
            Self::GestureStarted { .. }
                | Self::PressedGestureStarted { .. }
                | Self::Detent { .. }
                | Self::GestureEnded { .. }
        )
    }
}

/// Why an `InputEvent` was rejected by [`InputIngress::accept`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// No session is currently established.
    NoSession,
    /// The event belongs to a different session than the current one.
    StaleSession,
    /// No `GestureStarted` for this gesture was observed in this session.
    UnknownGesture,
    /// The kind does not belong to the control (a rotary `Press`, a button `Detent`).
    ControlMismatch,
}

/// A pure, self-contained state machine that admits only fresh, in-session input.
///
/// `InputIngress` does not observe connection state itself; it is told when
/// sessions begin and end via [`InputIngress::begin_session`] and
/// [`InputIngress::end_session`] (wired from `ConnectionManager` state
/// transitions in a later task).
#[derive(Debug, Default)]
pub struct InputIngress {
    session: Option<u32>,
    open_gestures: HashMap<u16, bool>,
}

impl InputIngress {
    /// Creates an ingress with no active session.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a new session, discarding any gestures left open by a previous one.
    pub fn begin_session(&mut self, session: u32) {
        self.session = Some(session);
        self.open_gestures.clear();
    }

    /// Ends the current session. Called on every exit from `Connected`.
    pub fn end_session(&mut self) {
        self.session = None;
        self.open_gestures.clear();
    }

    /// Whether a knob gesture has started and not ended in this session.
    #[must_use]
    pub fn gesture_open(&self) -> bool {
        !self.open_gestures.is_empty()
    }

    /// Validates one wire `InputEvent` against the current session and open-gesture state.
    pub fn accept(&mut self, event: &InputEvent) -> Result<Option<LogicalInput>, RejectReason> {
        let Some(current) = self.session else {
            return Err(RejectReason::NoSession);
        };
        if event.session != current {
            return Err(RejectReason::StaleSession);
        }

        if let ControlId::ContextButton(button) = event.control {
            let gesture_id = event.gesture_id;
            return match event.kind {
                _ if button >= CONTEXT_BUTTONS => Err(RejectReason::ControlMismatch),
                InputKind::Press => Ok(Some(LogicalInput::ButtonPress { button, gesture_id })),
                InputKind::Hold => Ok(Some(LogicalInput::ButtonHold { button, gesture_id })),
                _ => Err(RejectReason::ControlMismatch),
            };
        }
        let button_kind = matches!(
            event.kind,
            InputKind::Press | InputKind::Hold | InputKind::DoublePress
        );
        if button_kind != (event.control == ControlId::Button) {
            return Err(RejectReason::ControlMismatch);
        }

        match event.kind {
            // Discrete and release-qualified on the device: the session check above is the
            // freshness rule, and there is no open gesture to track.
            InputKind::Press => Ok(Some(LogicalInput::Press {
                gesture_id: event.gesture_id,
            })),
            InputKind::Hold => Ok(Some(LogicalInput::Hold {
                gesture_id: event.gesture_id,
            })),
            InputKind::DoublePress => Ok(Some(LogicalInput::DoublePress {
                gesture_id: event.gesture_id,
            })),
            InputKind::GestureStarted => {
                let pressed = event.control == ControlId::PressedRotary;
                if self
                    .open_gestures
                    .get(&event.gesture_id)
                    .is_some_and(|open| *open != pressed)
                {
                    return Err(RejectReason::ControlMismatch);
                }
                // A new mode owns the rotary input; delayed detents from an abandoned gesture
                // must not resume the other mode.
                self.open_gestures.retain(|_, open| *open == pressed);
                self.open_gestures.insert(event.gesture_id, pressed);
                Ok(Some(if pressed {
                    LogicalInput::PressedGestureStarted {
                        gesture_id: event.gesture_id,
                    }
                } else {
                    LogicalInput::GestureStarted {
                        gesture_id: event.gesture_id,
                    }
                }))
            }
            InputKind::Detent(direction) => {
                if self.open_gestures.get(&event.gesture_id)
                    != Some(&(event.control == ControlId::PressedRotary))
                {
                    return Err(RejectReason::UnknownGesture);
                }
                Ok(Some(if event.control == ControlId::PressedRotary {
                    LogicalInput::PressedDetent {
                        gesture_id: event.gesture_id,
                        direction,
                    }
                } else {
                    LogicalInput::Detent {
                        gesture_id: event.gesture_id,
                        direction,
                    }
                }))
            }
            InputKind::GestureEnded => {
                if self.open_gestures.get(&event.gesture_id)
                    != Some(&(event.control == ControlId::PressedRotary))
                {
                    return Err(RejectReason::UnknownGesture);
                }
                self.open_gestures.remove(&event.gesture_id);
                Ok(Some(LogicalInput::GestureEnded {
                    gesture_id: event.gesture_id,
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(control: ControlId, kind: InputKind) -> InputEvent {
        InputEvent {
            session: 7,
            gesture_id: 1,
            control,
            kind,
            device_ms: 0,
        }
    }

    #[test]
    fn pressed_rotation_cannot_change_control_or_cross_sessions() {
        let mut ingress = InputIngress::new();
        ingress.begin_session(7);
        assert_eq!(
            ingress.accept(&event(ControlId::PressedRotary, InputKind::GestureStarted)),
            Ok(Some(LogicalInput::PressedGestureStarted { gesture_id: 1 }))
        );
        assert_eq!(
            ingress.accept(&event(ControlId::Rotary, InputKind::GestureStarted)),
            Err(RejectReason::ControlMismatch)
        );
        assert_eq!(
            ingress.accept(&event(ControlId::Rotary, InputKind::Detent(Direction::Cw))),
            Err(RejectReason::UnknownGesture)
        );
        assert_eq!(
            ingress.accept(&event(
                ControlId::PressedRotary,
                InputKind::Detent(Direction::Ccw)
            )),
            Ok(Some(LogicalInput::PressedDetent {
                gesture_id: 1,
                direction: Direction::Ccw
            }))
        );
        assert_eq!(
            ingress.accept(&event(ControlId::Rotary, InputKind::GestureEnded)),
            Err(RejectReason::UnknownGesture)
        );
        ingress.end_session();
        ingress.begin_session(8);
        assert_eq!(
            ingress.accept(&event(
                ControlId::PressedRotary,
                InputKind::Detent(Direction::Cw)
            )),
            Err(RejectReason::StaleSession)
        );
    }

    #[test]
    fn a_new_rotary_mode_invalidates_delayed_detents_from_the_previous_mode() {
        let mut ingress = InputIngress::new();
        ingress.begin_session(7);
        ingress
            .accept(&event(ControlId::Rotary, InputKind::GestureStarted))
            .unwrap();
        let mut pressed = event(ControlId::PressedRotary, InputKind::GestureStarted);
        pressed.gesture_id = 2;
        ingress.accept(&pressed).unwrap();
        assert_eq!(
            ingress.accept(&event(ControlId::Rotary, InputKind::Detent(Direction::Cw))),
            Err(RejectReason::UnknownGesture)
        );
    }

    #[test]
    fn context_buttons_accept_press_and_hold_for_their_three_indexes_only() {
        let mut ingress = InputIngress::new();
        ingress.begin_session(7);
        assert_eq!(
            ingress.accept(&event(ControlId::ContextButton(2), InputKind::Press)),
            Ok(Some(LogicalInput::ButtonPress {
                button: 2,
                gesture_id: 1
            }))
        );
        assert_eq!(
            ingress.accept(&event(ControlId::ContextButton(0), InputKind::Hold)),
            Ok(Some(LogicalInput::ButtonHold {
                button: 0,
                gesture_id: 1
            }))
        );
        for bad in [
            event(ControlId::ContextButton(3), InputKind::Press),
            event(ControlId::ContextButton(1), InputKind::DoublePress),
            event(ControlId::ContextButton(1), InputKind::GestureStarted),
        ] {
            assert_eq!(ingress.accept(&bad), Err(RejectReason::ControlMismatch));
        }
    }
}
