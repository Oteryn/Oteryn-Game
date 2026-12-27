use super::*;
use crate::gameplay_transport::source_death::KillDrainError;
use crate::gameplay_transport::{ComposedFreshAdmission, source_death::PreparedSourceDeathAction};
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::megalomania::MEGA_RULES;

use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::megalomania::phases::death::Kind;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::megalomania::phases::death::CopiedDeath;

/// The settlement of a copied Megalomania death, which reaches the admission.
pub(in crate::gameplay_transport) trait CopiedDeathSettlement {
    async fn execute(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        action: &PreparedSourceDeathAction,
    ) -> Result<(), KillDrainError>;
}

impl CopiedDeathSettlement for CopiedDeath {
    async fn execute(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        action: &PreparedSourceDeathAction,
    ) -> Result<(), KillDrainError> {
        if !self.source_room || !self.unmastered || self.kind == Kind::Focus {
            // The retained Focus callback calls increaseNecromaticMegalomaniaStrength
            // after 300s; its undefined necromanticRemainsId makes it a literal
            // no-op (accepted W11 qualification). It grants no +5 or Item effect.
            return Ok(());
        }
        let room = owner.effective_rooms().gate_monster_ai().ok_or(())?;
        let native = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(())?;
        if room.pinned_activity_source_room() != Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::GoshnarsMegalomania) {
            return Err(KillDrainError::local(()));
        }
        let plan = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.try_lock().map_err(|_| ())?;
            if !action.current_for(&runtime) {
                return Err(KillDrainError::local(()));
            }
            let mego = states.soul_war_callbacks.megalomania.as_ref().ok_or(())?;
            if mego.phases.completed_aspect.as_ref() == Some(action.begin()) {
                return Ok(());
            }
            if mego.phases.aspect.is_some() {
                None
            } else {
                Some(owner.prepare_source_names(&runtime, &[MEGA_RULES.name])?)
            }
        };
        let names = if let Some(plan) = &plan {
            Some(owner.read_source_names_durable(permit, plan).await?)
        } else {
            None
        };
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.try_lock().map_err(|_| ())?;
        if !action.current_for(&runtime) {
            return Err(KillDrainError::local(()));
        }
        let names = if let Some(read) = names {
            owner.seal_source_names(&runtime, read)?
        } else {
            Vec::new()
        };
        let mut mego = states.soul_war_callbacks.megalomania.take().ok_or(())?;
        let result = consume_aspect(
            &mut runtime,
            &mut mego,
            room,
            native,
            action.begin(),
            &names,
            action.now_us(),
        );
        states.soul_war_callbacks.megalomania = Some(mego);
        Ok(result?)
    }
}
