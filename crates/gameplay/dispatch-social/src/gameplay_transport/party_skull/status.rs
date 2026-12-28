use super::*;
use oteryn_gameplay_combat_rules::pvp::skull::{BLACK_THRESHOLDS_MILLI, RED_THRESHOLDS_MILLI};
use oteryn_protocol_oteryn::party_skull::{
    CAPABILITY_PARTY_SKULL_V1, CAPABILITY_PVP_SITUATION_ATTACKER_V1,
    CAPABILITY_PVP_SITUATION_ID_V1, PvpSituation, PvpStatus,
};
impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn observe_own_pvp(
        &self,
        admitted: AdmittedSession,
    ) -> Result<PvpStatus, DurabilityError> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_PARTY_SKULL_V1)
        {
            return Err(DurabilityError::Unavailable);
        }
        let identified = admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_PVP_SITUATION_ID_V1);
        let attributed = admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_PVP_SITUATION_ATTACKER_V1);
        let actor = admitted.runtime_actor.ok_or(DurabilityError::Unavailable)?;
        let fence = current_fence(&admitted)?;
        let (scope, generation) = {
            let (runtime, states) =
                lock_runtime_and_spell_states(&self.runtime, self.host.spell_states()).await;
            assert_observer(&runtime, &states, &admitted, actor, &fence)?;
            let binding = runtime.binding();
            (binding.runtime_scope(), binding.scope_generation())
        };
        let facts = self
            .root
            .observe_pvp_status_facts(
                self.character,
                self.holder,
                scope,
                generation,
                *fence.character_id.as_bytes(),
                actor.placement_identity(),
            )?
            .await?;
        let status = PvpStatus {
            points_milli: facts.points_milli,
            red_limits_milli: RED_THRESHOLDS_MILLI,
            black_limits_milli: BLACK_THRESHOLDS_MILLI,
            skull: facts.skull,
            remaining_ms: facts.remaining_ms,
            situations: facts
                .situations
                .into_iter()
                .map(|situation| PvpSituation {
                    incoming: situation.incoming,
                    remaining_ms: situation.remaining_ms,
                    situation_id: identified.then_some(situation.situation_id),
                    attacker_placement: (attributed && situation.incoming)
                        .then_some(situation.attacker_placement),
                })
                .collect(),
        };
        status.encode().map_err(|_| DurabilityError::Unavailable)?;
        Ok(status)
    }
}
