//! Crystal201189 boss_lever.lua:337-338 / teleport.lua:5-27: Ahau's
//! Player-only STEP exit is a shared Instance return, never a Channel teleport.
use super::ComposedFreshAdmission;
#[cfg(test)]
use super::connection::AdmittedSession;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, RuntimeScopeRefV1};
#[cfg(test)]
use oteryn_gameplay_entities::carrier::native_translation_events::CommittedMovementOccurrence;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_boss_exit::SourceBossExitProof;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn record_activity_boss_defeat(
        &self,
        creature: &str,
        death: crate::foundation::CreatureDeathOccurrenceKey,
        at: i64,
    ) -> bool {
        use super::kill_reward::personal_death_id;
        use super::operator_event;
        let owner =
            crate::durability::activity_handoff::ActivityHandoffOwner::new(self.root.clone());
        use crate::durability::activity_handoff::boss_room::BossRoomDefeatDecision;
        match owner
            .record_boss_defeat(
                self.character,
                self.holder,
                death.runtime_scope(),
                death.scope_ownership_generation(),
                crate::durability::activity_handoff::boss_room::BossDefeatOccurrence {
                    boss_key: creature,
                    death: personal_death_id(death),
                    minted_unix_ms: at,
                },
            )
            .await
        {
            Ok(BossRoomDefeatDecision::Recorded { .. })
                if creature == crate::content::bosses::activity_template::herald::HeraldFireFieldAttack::CREATURE =>
            {
                self.publish_source_death_portal(creature).await
            }
            Ok(
                BossRoomDefeatDecision::Recorded { .. }
                | BossRoomDefeatDecision::Unrelated
                | BossRoomDefeatDecision::Late,
            ) => true,
            result => {
                operator_event(&format!(
                    "activity_defeat_deferred creature={creature} result={result:?}"
                ));
                false
            }
        }
    }

    /// Consume the sealed condition death through the same queue as direct damage.
    pub(super) fn queue_herald_periodic_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        attack: &mut super::attack::ChannelAttackStates,
    ) -> Result<bool, ()> {
        if !matches!(
            runtime.binding().runtime_scope(),
            RuntimeScopeRefV1::Instance { .. }
        ) {
            return Ok(false);
        }
        let Some(kill) = runtime.herald_periodic_kill().map_err(|_| ())? else {
            return Ok(false);
        };
        let rewards = self.reward_table();
        let activity = attack.shared_experience_cells();
        let queue = attack.kills();
        let at = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
            kill.death_at_ms.saturating_mul(1000),
        );
        super::kill_reward::record_creature_kill(
            runtime,
            super::kill_reward::KillSink {
                prey: Some(states),
                queue,
                rewards,
                activity: &activity,
                charms: Some(self.imported_charms),
            },
            kill.target,
            crate::combat::CapturedRewardPrincipal {
                character: kill.principal.character,
                lease_generation: kill.principal.lease_generation,
                session: kill.principal.session,
                actor: kill.principal.actor,
            },
            kill.death_at_ms,
            Some(at),
        );
        if !queue.holds_death(kill.death) {
            return Err(());
        }
        runtime
            .acknowledge_herald_periodic_kill(kill.target)
            .map_err(|_| ())?;
        Ok(true)
    }

    /// Only a bound Herald's actual zero-HP receipt can take the uncredited exit path.
    pub(super) async fn drain_uncredited_herald_defeat(&self) -> bool {
        if !self.bundle_map().is_some_and(|map| {
            matches!(
                map.overlay.runtime_scope(),
                RuntimeScopeRefV1::Instance { .. }
            )
        }) {
            return false;
        }
        {
            let mut runtime = self.runtime.lock().await;
            if runtime
                .herald_periodic_kill()
                .is_ok_and(|kill| kill.is_some())
            {
                let states = self.states.spell_states.lock().await;
                let mut attack = self.states.attack.lock().await;
                if self
                    .queue_herald_periodic_kill(&mut runtime, &states, &mut attack)
                    .is_err()
                {
                    super::operator_event("herald_periodic_kill_deferred");
                }
                return true;
            }
        }
        let captured = self.runtime.lock().await.prepare_uncredited_herald_defeat(
            self.owner_now().get() / 1_000,
            super::npc_trade_command::unix_ms_now(),
        );
        let (death, at) = match captured {
            Ok(Some(defeat)) => defeat,
            Ok(None) => return false,
            Err(error) => {
                super::operator_event(&format!(
                    "herald_uncredited_defeat_read_deferred error={error:?}"
                ));
                return true;
            }
        };
        if self
            .record_activity_boss_defeat(
                crate::content::bosses::activity_template::herald::HeraldFireFieldAttack::CREATURE,
                death,
                at,
            )
            .await
            && self
                .runtime
                .lock()
                .await
                .acknowledge_uncredited_herald_defeat(death, at)
                .is_err()
        {
            super::operator_event("herald_uncredited_defeat_ack_deferred");
        }
        true
    }

    pub(super) async fn publish_source_death_portal(&self, creature: &str) -> bool {
        self.quests().publish_source_death_portal(creature).await
    }

    pub(super) async fn source_boss_exit_after_movement(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        moved_to: Option<oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation>,
    ) {
        self.quests()
            .source_boss_exit_after_movement(actor, session, moved_to)
            .await;
    }

    #[cfg(test)]
    pub(super) async fn source_boss_exit_movement(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: CommittedMovementOccurrence,
    ) {
        self.quests()
            .source_boss_exit_movement(actor, session, movement)
            .await;
    }
    #[cfg(test)]
    pub(super) async fn emit_source_boss_exit_effect(
        &self,
        admitted: AdmittedSession,
    ) -> Result<u64, ()> {
        self.quests().emit_source_boss_exit_effect(admitted).await
    }
}
