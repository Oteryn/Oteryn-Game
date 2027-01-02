//! Core part of `gameplay_transport::loop_training::multi_statue`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmittedSession;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::connection::UseOutcome;
use crate::gameplay_transport::world_map::MapViewSource;
use crate::gameplay_transport::world_map::resolve_map_target;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/items/multi-skill-statue.json"),
    multi_skill_statue: Key,
);

/// Crystal's multi_skill_trainer.lua registers this statue. The older skill-specific
/// statues continue to use the skill authored for each item.
const MULTI_SKILL_STATUE: &str = PROFILE.multi_skill_statue;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn multi_training_statue_in_reach(
        &self,
        admitted: AdmittedSession,
        target: &WorldObjectTarget,
    ) -> Option<bool> {
        let actor = admitted.runtime_actor?;
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().ok()?;
        let at = super::super::bundle_map_position::bundle_map_position(
            &mut runtime,
            self.movement_cells(),
            actor,
        )?;
        let source = MapViewSource {
            overlay: &at.map.overlay,
            facts: &at.map.facts,
            content_generation: at.content_generation,
            reset_epoch: self.reset_epoch,
        };
        let entry = resolve_map_target(&source, target, |_| None::<()>).ok()?;
        let tile = source
            .overlay
            .base()
            .tile(entry.pos.x, entry.pos.y, entry.pos.floor)?;
        let id = tile
            .ids()
            .iter()
            .copied()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(entry.ordinal))?
            .0;
        let fact = source.facts.base_entry(entry.pos, entry.ordinal, id)?;
        let index = crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            self.active_generation,
        )?;
        let statue = index.definition_ref(
            "Item",
            MULTI_SKILL_STATUE,
            index.revision(MULTI_SKILL_STATUE)?,
        )?;
        if fact.definition != oteryn_protocol_oteryn::world_map::MapDefinition::Item(statue) {
            return None;
        }
        let control = runtime
            .player_control_facts(actor, admitted.game_session_id)
            .ok()?;
        let states = self.states.spell_states.lock().await;
        if control.control_loss.is_some()
            || states.is_dead(actor)
            || self.states.newhaven_travel.held(admitted.game_session_id)
        {
            return None;
        }
        Some(
            at.at.floor == i16::from(entry.pos.floor)
                && at.at.x.abs_diff(i32::from(entry.pos.x)) <= 1
                && at.at.y.abs_diff(i32::from(entry.pos.y)) <= 1,
        )
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn offer_multi_training(
        &self,
        admitted: AdmittedSession,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let actor = admitted.runtime_actor?;
        let adjacent = self
            .multi_training_statue_in_reach(admitted, target)
            .await?;
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        if !adjacent {
            return Some(outcome(UseDisposition::TooFar));
        }
        let (Some(controller), Some(item_fence), Some(premium)) = (
            admitted.controller,
            admitted.item_fence,
            self.premium_coordinator,
        ) else {
            return Some(UseOutcome::rejected());
        };
        if self.training_context().is_none()
            || item_fence.game_session_id != admitted.game_session_id
            || item_fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return Some(UseOutcome::rejected());
        }
        let current = premium
            .with_premium_gate(controller.account_id, |status, _| {
                Box::pin(
                    async move { matches!(status, crate::domain::premium::PremiumStatus::Current) },
                )
            })
            .await
            .ok()?;
        if !current {
            return Some(outcome(UseDisposition::RequirementNotMet));
        }
        let fence = self.training_fence(item_fence).await?;
        let pvp = self
            .root
            .read_pvp_state(self.character, self.holder, fence)
            .await
            .ok()?;
        if pvp.is_some_and(|state| {
            let clock = state.readmission_clock;
            clock.pz_until.is_some_and(|until| until > clock.sampled_at)
        }) {
            return Some(outcome(UseDisposition::PzBlocked));
        }
        if !self
            .multi_training_statue_in_reach(admitted, target)
            .await?
        {
            return Some(outcome(UseDisposition::TooFar));
        }
        let states = self.states.spell_states.lock().await;
        Some(outcome(
            if crate::gameplay_transport::pvp_live::pz_blocked(
                &states,
                actor,
                admitted.game_session_id,
                self.owner_now(),
            ) {
                UseDisposition::PzBlocked
            } else {
                UseDisposition::MultiOfflineTraining
            },
        ))
    }
}
