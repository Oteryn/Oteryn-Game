//! PROGRESSION-OWNER-1 (ARCH-PROGRESSION-SOURCE-0 §1.4-§1.5): the Character progression step
//! of one fresh admission. It decides, from current durable reads, whether the admitted
//! session holds a progression binding, and initializes the progression row of a new
//! Character with the binding's exact request.
//!
//! Depends only on the durable owners, so the PostgreSQL targets include it as it is.

#[cfg(test)]
use crate::domain::CharacterRevision;
#[cfg(test)]
use crate::domain::progression::LevelUpVitalMaxima;
#[cfg(test)]
use crate::durability::character_progression::{
    CommittedExperienceAward, CurrentCharacterGameplayFence, ExperienceCommitOutcome,
    ExperienceRewardOccurrence,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::character_progression_binding::ProgressionUnbound;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::character_progression_binding::{
    ProgressionBinding, ProgressionDurable, ProgressionRounds, bind_character_progression,
};
pub use oteryn_gameplay_dispatch_progression::gameplay_transport::character_progression_binding::{LevelUpEffectPlan, LevelUpPlanError, plan_committed_experience_level_up};
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::character_progression_binding::{level_up_binding_matches};

/// The test fault seam around the initializer call (§2.2): each call takes the next scripted
/// fault and is counted. Outside [`seam::scoped`] no fault is injected.
#[cfg(test)]
pub mod seam {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::future::Future;

    use oteryn_gameplay_dispatch_core::gameplay_transport::character_progression_binding::seam::{SCRIPT, Script};
    pub use oteryn_gameplay_dispatch_core::gameplay_transport::character_progression_binding::seam::InitializerFault;

    /// Runs `future` with `faults` applied to its initializer calls in order (`None`: no fault
    /// for that call); returns its output and the number of initializer calls.
    #[allow(dead_code, reason = "the PostgreSQL admission cases drive the seam")]
    pub async fn scoped<T>(
        faults: impl IntoIterator<Item = Option<InitializerFault>>,
        future: impl Future<Output = T>,
    ) -> (T, u32) {
        let script = RefCell::new(Script {
            faults: faults.into_iter().collect(),
            calls: 0,
        });
        SCRIPT
            .scope(script, async move {
                let output = future.await;
                let calls = SCRIPT.with(|script| script.borrow().calls);
                (output, calls)
            })
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod level_up_tests {
    use super::*;
    use crate::domain::CharacterId;
    use crate::foundation::{
        ChannelId, ConnectionGeneration, GameSessionId, RuntimeScopeRefV1,
        ScopeOwnershipGeneration, WorldId,
    };
    use oteryn_simulation_determinism::ExactI64;

    fn id(tag: u8) -> [u8; 16] {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    }

    fn revision(value: u64) -> CharacterRevision {
        CharacterRevision::new(value).expect("revision")
    }

    fn receipt() -> CommittedExperienceAward {
        CommittedExperienceAward {
            occurrence: ExperienceRewardOccurrence::from_bytes(id(1)).expect("occurrence"),
            character_id: CharacterId::from_bytes(id(2)).expect("character"),
            original_character_revision: revision(4),
            committed_character_revision: revision(5),
            level_before: 8,
            level_after: 10,
            experience_before: ExactI64::new(4200),
            experience_after: ExactI64::new(9300),
            experience_awarded: ExactI64::new(5100),
        }
    }

    // Independent admitted/current fixtures, never reconstructed from a receipt.
    fn admitted() -> CurrentCharacterGameplayFence {
        CurrentCharacterGameplayFence {
            character_id: CharacterId::from_bytes(id(2)).expect("character"),
            game_session_id: GameSessionId::decode(&id(3)).expect("session"),
            connection_generation: ConnectionGeneration::new(1).expect("connection"),
            character_lease_generation: 1,
            runtime_scope: RuntimeScopeRefV1::channel(
                WorldId::decode(&id(4)).expect("world"),
                ChannelId::decode(&id(5)).expect("channel"),
            ),
            scope_ownership_generation: ScopeOwnershipGeneration::new(1).expect("scope"),
            expected_character_revision: revision(4),
        }
    }

    fn current() -> CurrentCharacterGameplayFence {
        CurrentCharacterGameplayFence {
            expected_character_revision: revision(5),
            ..admitted()
        }
    }

    // Arithmetic fixtures only: these do not qualify the native vocation curves/loader.
    fn before() -> LevelUpVitalMaxima {
        LevelUpVitalMaxima {
            level: 8,
            max_health: 185,
            max_mana: 90,
        }
    }

    fn after() -> LevelUpVitalMaxima {
        LevelUpVitalMaxima {
            level: 10,
            max_health: 215,
            max_mana: 100,
        }
    }

    fn plan(
        outcome: ExperienceCommitOutcome,
        before_fence: CurrentCharacterGameplayFence,
        before_maxima: LevelUpVitalMaxima,
        current_fence: CurrentCharacterGameplayFence,
        facts: Option<(CharacterRevision, LevelUpVitalMaxima)>,
    ) -> Result<Option<LevelUpEffectPlan>, LevelUpPlanError> {
        plan_committed_experience_level_up(
            &outcome,
            before_fence,
            before_maxima,
            current_fence,
            facts,
        )
    }

    #[test]
    fn level_up_preserves_actual_receipt_and_all_expected_binding_fields() {
        let effect = plan(
            ExperienceCommitOutcome::Committed(receipt()),
            admitted(),
            before(),
            current(),
            Some((revision(5), after())),
        )
        .expect("valid plan")
        .expect("level-up");
        assert_eq!(effect.expected_before, admitted());
        assert_eq!(effect.expected_after, current());
        assert_eq!(effect.occurrence, receipt().occurrence);
        assert_eq!(
            (effect.maxima_before, effect.maxima_after),
            (before(), after())
        );
        assert_eq!(
            (effect.health_maximum_gain, effect.mana_maximum_gain),
            (30, 10)
        );
    }

    #[test]
    fn level_up_replay_never_reissues_an_effect_even_without_owner_data() {
        assert_eq!(
            plan(
                ExperienceCommitOutcome::AlreadyCommitted(receipt()),
                admitted(),
                before(),
                current(),
                None
            ),
            Ok(None)
        );
    }

    #[test]
    fn level_up_same_level_award_needs_no_maxima_reload() {
        let mut award = receipt();
        award.level_after = 8;
        award.experience_awarded = ExactI64::new(1);
        award.experience_after = ExactI64::new(4201);
        assert_eq!(
            plan(
                ExperienceCommitOutcome::Committed(award),
                admitted(),
                before(),
                current(),
                None
            ),
            Ok(None)
        );
    }

    #[test]
    fn level_up_rejects_each_replaced_session_scope_or_revision_binding() {
        let mut cases = [current(); 8];
        cases[0].character_id = CharacterId::from_bytes(id(9)).expect("other character");
        cases[1].game_session_id = GameSessionId::decode(&id(9)).expect("other session");
        cases[2].connection_generation = ConnectionGeneration::new(2).expect("generation");
        cases[3].character_lease_generation = 2;
        cases[4].runtime_scope = RuntimeScopeRefV1::channel(
            WorldId::decode(&id(9)).expect("world"),
            ChannelId::decode(&id(5)).expect("channel"),
        );
        cases[5].runtime_scope = RuntimeScopeRefV1::channel(
            WorldId::decode(&id(4)).expect("world"),
            ChannelId::decode(&id(9)).expect("channel"),
        );
        cases[6].scope_ownership_generation = ScopeOwnershipGeneration::new(2).expect("scope");
        cases[7].expected_character_revision = revision(6);
        for fence in cases {
            assert_eq!(
                plan(
                    ExperienceCommitOutcome::Committed(receipt()),
                    admitted(),
                    before(),
                    fence,
                    Some((revision(5), after()))
                ),
                Err(LevelUpPlanError::BindingMismatch)
            );
        }
    }

    #[test]
    fn level_up_rejects_stale_pre_award_revision_or_level() {
        let stale = CurrentCharacterGameplayFence {
            expected_character_revision: revision(3),
            ..admitted()
        };
        assert_eq!(
            plan(
                ExperienceCommitOutcome::Committed(receipt()),
                stale,
                before(),
                current(),
                Some((revision(5), after()))
            ),
            Err(LevelUpPlanError::BindingMismatch)
        );
        assert_eq!(
            plan(
                ExperienceCommitOutcome::Committed(receipt()),
                admitted(),
                LevelUpVitalMaxima {
                    level: 7,
                    ..before()
                },
                current(),
                Some((revision(5), after()))
            ),
            Err(LevelUpPlanError::BindingMismatch)
        );
    }

    #[test]
    fn level_up_refuses_missing_or_wrong_revision_owner_projection() {
        assert_eq!(
            plan(
                ExperienceCommitOutcome::Committed(receipt()),
                admitted(),
                before(),
                current(),
                None
            ),
            Err(LevelUpPlanError::FactsUnavailable)
        );
        for root_revision in [revision(4), revision(6)] {
            assert_eq!(
                plan(
                    ExperienceCommitOutcome::Committed(receipt()),
                    admitted(),
                    before(),
                    current(),
                    Some((root_revision, after()))
                ),
                Err(LevelUpPlanError::FactsMismatch)
            );
        }
    }

    #[test]
    fn level_up_refuses_wrong_after_level_or_regressing_maxima() {
        for changed in [
            LevelUpVitalMaxima {
                level: 11,
                ..after()
            },
            LevelUpVitalMaxima {
                max_health: 184,
                ..after()
            },
            LevelUpVitalMaxima {
                max_mana: 89,
                ..after()
            },
        ] {
            assert_eq!(
                plan(
                    ExperienceCommitOutcome::Committed(receipt()),
                    admitted(),
                    before(),
                    current(),
                    Some((revision(5), changed))
                ),
                Err(LevelUpPlanError::FactsMismatch)
            );
        }
    }

    #[test]
    fn level_up_rejects_malformed_receipt_without_reprojecting_xp_policy() {
        let base = receipt();
        let mut awards = [
            base.clone(),
            base.clone(),
            base.clone(),
            base.clone(),
            base.clone(),
            base.clone(),
            base.clone(),
        ];
        awards[0].level_before = 0;
        awards[1].level_after = 7;
        awards[2].experience_before = ExactI64::new(-1);
        awards[3].experience_awarded = ExactI64::new(0);
        awards[4].experience_after = ExactI64::new(9301);
        awards[5].committed_character_revision = revision(6);
        awards[6].experience_before = ExactI64::new(i64::MAX);
        for award in awards {
            assert_eq!(
                plan(
                    ExperienceCommitOutcome::Committed(award),
                    admitted(),
                    before(),
                    current(),
                    Some((revision(5), after()))
                ),
                Err(LevelUpPlanError::InvalidReceipt)
            );
        }
    }
}
