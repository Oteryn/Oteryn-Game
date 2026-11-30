//! Session-owned expert fight modes. World and skull facts always come from fenced SQL reads.
use super::{AdmissionRefusal, AdmissionRetryBudget, ComposedFreshAdmission};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{DurabilityError, SqlxFailureClass, pvp_live};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_combat_rules::pvp::{ExpertMode as RuleMode, WorldPvpType};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};

pub(super) fn effective_mode(mode: ExpertMode, black: bool) -> RuleMode {
    match mode {
        ExpertMode::Dove => RuleMode::Dove,
        ExpertMode::WhiteHand => RuleMode::WhiteHand,
        ExpertMode::YellowHand => RuleMode::YellowHand,
        ExpertMode::RedFist if black => RuleMode::Dove,
        ExpertMode::RedFist => RuleMode::RedFist,
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn expert_context(
        &self,
        session: GameSessionId,
        connection_generation: u64,
    ) -> Result<Option<(CurrentCharacterItemFence, WorldPvpType, bool)>, DurabilityError> {
        let retry = AdmissionRetryBudget::for_command(self.root);
        loop {
            let result = async {
                let Some(fence) =
                    super::character_gameplay_fence::observe(self, session, false).await?
                else {
                    return Ok(None);
                };
                if fence.connection_generation.get() != connection_generation {
                    return Ok(None);
                }
                let fence = fence.item_fence();
                Ok(pvp_live::observe_expert_pvp_context(
                    self.root,
                    self.character,
                    self.holder,
                    fence,
                )
                .await?
                .map(|(world, black)| (fence, world, black)))
            }
            .await;
            match result {
                Ok(value) => return Ok(value),
                Err(
                    DurabilityError::RootUnavailable
                    | DurabilityError::Database(SqlxFailureClass::RetryableStatement),
                ) => {
                    if !retry
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(DurabilityError::RootUnavailable);
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub(super) async fn set_expert_fight_modes_for_connection(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        connection_generation: u64,
        modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        Ok(
            if self
                .apply_expert_fight_modes(actor, session, connection_generation, Some(modes))
                .await?
                .is_some()
            {
                AttackIntentDisposition::Ok
            } else {
                AttackIntentDisposition::Rejected
            },
        )
    }

    #[cfg(test)]
    pub(super) async fn set_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        crate::foundation::CommandId::new(command_id).map_err(|_| DurabilityError::Unavailable)?;
        let fence = super::character_gameplay_fence::observe(self, session, false)
            .await?
            .ok_or(DurabilityError::Unavailable)?;
        self.set_expert_fight_modes_for_connection(
            actor,
            session,
            fence.connection_generation.get(),
            modes,
        )
        .await
    }

    pub(super) async fn observe_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        connection_generation: u64,
    ) -> Option<ExpertFightModes> {
        self.apply_expert_fight_modes(actor, session, connection_generation, None)
            .await
            .ok()
            .flatten()
    }

    async fn apply_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        connection_generation: u64,
        requested: Option<ExpertFightModes>,
    ) -> Result<Option<ExpertFightModes>, DurabilityError> {
        #[cfg(test)]
        let mut pause_read = true;
        loop {
            let Some((fence, world, black)) =
                self.expert_context(session, connection_generation).await?
            else {
                return Ok(None);
            };
            #[cfg(test)]
            if std::mem::take(&mut pause_read) {
                use super::character_gameplay_fence::test_pause::Read;
                if requested.is_some() {
                    super::character_gameplay_fence::test_pause::after_read(Read::ExpertCommand)
                        .await;
                }
                super::character_gameplay_fence::test_pause::after_read(Read::Expert).await;
            }
            // The observation can race a mode command. Read the flags and normalize
            // them in the same runtime turn that publishes the result.
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let Ok(mut attack) = self.states.attack.try_lock() else {
                drop(states);
                drop(runtime);
                drop(self.states.attack.lock().await);
                continue;
            };
            if !current_actor(&runtime, actor, &fence)
                || !super::character_gameplay_fence::current_activity_connection(
                    self, actor, &fence,
                )
            {
                return Ok(None);
            }
            if states.get(&runtime, actor, session).is_none() {
                return Ok(None);
            }
            let mut modes = requested.unwrap_or_else(|| attack.expert_modes(actor, session));
            match world {
                WorldPvpType::Hardcore => {
                    modes.expert = ExpertMode::RedFist;
                    modes.modes.secure = false;
                }
                WorldPvpType::Optional => modes.expert = ExpertMode::Dove,
                WorldPvpType::Open if black && modes.expert == ExpertMode::RedFist => {
                    if requested.is_some() {
                        return Ok(None);
                    }
                    modes.expert = ExpertMode::Dove;
                }
                WorldPvpType::Open => {}
            }
            return Ok(attack
                .set_expert_modes(&runtime, actor, session, modes)
                .then_some(modes));
        }
    }
}

pub(super) fn current_actor(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    fence: &CurrentCharacterItemFence,
) -> bool {
    let session = fence.game_session_id;
    runtime.owner_fence().is_ok()
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.generation() == fence.character_lease_generation
                    && lease.character_id().as_bytes() == fence.character_id.as_bytes()
            })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_combat_rules::pvp::{
        PvpActor, PvpRefusal, PvpRelation, PvpTarget, check_pvp_legality,
    };

    #[test]
    fn pvp_expert_mode_matrix_keeps_party_guild_secure_and_skull_rules() {
        let target = PvpTarget {
            level: 20,
            in_protection_zone: false,
            on_no_pvp_tile: Some(false),
            marked: false,
        };
        let relation = PvpRelation {
            war_between: false,
            same_party_or_guild: Some(false),
            friendly_fire: false,
            target_aggressor_of_actor: false,
            target_aggressor_of_actor_group: false,
        };
        for (mode, neutral, group, marked) in [
            (ExpertMode::Dove, false, false, false),
            (ExpertMode::WhiteHand, false, true, false),
            (ExpertMode::YellowHand, false, true, true),
            (ExpertMode::RedFist, true, true, true),
        ] {
            let actor = PvpActor {
                level: 20,
                in_protection_zone: false,
                on_no_pvp_tile: Some(false),
                post_login_immune: false,
                black_skull: false,
                secure_mode: false,
                expert_mode: effective_mode(mode, false),
            };
            let check = |target: PvpTarget, relation: PvpRelation| {
                check_pvp_legality(WorldPvpType::Open, &actor, &target, &relation)
            };
            assert_eq!(
                check(target, relation).is_ok(),
                neutral,
                "{mode:?}: neutral"
            );
            assert!(
                check(
                    target,
                    PvpRelation {
                        target_aggressor_of_actor: true,
                        ..relation
                    }
                )
                .is_ok()
            );
            assert_eq!(
                check(
                    target,
                    PvpRelation {
                        target_aggressor_of_actor_group: true,
                        ..relation
                    }
                )
                .is_ok(),
                group
            );
            assert_eq!(
                check(
                    PvpTarget {
                        marked: true,
                        ..target
                    },
                    relation
                )
                .is_ok(),
                marked
            );
            // The same durable relation represents both party and guild allies.
            assert_eq!(
                check(
                    PvpTarget {
                        marked: true,
                        ..target
                    },
                    PvpRelation {
                        same_party_or_guild: Some(true),
                        target_aggressor_of_actor: true,
                        ..relation
                    }
                ),
                Err(PvpRefusal::PartyMember)
            );
            assert_eq!(
                check(
                    target,
                    PvpRelation {
                        same_party_or_guild: None,
                        ..relation
                    }
                ),
                Err(PvpRefusal::PartyState)
            );
            assert!(
                check_pvp_legality(WorldPvpType::Optional, &actor, &target, &relation).is_err()
            );
            assert!(check_pvp_legality(WorldPvpType::Hardcore, &actor, &target, &relation).is_ok());
            assert_eq!(
                check_pvp_legality(
                    WorldPvpType::Open,
                    &PvpActor {
                        secure_mode: true,
                        ..actor
                    },
                    &target,
                    &relation
                ),
                Err(PvpRefusal::SecureMode)
            );
            assert!(
                check_pvp_legality(
                    WorldPvpType::Open,
                    &PvpActor {
                        black_skull: true,
                        ..actor
                    },
                    &target,
                    &relation
                )
                .is_err()
            );
        }
        assert_eq!(effective_mode(ExpertMode::RedFist, true), RuleMode::Dove);
        assert_eq!(
            effective_mode(ExpertMode::YellowHand, true),
            RuleMode::YellowHand
        );
    }
}
