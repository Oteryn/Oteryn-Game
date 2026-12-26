//! Core part of `gameplay_transport::item_craft::harvest`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::map::overlay::TilePos;
use oteryn_gameplay_items::event_planting as fishing;

/// The openings whose commit was sent and whose result nobody knows yet. A leaf lock.
#[derive(Default)]
pub struct OwedOpenings(
    std::sync::Mutex<std::collections::HashMap<CommandRef, (TilePos, fishing::HarvestOpening)>>,
);

impl OwedOpenings {
    pub fn owe(&self, command: CommandRef, opening: (TilePos, fishing::HarvestOpening)) {
        if let Ok(mut owed) = self.0.lock() {
            owed.insert(command, opening);
        }
    }

    /// Only one of the owners that find the result out gets the opening.
    pub fn take(&self, command: CommandRef) -> Option<(TilePos, fishing::HarvestOpening)> {
        self.0.lock().ok()?.remove(&command)
    }

    pub fn forget(&self, session: crate::foundation::GameSessionId) {
        if let Ok(mut owed) = self.0.lock() {
            owed.retain(|command, _| command.game_session_id() != session);
        }
    }
}
