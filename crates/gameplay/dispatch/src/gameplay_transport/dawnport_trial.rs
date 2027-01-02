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
use super::vocation_choice::RetainedNpcVocation;
#[cfg(test)]
use crate::durability::character_build::BuildFormula;
#[cfg(test)]
use crate::durability::character_progression::CharacterProgressionError;
#[cfg(test)]
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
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

    #[cfg(test)]
    pub(super) async fn commit_dawnport_trial(
        &self,
        actor: ExactActorRef,
        slot: &mut RevisionSlot,
        retained: &RetainedNpcVocation,
        formula: &dyn BuildFormula,
        level: u32,
    ) -> Result<(), CharacterProgressionError> {
        self.quests()
            .commit_dawnport_trial(actor, slot, retained, formula, level)
            .await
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
