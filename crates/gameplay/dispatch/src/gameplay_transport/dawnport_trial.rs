//! S16c: Dawnport vocation trial tiles on the committed step-in.
//!
//! Crystal 201189f8 `data-global/scripts/movements/others/dawnport_vocation_trial.lua`:
//! the trial action ids are the keys of `vocationTrials` (lines 26-172: 25005 sorcerer,
//! 25006 druid, 25007 paladin, 25008 knight, 25000 monk); `onStepIn` (lines 323-355) refuses
//! the current vocation and level 20 or more (line 334), then calls `changeVocation`
//! (`data-global/lib/others/dawnport.lua:26-120`), which re-levels magic level and skills and
//! refills the pools above level 8. Stepping on another trial tile switches back.
//!
//! Only the vocation conversion is admitted here; the trial's items, outfit and spell list
//! (lines 205-321) have no audited Game owner yet and are not granted.
use super::ComposedFreshAdmission;
use super::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use super::vocation_choice::{RetainedNpcVocation, commit_retained_npc_vocation, same_authority};
use crate::durability::character_build::BuildFormula;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::spell::mana_training::CompiledTrainingFormula;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::dawnport_trial::trial_vocation;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::dawnport_trial::{
    TRIAL_INSTALL_UNRESOLVED, TRIAL_TRAINING_UNRESOLVED,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn dawnport_trial_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        retained: Option<Box<RetainedNpcVocation>>,
    ) -> Option<()> {
        self.quests()
            .dawnport_trial_step(actor, session, entered, retained)
            .await
    }

    /// Install the committed conversion in the live actor, under the revision slot the caller
    /// holds. `None` keeps the STEP pending: the durable build already changed.
    pub(super) async fn install_dawnport_trial(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        retained: &RetainedNpcVocation,
        formula: &CompiledTrainingFormula,
    ) -> Option<()> {
        #[cfg(test)]
        if TRIAL_INSTALL_UNRESOLVED
            .try_with(|pending| pending.replace(false))
            .unwrap_or(false)
        {
            return None;
        }
        let current = retained.fence;
        let CastFactsLoad::Ready {
            facts,
            character_revision,
        } = load_character_cast_facts(self.root, self.character, current.character_id).await
        else {
            return None;
        };
        let (Ok(build), Ok(stance)) = (
            self.root
                .read_character_build_state(self.character, current.character_id)
                .await,
            self.root
                .read_character_stance(self.character, current.character_id)
                .await,
        ) else {
            return None;
        };
        let latest = self.npc_vocation_fence(session).await.ok()??;
        if !same_authority(&current, &latest) || build != retained.request.after {
            return Some(());
        }
        if latest.expected_character_revision != character_revision {
            return None;
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if states.has_pending_spell_commit(actor, session) {
            return None;
        }
        let Some(next) = states.get(&runtime, actor, session).and_then(|state| {
            state.after_vocation_trial(
                &retained.request.before,
                &build,
                facts,
                formula,
                self.owner_now(),
            )
        }) else {
            return Some(());
        };
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return Some(());
        };
        *state = next;
        // A refused install leaves the committed build for the next admission to load.
        let installed = states.load_owned_build(&runtime, actor, session, &build)
            && states.load_owned_stance(&runtime, actor, session, &stance, self.spells)
            && states
                .get_mut(&runtime, actor, session)
                .is_some_and(|state| state.enable_owned_training(&build, formula).is_ok());
        if installed {
            self.set_trial_refill(session, actor, None);
        }
        Some(())
    }

    pub(super) async fn commit_dawnport_trial(
        &self,
        actor: ExactActorRef,
        slot: &mut RevisionSlot,
        retained: &RetainedNpcVocation,
        formula: &dyn BuildFormula,
        level: u32,
    ) -> Result<(), CharacterProgressionError> {
        let session = retained.fence.game_session_id;
        if level > 8 {
            self.set_trial_refill(session, actor, Some(retained.request.occurrence));
        }
        match commit_retained_npc_vocation(
            slot,
            self.root,
            self.character,
            self.holder,
            retained,
            formula,
        )
        .await
        {
            Ok(_) => Ok(()),
            Err(error) => {
                if !matches!(error, CharacterProgressionError::Unavailable(_)) {
                    self.set_trial_refill(session, actor, None);
                }
                Err(error)
            }
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn every_trial_tile_names_its_vocation_and_no_other_action_does() {
        for (action, vocation) in [
            (25000, "monk"),
            (25005, "sorcerer"),
            (25006, "druid"),
            (25007, "paladin"),
            (25008, "knight"),
        ] {
            assert_eq!(trial_vocation(action), Some(vocation));
            assert!(crate::spell::Vocation::from_key(vocation).is_some());
        }
        for action in [24999, 25001, 25004, 25009] {
            assert_eq!(trial_vocation(action), None);
        }
    }
}
