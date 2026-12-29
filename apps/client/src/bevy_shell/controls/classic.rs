//! A plain click acts when its button goes up, unless the pointer has moved away: that was a drag.
//! Classic controls also look with the two buttons together.
use crate::input::ClickAction;
use oteryn_input_actions::{ButtonState, MouseButton, NormalizedInputEvent};

#[derive(Default)]
pub(super) struct PlainClicks {
    /// The primary and the secondary button.
    down: [bool; 2],
    /// The next button that goes up clicks; that uses up the presses of both.
    armed: bool,
    /// Where the primary button went down. A crosshair acts wherever the button goes up, so it
    /// has no such place.
    start: Option<(f64, f64)>,
    pointer: Option<(f64, f64)>,
}

pub(super) struct Release {
    pub click: ClickAction,
    /// The other button is still down.
    pub both: bool,
}

impl PlainClicks {
    /// Keep the plain press of a first button for its release. `aiming`: a crosshair is shown.
    pub fn press(&mut self, secondary: bool, aiming: bool) {
        self.down[usize::from(secondary)] = true;
        if aiming {
            self.start = None;
        }
        self.armed = true;
    }

    /// The part of `events` behind the last press, for a button that goes down and up in one
    /// batch.
    pub fn after_press(events: &[NormalizedInputEvent]) -> &[NormalizedInputEvent] {
        let pressed = events.iter().rposition(|event| {
            matches!(
                event,
                NormalizedInputEvent::MouseButton {
                    state: ButtonState::Pressed,
                    ..
                }
            )
        });
        pressed.map_or(&[], |at| &events[at + 1..])
    }

    pub fn both(&self) -> bool {
        self.down == [true; 2]
    }

    /// The click that `events` complete, where the pointer is now. The second button joins here:
    /// `MouseActions` makes no click of a button that goes down while another one is held.
    pub fn route(&mut self, events: &[NormalizedInputEvent]) -> Option<Release> {
        let mut released = None;
        for event in events {
            match event {
                NormalizedInputEvent::PointerMoved { position, .. } => {
                    let point = (f64::from(position.x().get()), f64::from(position.y().get()));
                    self.pointer = Some(point);
                    if self.down[0]
                        && self.start.is_some_and(|(x, y)| {
                            (x - point.0).hypot(y - point.1)
                                >= crate::play::feature_0082_creature_push::state::DRAG_PX
                        })
                    {
                        self.armed = false;
                    }
                }
                NormalizedInputEvent::MouseButton { button, state, .. }
                    if [MouseButton::PRIMARY, MouseButton::SECONDARY].contains(button) =>
                {
                    let secondary = *button == MouseButton::SECONDARY;
                    let other = self.down[usize::from(!secondary)];
                    if *state == ButtonState::Pressed && !secondary {
                        self.start = self.pointer;
                    }
                    match state {
                        ButtonState::Pressed if other => self.press(secondary, false),
                        ButtonState::Pressed => {}
                        ButtonState::Released => {
                            if std::mem::take(&mut self.down[usize::from(secondary)])
                                && std::mem::take(&mut self.armed)
                                && let Some((x, y)) = self.pointer
                            {
                                released = Some(Release {
                                    click: ClickAction {
                                        x,
                                        y,
                                        secondary,
                                        shortcut: None,
                                        open: false,
                                    },
                                    both: other,
                                });
                            }
                        }
                    }
                }
                NormalizedInputEvent::FocusChanged { focused: false }
                | NormalizedInputEvent::CaptureChanged { captured: false }
                | NormalizedInputEvent::DeviceLost => *self = Self::default(),
                _ => {}
            }
        }
        released
    }
}
