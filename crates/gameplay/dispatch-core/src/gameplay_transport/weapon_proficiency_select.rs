//! Core part of `gameplay_transport::weapon_proficiency_select`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::weapon_proficiency::LiveProficiencyTrack;
use super::weapon_proficiency::WeaponProficiencyDispatch;

impl WeaponProficiencyDispatch {
    /// Replace one track's committed selections and effects. A selection never moves progress,
    /// so live progress and any pending checkpoint stay the session's.
    pub fn install_selections(&mut self, item_key: &str, track: LiveProficiencyTrack) {
        match self.tracks.get_mut(item_key) {
            Some(live) => {
                live.selections = track.selections;
                live.modifications = track.modifications;
                live.effects = track.effects;
            }
            None => self.install_track(item_key, track),
        }
    }
}
