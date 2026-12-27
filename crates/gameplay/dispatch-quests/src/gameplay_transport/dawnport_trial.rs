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

use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildFormula, BuildOccurrence, convert_vocation,
};
use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::ExactActorRef;
use crate::foundation::{GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::RetainedNpcVocation;

pub fn trial_vocation(action: u16) -> Option<&'static str> {
    TRIAL
        .actions
        .iter()
        .find(|(id, _)| *id == action)
        .map(|(_, vocation)| *vocation)
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TRIAL_TRAINING_UNRESOLVED: std::cell::Cell<bool>;
    pub static TRIAL_INSTALL_UNRESOLVED: std::cell::Cell<bool>;
}

/// Releases the last-position hold however the trial ends.
pub struct TrialHold<'a>(
    pub &'a std::sync::Mutex<std::collections::HashSet<GameSessionId>>,
    pub GameSessionId,
);

impl Drop for TrialHold<'_> {
    fn drop(&mut self) {
        if let Ok(mut held) = self.0.lock() {
            held.remove(&self.1);
        }
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The one trial action id among the entered tile's visible ground placements.
    pub fn entered_trial(&self, entered: MovementPositionSnapshot) -> Option<&'static str> {
        let map = self.bundle_map()?;
        let p = entered.position();
        let at = TilePos {
            x: p.x.try_into().ok()?,
            y: p.y.try_into().ok()?,
            floor: i8::try_from(p.floor).ok()?.checked_neg()?,
        };
        let base = map.overlay.base().tile(at.x, at.y, at.floor)?;
        let mut trials = (0..base.depths().iter().filter(|d| **d == 0).count()).filter_map(|o| {
            let key = placement_key(at, u8::try_from(o).ok()?)?;
            (!map.facts.base_hidden(key))
                .then(|| map.facts.action_at(key))
                .flatten()
                .and_then(trial_vocation)
        });
        let vocation = trials.next()?;
        trials.next().is_none().then_some(vocation)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrialContent {
    #[serde(borrow)]
    pub actions: [(u16, &'static str); 5],
    pub level_limit: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TRIAL: std::sync::LazyLock<TrialContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/dawnport-trials.json"
    ))
    .expect("invalid quests/dawnport-trials content")
});

#[test]
pub fn load_trial_content() {
    assert!(TRIAL.actions.windows(2).all(|p| p[0].0 < p[1].0));
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The ordinary step already committed onto `entered`; a refusal leaves the actor there.
    /// Returns `None` while the training flush, a read or the live install remains
    /// unresolved; `retained` is the trial an earlier drain of this STEP submitted.
    pub async fn dawnport_trial_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        retained: Option<Box<RetainedNpcVocation>>,
    ) -> Option<()> {
        let Some(formula) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
        else {
            return Some(());
        };
        if let Some(retained) = retained {
            let _slot = self
                .revision_sequencer
                .acquire(retained.fence.character_id)
                .await;
            match self
                .root
                .reconcile_character_build(self.character, retained.request.occurrence)
                .await
            {
                Ok(Some(_)) => {
                    let Some(_hold) = self.hold_trial(session) else {
                        return Some(());
                    };
                    return self
                        .host
                        .install_dawnport_trial(actor, session, &retained, formula)
                        .await;
                }
                // Nothing committed: the tile is judged afresh below.
                Ok(None) => self.set_trial_refill(session, actor, None),
                Err(CharacterProgressionError::Unavailable(_)) => return None,
                Err(_) => return Some(()),
            }
        }
        let Some(vocation) = self.entered_trial(entered) else {
            return Some(());
        };
        let training = async {
            #[cfg(any(test, feature = "test-support"))]
            if TRIAL_TRAINING_UNRESOLVED
                .try_with(|pending| pending.replace(false))
                .unwrap_or(false)
            {
                return TrainingSave::Unknown;
            }
            self.host.save_spell_training(actor, session, true).await
        }
        .await;
        match training {
            TrainingSave::Saved | TrainingSave::NotApplicable => {}
            TrainingSave::Unknown => return None,
            TrainingSave::FencedOut => return Some(()),
        }
        // An ended session drops the STEP; any other missing fence is a read to repeat.
        let fence = self.host.npc_vocation_fence(session).await.ok()??;
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let before = match self
            .root
            .read_character_build_state(self.character, fence.character_id)
            .await
        {
            Ok(before) => before,
            Err(CharacterProgressionError::Unavailable(_)) => return None,
            Err(_) => return Some(()),
        };
        let progress = match self
            .root
            .read_character_progression(self.character, fence.character_id)
            .await
        {
            Ok(Some(progress)) => progress,
            Err(CharacterProgressionError::Unavailable(_)) => return None,
            Ok(None) | Err(_) => return Some(()),
        };
        let current = self.host.npc_vocation_fence(session).await.ok()??;
        if !self.host.same_authority(&fence, &current)
            || current.expected_character_revision != fence.expected_character_revision
            || progress.character_revision > current.expected_character_revision
            || progress.level >= TRIAL.level_limit
            || before.vocation() == vocation
        {
            return Some(());
        }
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if runtime.read_actor_position(actor) != Ok(entered)
                || states.is_dead(actor)
                || states.has_pending_spell_commit(actor, session)
                || states.get(&runtime, actor, session).is_none_or(|state| {
                    state.has_training_to_flush()
                        || Some(state.character_facts().vocation)
                            != crate::spell::Vocation::from_key(before.vocation())
                })
            {
                return Some(());
            }
        }
        let Some(occurrence) =
            oteryn_gameplay_dispatch_core::gameplay_transport::SecureIdentifiers::random::<16>()
                .and_then(|mut bytes| {
                    bytes[6] = (bytes[6] & 15) | 0x70;
                    bytes[8] = (bytes[8] & 63) | 0x80;
                    BuildOccurrence::from_bytes(bytes).ok()
                })
        else {
            return Some(());
        };
        let Ok(after) = convert_vocation(formula, &before, vocation) else {
            return Some(());
        };
        let retained = RetainedNpcVocation {
            fence: current,
            request: BuildChangeRequest {
                occurrence,
                cause: BuildCause::VocationTrial,
                before,
                after,
                pruned_stance: None,
            },
            formula_digest: formula.digest(),
        };
        let Some(_hold) = self.hold_trial(session) else {
            return Some(());
        };
        if !self
            .save_first_vocation_vitals(actor, session, current, &retained.request.before)
            .await
        {
            return Some(());
        }
        if !self
            .states
            .step_publications
            .retain_trial(actor, session, &retained)
        {
            return Some(());
        }
        match self
            .host
            .commit_dawnport_trial(actor, &mut slot, &retained, formula, progress.level)
            .await
        {
            Ok(()) => {}
            Err(CharacterProgressionError::Unavailable(_)) => return None,
            Err(_) => return Some(()),
        }
        self.host
            .install_dawnport_trial(actor, session, &retained, formula)
            .await
    }

    pub fn hold_trial(&self, session: GameSessionId) -> Option<TrialHold<'_>> {
        self.states
            .dawnport_trials
            .lock()
            .is_ok_and(|mut held| held.insert(session))
            .then(|| TrialHold(&self.states.dawnport_trials, session))
    }
}
