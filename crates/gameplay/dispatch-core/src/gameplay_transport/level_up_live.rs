//! Core part of `gameplay_transport::level_up_live`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::domain::CharacterId;
use std::collections::BTreeSet;
use std::sync::Mutex;

/// The Characters with a committed level increase not yet installed live.
#[derive(Default)]
pub struct LevelRefresh(Mutex<BTreeSet<CharacterId>>);

impl LevelRefresh {
    /// Called while the activity owner holds both scope lanes and the
    /// Character revision. A settled notification follows the live Character.
    pub fn transfer_activity(&self, destination: &Self, character: CharacterId) -> Result<(), ()> {
        if std::ptr::eq(self, destination) {
            return Ok(());
        }
        let mut source = self.0.lock().map_err(|_| ())?;
        let mut target = destination.0.lock().map_err(|_| ())?;
        if source.contains(&character) {
            target.insert(character);
            source.remove(&character);
        }
        Ok(())
    }

    pub fn mark(&self, characters: impl IntoIterator<Item = CharacterId>) {
        if let Ok(mut marked) = self.0.lock() {
            marked.extend(characters);
        }
    }

    pub fn is_marked(&self, character: CharacterId) -> bool {
        self.0
            .lock()
            .is_ok_and(|marked| marked.contains(&character))
    }

    pub fn unmark(&self, character: CharacterId) {
        if let Ok(mut marked) = self.0.lock() {
            marked.remove(&character);
        }
    }
}
