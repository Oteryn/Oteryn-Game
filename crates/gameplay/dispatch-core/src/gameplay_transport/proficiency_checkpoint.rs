//! Core part of `gameplay_transport::proficiency_checkpoint`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::weapon_proficiency::WeaponProficiencyDispatch;
use crate::durability::character_proficiency::CommittedProficiencyChange;
use crate::durability::character_proficiency::DurableProficiencyState;
use crate::durability::character_proficiency::ProficiencyCause;
use crate::durability::character_proficiency::ProficiencyChangeRequest;
use crate::durability::character_proficiency::ProficiencyDefinitions;
use crate::durability::character_proficiency::ProficiencyLineCandidate;
use crate::durability::character_proficiency::ProficiencyOccurrence;
use crate::durability::character_proficiency::StoredProficiencyTrack;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct ProficiencyCheckpoint {
    pub fence: CurrentCharacterGameplayFence,
    pub request: ProficiencyChangeRequest,
    deltas: BTreeMap<String, u32>,
    live_selections: BTreeMap<String, Vec<Option<u8>>>,
}

impl WeaponProficiencyDispatch {
    pub fn acknowledge_checkpoint(
        &mut self,
        retained: ProficiencyCheckpoint,
        receipt: CommittedProficiencyChange,
        catalogue: &super::weapon_proficiency::ProductionProficiencyCatalogue,
    ) -> bool {
        if !self
            .checkpoint
            .as_ref()
            .is_some_and(|current| current.request == retained.request)
        {
            return false;
        }
        for (key, delta) in retained.deltas {
            if let Some(pending) = self.pending_progress.get_mut(&key) {
                *pending = pending.saturating_sub(delta);
            }
        }
        self.pending_progress.retain(|_, delta| *delta != 0);
        self.checkpoint = None;
        if self.pending_progress.is_empty() {
            self.dirty_since = None;
        }
        for line in receipt.lines {
            let stored = StoredProficiencyTrack {
                state: line.after().clone(),
                committed_character_revision: receipt.committed_character_revision,
                last_proficiency_occurrence_id: receipt.occurrence_id,
                // Progress moves no modification row; keep the live track's committed rows.
                modifications: self
                    .tracks
                    .get(line.after().item_key())
                    .map(|track| track.modifications.clone())
                    .unwrap_or_default(),
            };
            let key = stored.state.item_key();
            if let Some(mut track) = catalogue.live_track(&stored) {
                if let Some(live) = self.tracks.get(key)
                    && retained.live_selections.get(key) != Some(&live.selections)
                {
                    track.selections.clone_from(&live.selections);
                    track.progress = track.progress.max(
                        live.progress
                            .saturating_sub(self.pending_progress.get(key).copied().unwrap_or(0)),
                    );
                    if catalogue.refresh_effects(key, &mut track).is_none() {
                        continue;
                    }
                }
                self.install_track(key, track);
            }
        }
        true
    }

    pub fn checkpoint_due(&self, now: u64, force: bool) -> bool {
        self.checkpoint.is_some()
            || (!self.pending_progress.is_empty()
                && (force
                    || self
                        .dirty_since
                        .is_some_and(|at| now.saturating_sub(at) >= 60_000_000)
                    || self.pending_progress.iter().any(|(key, delta)| {
                        self.tracks.get(key).is_some_and(|track| {
                            let shape = track.shape.track_shape();
                            shape.level(track.progress)
                                > shape.level(track.progress.saturating_sub(*delta))
                        })
                    })))
    }

    pub fn prepare_checkpoint(
        &mut self,
        fence: CurrentCharacterGameplayFence,
        stored: &[StoredProficiencyTrack],
        definitions: &dyn ProficiencyDefinitions,
    ) -> Option<ProficiencyCheckpoint> {
        let mut lines = Vec::new();
        for (key, delta) in &self.pending_progress.clone() {
            let resolved = definitions.resolve_weapon(key)?;
            let before = match stored.iter().find(|track| track.state.item_key() == key) {
                Some(track) => track.state.clone(),
                None => DurableProficiencyState::new(
                    key.clone(),
                    resolved.definition_key,
                    resolved.definition_revision,
                    0,
                    vec![None; usize::from(resolved.shape.track_shape().perk_levels())],
                )
                .ok()?,
            };
            let progress = resolved
                .shape
                .track_shape()
                .credited(u32::try_from(before.progress()).ok()?, *delta);
            if u64::from(progress) == before.progress() {
                self.pending_progress.remove(key);
                if let Some(track) = self.tracks.get_mut(key) {
                    track.progress = progress;
                }
                continue;
            }
            let after = DurableProficiencyState::new(
                key.clone(),
                before.definition_key(),
                before.definition_revision(),
                u64::from(progress),
                before.selections().to_vec(),
            )
            .ok()?;
            lines.push(
                ProficiencyLineCandidate::new(ProficiencyCause::Training, before, after).ok()?,
            );
        }
        if lines.is_empty() {
            return None;
        }
        let mut bytes = super::SecureIdentifiers::random::<16>()?;
        bytes[6] = (bytes[6] & 15) | 0x70;
        bytes[8] = (bytes[8] & 63) | 0x80;
        Some(ProficiencyCheckpoint {
            fence,
            request: ProficiencyChangeRequest::new(
                ProficiencyOccurrence::from_bytes(bytes).ok()?,
                ProficiencyCause::Training,
                lines,
                None,
                definitions.digest(),
            )
            .ok()?,
            deltas: self.pending_progress.clone(),
            live_selections: self
                .pending_progress
                .keys()
                .filter_map(|key| {
                    self.tracks
                        .get(key)
                        .map(|track| (key.clone(), track.selections.clone()))
                })
                .collect(),
        })
    }
}
