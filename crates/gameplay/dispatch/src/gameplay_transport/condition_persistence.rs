//! General condition logout/login persistence, alongside the existing gourmet save point.
use super::*;
use crate::durability::character_condition_snapshot::CharacterConditionSnapshot;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::condition_persistence::BEFORE_CONDITION_CHECKPOINT;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::condition_persistence::{
    checkpoint_cooldowns, prepare_cooldowns,
};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::condition_persistence::{
    prepare, restore,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_movement::gameplay_transport::last_position::listed::is_bare;
#[cfg(test)]
use oteryn_gameplay_domain::domain::condition::ConflictKey;
#[cfg(test)]
use oteryn_gameplay_foundation::foundation::condition::ConditionStore;
#[cfg(test)]
use std::time::{Duration, Instant};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn restore_pve_logout_block(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        saved: Option<&CharacterConditionSnapshot>,
    ) -> bool {
        self.combat()
            .restore_pve_logout_block(runtime, actor, session, saved)
            .await
    }

    pub(super) async fn present_conditions(
        &self,
        actor: ExactActorRef,
        session: crate::durability::channel_batch::SaveSession,
    ) -> Option<crate::durability::channel_batch::ConditionValue> {
        self.combat().present_conditions(actor, session).await
    }

    pub(super) async fn save_conditions_at_actor_end(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.combat()
            .save_conditions_at_actor_end(actor, session)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn condition_persistence_refuses_future_lease_and_corrupt_data_and_drops_a_foreign_appearance()
    -> Result<(), &'static str> {
        let mut saved = CharacterConditionSnapshot {
            lease_generation: 2,
            content_digest: [7; 32],
            conditions: ConditionStore::<String>::new()
                .persistent_snapshot(0)
                .map_err(|_| "snapshot")?,
            pve_logout_deadline: None,
            spell_cooldowns: Vec::new(),
        };
        assert!(is_bare(&saved));
        saved.spell_cooldowns = vec![("spell:exura".into(), Instant::now())];
        assert!(!is_bare(&saved), "a cooldown is worth a row");
        saved.spell_cooldowns.clear();
        assert!(prepare(Some(&saved), 3, [7; 32], 1).is_some());
        assert!(prepare(Some(&saved), 2, [7; 32], 1).is_none());
        assert!(prepare(Some(&saved), 1, [7; 32], 1).is_none());
        assert!(
            prepare(Some(&saved), 3, [8; 32], 1).is_some(),
            "unrelated content changes cannot block an empty checkpoint"
        );
        use oteryn_gameplay_domain::domain::condition::ConditionValues;
        use oteryn_gameplay_foundation::foundation::condition::{
            ApplicationFacts, ConditionDefinition, ConditionSourceKind,
        };
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([1; 32]);
        let mut store = ConditionStore::<String>::new();
        for (key, values) in [
            (
                "test.c08.outfit",
                ConditionValues::Outfit {
                    duration_ms: 1000,
                    look_type: 128,
                },
            ),
            (
                "test.c08.regeneration",
                ConditionValues::SpellRegeneration {
                    duration_ms: 60_000,
                    sub_id: 0,
                    health_gain: 3,
                    health_interval_ms: 2_000,
                    mana_gain: 2,
                    mana_interval_ms: 3_000,
                },
            ),
        ] {
            let definition = ConditionDefinition::new(key, 1, values).ok_or("definition")?;
            store
                .apply(
                    &definition,
                    None,
                    ConditionSourceKind::SelfUse,
                    &[],
                    &ApplicationFacts {
                        now: 0,
                        base_speed: 220,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: true,
                        decision_root: &root,
                        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                            [1; 16],
                        ),
                    },
                )
                .map_err(|_| "condition application")?;
        }
        saved.conditions = store
            .persistent_snapshot(0)
            .map_err(|_| "outfit snapshot")?;
        assert!(!is_bare(&saved));
        for (digest, look) in [([7; 32], true), ([8; 32], false)] {
            let restored = prepare(Some(&saved), 3, digest, 1)
                .and_then(|prepared| prepared.conditions)
                .ok_or("a foreign appearance cannot block the login")?;
            assert_eq!(restored.get(ConflictKey::Outfit).is_some(), look);
            assert!(restored.get(ConflictKey::Recovery).is_some());
        }
        assert!(
            prepare(Some(&saved), 2, [8; 32], 1).is_none(),
            "the lease fence holds under other content too"
        );
        saved.conditions = serde_json::json!({"schema":2,"conditions":[]});
        assert!(prepare(Some(&saved), 3, [7; 32], 1).is_none());
        Ok(())
    }
    #[test]
    fn condition_persistence_keeps_the_durable_gourmet_owner_authoritative()
    -> Result<(), &'static str> {
        use oteryn_gameplay_domain::domain::hireling::food::{GourmetBuff, GourmetConditions};
        let actor = || {
            crate::spell::cast::PlayerSpellState::new(super::super::actor_spell::tests::FACTS, 0, 0)
                .ok_or("actor")
        };
        let old = crate::spell::actor_conditions::stage_gourmet_food(&actor()?, 29408, 0)
            .map_err(|_| "old attributes")?;
        let old = crate::spell::actor_conditions::stage_gourmet_food(&old, 29412, 0)
            .map_err(|_| "old haste")?;
        let saved = CharacterConditionSnapshot {
            lease_generation: 2,
            content_digest: [7; 32],
            conditions: old
                .owned_conditions()
                .persistent_snapshot(0)
                .map_err(|_| "saved")?,
            pve_logout_deadline: None,
            spell_cooldowns: Vec::new(),
        };
        for current in [
            GourmetConditions::default(),
            GourmetConditions {
                attributes: Some(GourmetBuff {
                    item_id: 29409,
                    remaining_ms: 9_000,
                }),
                haste: Some(GourmetBuff {
                    item_id: 29412,
                    remaining_ms: 8_000,
                }),
            },
        ] {
            let mut fresh = actor()?;
            let prepared = prepare(Some(&saved), 3, [7; 32], 123).ok_or("prepared")?;
            restore(&mut fresh, prepared, current, 123, None).ok_or("restored")?;
            assert_eq!(
                crate::spell::actor_conditions::gourmet_conditions(&fresh, 0),
                current,
                "a previous logout cannot resurrect or refresh a separately checkpointed gourmet source"
            );
        }
        Ok(())
    }

    #[test]
    fn condition_persistence_keeps_offline_bed_food_consumption_authoritative()
    -> Result<(), &'static str> {
        let actor = || {
            crate::spell::cast::PlayerSpellState::new(super::super::actor_spell::tests::FACTS, 0, 0)
                .ok_or("actor")
        };
        let mut old = actor()?;
        crate::spell::actor_conditions::eat_food(&mut old, 60, 0).map_err(|_| "old food")?;
        let saved = CharacterConditionSnapshot {
            lease_generation: 2,
            content_digest: [7; 32],
            conditions: old
                .owned_conditions()
                .persistent_snapshot(0)
                .map_err(|_| "saved food")?,
            pve_logout_deadline: None,
            spell_cooldowns: Vec::new(),
        };
        for food_ms in [0, 9_000] {
            let rest = [20, food_ms, 500, 400];
            let mut fresh = actor()?;
            fresh.restore_bed_rest(rest, 123).ok_or("bed admission")?;
            let prepared = prepare(Some(&saved), 3, [7; 32], 123).ok_or("prepared food")?;
            restore(&mut fresh, prepared, Default::default(), 123, Some(rest))
                .ok_or("restored bed")?;
            assert_eq!(
                fresh.bed_rest_snapshot(0),
                rest,
                "a stale logout cannot undo durable offline food consumption"
            );
        }
        Ok(())
    }

    #[test]
    fn spell_cooldown_checkpoint_rebases_active_deadlines_and_drops_stairhop()
    -> Result<(), &'static str> {
        use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
        use oteryn_simulation_determinism::SemanticTimeMicros as T;
        let mut live = crate::spell::Cooldowns::default();
        live.spells
            .insert("exura".into(), T::from_micros(5_000_000));
        live.spells
            .insert("expired".into(), T::from_micros(1_000_000));
        live.groups
            .insert("healing".into(), T::from_micros(2_000_000));
        live.groups
            .insert(STAIRHOP_COOLDOWN_KEY.into(), T::from_micros(1_500_000));
        let saved_at = Instant::now();
        let saved = checkpoint_cooldowns(&live, 1_000_000, saved_at).ok_or("checkpoint")?;
        assert_eq!(
            saved,
            vec![
                (
                    "group:healing".to_owned(),
                    saved_at + Duration::from_secs(1)
                ),
                ("spell:exura".to_owned(), saved_at + Duration::from_secs(4)),
            ]
        );
        // Two seconds later on a runtime whose semantic clock reads 9s.
        let restored = prepare_cooldowns(&saved, 9_000_000, saved_at + Duration::from_secs(2))
            .ok_or("prepare")?;
        assert!(restored.groups.is_empty(), "elapsed group cooldown");
        assert_eq!(
            restored.spell_ready_at("exura"),
            Some(T::from_micros(11_000_000))
        );
        let before = saved_at
            .checked_sub(Duration::from_secs(1))
            .ok_or("earlier instant")?;
        assert!(
            prepare_cooldowns(&[("item:x".into(), saved_at)], 0, before).is_none(),
            "an unknown family is refused"
        );
        Ok(())
    }
}
