//! Core part of `gameplay_transport::item_use::drome_cube::test_faults`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::cell::Cell;

thread_local! { pub static LOSE_ACK: Cell<bool> = const { Cell::new(false) }; }

pub(super) fn take_lost_ack() -> bool {
    LOSE_ACK.replace(false)
}
