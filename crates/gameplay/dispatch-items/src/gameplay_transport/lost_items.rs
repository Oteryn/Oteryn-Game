//! Real items that a hurt creature leaves on the ground. The monster turn only notes them; this
//! task of the Channel saves each one, so no turn and no player waits for the database. An item
//! shows when it is saved. One that was never saved never existed.

use std::time::Duration;

pub const LOOK_EVERY: Duration = Duration::from_millis(250);

/// A busy lane or database is asked again after this time.
pub const ASK_AGAIN: Duration = Duration::from_millis(250);
