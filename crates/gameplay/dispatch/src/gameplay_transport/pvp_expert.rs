//! Session-owned expert fight modes. World and skull facts always come from fenced SQL reads.
use super::ComposedFreshAdmission;
use crate::durability::DurabilityError;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use oteryn_gameplay_combat_rules::pvp::ExpertMode as RuleMode;
#[cfg(test)]
use oteryn_gameplay_combat_rules::pvp::WorldPvpType;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::pvp_expert::ExpertFightModes;
#[cfg(test)]
use oteryn_protocol_oteryn::pvp_expert::ExpertMode;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_expert::effective_mode;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_expert::root_refusal;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn set_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        self.combat()
            .set_expert_fight_modes(actor, session, command_id, modes)
            .await
    }

    pub(super) async fn set_expert_fight_modes_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<Result<AttackIntentDisposition, RefusalDetail>, DurabilityError> {
        self.combat()
            .set_expert_fight_modes_with_refusal(actor, session, command_id, modes)
            .await
    }
    pub(super) async fn observe_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<ExpertFightModes> {
        self.combat()
            .observe_expert_fight_modes(actor, session)
            .await
    }
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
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
