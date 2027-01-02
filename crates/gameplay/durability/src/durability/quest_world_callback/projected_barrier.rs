//! Only registered barrier hits can debit a selected item against a projected wall.
use super::{Callback, Position};
use crate::durability::world_event::changes::counters::breach::{Action, Binding};

pub fn is_hit(callback: &Callback) -> bool {
    matches!(Binding::for_callback(&callback.key), Some((_, Action::Hit)))
}

pub(super) fn matches(callback: &Callback, at: Position, appearance: u16) -> bool {
    callback.selector.position == Some(at) && callback.selector.appearance == Some(appearance)
}
