//! Negotiated eight-way movement.
use super::{Outbox, lock};
impl Outbox {
    pub(in crate::play) fn diagonal_initialize(&self, selected: bool) {
        lock(&self.0).diagonal_selected = selected;
    }
}
