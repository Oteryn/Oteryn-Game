//! Core part of `gameplay_transport::monk_save::test_hooks`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::cell::Cell;

thread_local! {
    pub static SAVES: Cell<usize> = const { Cell::new(0) };
    pub static NOT_EXPIRED: Cell<usize> = const { Cell::new(0) };
}

pub(in crate::gameplay_transport) fn record_save_attempt() {
    SAVES.set(SAVES.get() + 1);
}
