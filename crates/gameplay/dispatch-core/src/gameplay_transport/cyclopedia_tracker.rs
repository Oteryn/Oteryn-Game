//! Core part of `gameplay_transport::cyclopedia_tracker`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::domain::CharacterId;
use crate::durability::cyclopedia_tracker::TrackerKind;
use std::collections::BTreeSet;
use std::sync::Mutex;

/// P22d: the tracker entries whose credited kill was settled since the Character's last
/// refresh. A leaf lock, never held across an await.
#[derive(Default)]
pub struct TrackerRefresh(pub Mutex<BTreeSet<(CharacterId, bool, String)>>);

impl TrackerRefresh {
    /// Move only this Character's pending refresh keys under the activity
    /// owner's lane/revision fence; other participants keep their notifications.
    pub fn transfer_activity(&self, destination: &Self, character: CharacterId) -> Result<(), ()> {
        if std::ptr::eq(self, destination) {
            return Ok(());
        }
        let mut source = self.0.lock().map_err(|_| ())?;
        let mut target = destination.0.lock().map_err(|_| ())?;
        target.extend(
            source
                .iter()
                .filter(|(owner, _, _)| *owner == character)
                .cloned(),
        );
        source.retain(|(owner, _, _)| *owner != character);
        Ok(())
    }

    pub fn mark(&self, character: CharacterId, kind: TrackerKind, key: &str) {
        if let Ok(mut marked) = self.0.lock() {
            marked.insert((character, kind == TrackerKind::Bosstiary, key.to_owned()));
        }
    }

    /// Removes and returns the Character's marked keys of each kind (Bestiary, Bosstiary).
    pub fn take(&self, character: CharacterId) -> [Vec<String>; 2] {
        let mut taken = [Vec::new(), Vec::new()];
        if let Ok(mut marked) = self.0.lock() {
            marked.retain(|(marked_character, boss, key)| {
                if *marked_character != character {
                    return true;
                }
                taken[usize::from(*boss)].push(key.clone());
                false
            });
        }
        taken
    }
}
