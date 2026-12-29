//! Native keypad diagonals; the caller gates these bindings on the negotiated profile.
use oteryn_client_domain::movement::StepDir;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use std::time::{Duration, Instant};

#[path = "view.rs"]
mod view;
pub use keypad_step as step;
pub use view::facing;
pub fn default_diagonal_binding() {}
pub fn keypad_step(events: &[NormalizedInputEvent], selected: bool) -> Option<StepDir> {
    if !selected {
        return None;
    }
    events.iter().find_map(|event| match event {
        NormalizedInputEvent::Key { modifiers, .. } if *modifiers == Modifiers::NONE => {
            crate::paced_movement::arrow_step(std::slice::from_ref(event), selected)
                .filter(|direction| direction.is_diagonal())
        }
        _ => None,
    })
}

/// How long a direction key is held before it repeats its step, as OTClient's walk keys.
const REPEAT_DELAY: Duration = Duration::from_millis(200);
/// The first of the eight modifier keys: Control, Shift, Alt, Super on the left, then the right.
const FIRST_MODIFIER_KEY: u16 = 224;
const MODIFIERS: [Modifier; 4] = [
    Modifier::Control,
    Modifier::Shift,
    Modifier::Alt,
    Modifier::Super,
];

/// The direction keys held now, newest first, as OTClient's game_walk keeps them.
#[derive(Debug, Clone, Default)]
pub struct ArrowChord {
    held: Vec<(KeyCode, StepDir, Instant)>,
    /// One bit for each held modifier of `MODIFIERS`; a direction key walks without any.
    modifiers: u8,
}

/// The arrow or keypad direction of one key press.
#[must_use]
pub fn pressed_direction(event: &NormalizedInputEvent) -> Option<StepDir> {
    crate::paced_movement::arrow_step(std::slice::from_ref(event), true)
}

impl ArrowChord {
    /// Follows releases, focus loss and the modifier keys. Every event passes here, also one
    /// that another handler takes.
    pub fn observe(&mut self, events: &[NormalizedInputEvent]) {
        for event in events {
            match event {
                NormalizedInputEvent::FocusChanged { focused: false }
                | NormalizedInputEvent::CaptureChanged { captured: false }
                | NormalizedInputEvent::DeviceLost => self.clear(),
                NormalizedInputEvent::Key {
                    code,
                    state,
                    modifiers,
                    repeat,
                } => {
                    let pressed = *state == ButtonState::Pressed;
                    let bits = (0u8..)
                        .zip(MODIFIERS)
                        .filter(|(_, modifier)| modifiers.contains(*modifier))
                        .fold(0, |bits, (index, _)| bits | (1 << index));
                    if let Some(key @ 0..=7) = code.get().checked_sub(FIRST_MODIFIER_KEY) {
                        let own = 1 << (key % 4);
                        self.modifiers = if pressed { bits | own } else { bits & !own };
                    } else if pressed && !repeat {
                        // A release or a repeat can carry the modifiers of the first press.
                        self.modifiers = bits;
                    }
                    if !pressed {
                        self.held.retain(|(held, ..)| held != code);
                    }
                }
                _ => {}
            }
        }
    }

    /// Remembers a pressed direction key as the newest one. A platform repeat of a key that is
    /// held already changes nothing.
    pub fn press(&mut self, event: &NormalizedInputEvent, now: Instant) -> bool {
        let NormalizedInputEvent::Key { code, repeat, .. } = event else {
            return false;
        };
        let Some(direction) = pressed_direction(event) else {
            return false;
        };
        if *repeat && self.held.iter().any(|(held, ..)| held == code) {
            return false;
        }
        self.held.retain(|(held, ..)| held != code);
        self.held.insert(0, (*code, direction, now));
        true
    }

    /// The way the held keys ask to walk: the newest key, or with `smart` its diagonal with the
    /// newest perpendicular one. `diagonals` is the negotiated diagonal movement.
    #[must_use]
    pub fn direction(&self, smart: bool, diagonals: bool) -> Option<StepDir> {
        if self.modifiers != 0 {
            return None;
        }
        let mut held = self
            .held
            .iter()
            .map(|(_, direction, _)| *direction)
            .filter(|direction| diagonals || !direction.is_diagonal());
        let newest = held.next()?;
        if !smart || !diagonals {
            return Some(newest);
        }
        Some(
            held.find_map(|other| match (newest, other) {
                (StepDir::North, StepDir::East) | (StepDir::East, StepDir::North) => {
                    Some(StepDir::NorthEast)
                }
                (StepDir::North, StepDir::West) | (StepDir::West, StepDir::North) => {
                    Some(StepDir::NorthWest)
                }
                (StepDir::South, StepDir::East) | (StepDir::East, StepDir::South) => {
                    Some(StepDir::SouthEast)
                }
                (StepDir::South, StepDir::West) | (StepDir::West, StepDir::South) => {
                    Some(StepDir::SouthWest)
                }
                _ => None,
            })
            .unwrap_or(newest),
        )
    }

    /// Whether a key has been held long enough to walk on by itself.
    #[must_use]
    pub fn repeats(&self, now: Instant) -> bool {
        self.held
            .iter()
            .any(|(.., since)| now.saturating_duration_since(*since) >= REPEAT_DELAY)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
