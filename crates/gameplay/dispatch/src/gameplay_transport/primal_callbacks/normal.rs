//! Private continuation of the original Primal source/native owner turn.
use super::*;
#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::primal_callbacks::normal::PendingNormalPrimal;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_callbacks::normal::source_snapshot_or_skip;

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn finish_primal_normal_source(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), DurabilityError> {
        self.quests().finish_primal_normal_source(permit).await
    }
}

#[cfg(test)]
mod lifecycle_controls {
    use super::*;
    use crate::content::channel_content_pin::ChannelContentPin;
    use crate::content::creature_policy::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
    };
    use crate::foundation::{ChannelId, NodeId, WorldId};
    use oteryn_gameplay_entities::OwnerDamageCommand;
    type TestResult<T = ()> = Result<T, String>;
    fn id(seed: u8) -> [u8; 16] {
        let mut id = [seed; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    }
    // This is the ordinary carrier's lifecycle fixture, NOT a native Primal
    // source/Room/Event proof. Production source qualification stays outside
    // this private DATA classifier and is exercised by the real PG caller.
    fn runtime(scope: u8) -> TestResult<(ChannelRuntimeV1, ExactActorRef)> {
        let world = WorldId::decode(&id(1)).map_err(|error| format!("world: {error:?}"))?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            [1; 32],
            [2; 32],
            [3; 32],
            [4; 32],
            (0, 0, 0),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(scope)).map_err(|error| format!("scope: {error:?}"))?,
            NodeId::decode(&id(3)).map_err(|error| format!("node: {error:?}"))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            pin,
        )
        .map_err(|error| format!("runtime: {error:?}"))?;
        let policies = CompiledCreaturePolicies::from_active_artifact(
            runtime.content_pin().server_artifact_digest(),
            vec![CompiledCreaturePolicy {
                definition_key: "fixture:source-lifecycle".into(),
                definition_revision: "fixture:1".into(),
                display_name: "lifecycle fixture".into(),
                maximum_health: 20,
                forge_difficulty: None,
                base_speed: 110,
                outfit_look_type: 21,
                object_look_type: None,
                summonable: false,
                convinceable: false,
                mana_cost: None,
                is_familiar: false,
                condition_immunities: vec![],
                defense: Some(1),
                armor: Some(1),
                mitigation: None,
                resistances: vec![],
                damage_immunities: vec![],
                healing_from_damage: vec![],
                preferred_distance: Some(1),
                reward_boss: Some(false),
                blocked_by_nearby_players: false,
                flags: CreatureFlags {
                    attackable: true,
                    illusionable: false,
                    health_hidden: false,
                },
            }],
        )
        .map_err(|error| format!("fixture policy: {error:?}"))?;
        runtime
            .install_companion_policies(policies)
            .map_err(|error| format!("install: {error:?}"))?;
        let actor = runtime
            .admit_pinned_monster_lab_creature(
                MovementLocalPosition {
                    x: 100,
                    y: 100,
                    floor: 0,
                },
                "fixture:source-lifecycle",
                20,
            )
            .map_err(|error| format!("actor: {error:?}"))?;
        runtime
            .install_creature_policy(actor, "fixture:source-lifecycle")
            .map_err(|error| format!("policy: {error:?}"))?;
        Ok((runtime, actor))
    }
    fn pending(runtime: &mut ChannelRuntimeV1) -> TestResult<Arc<PendingNormalPrimal>> {
        let mut table = crate::ai_think::CreatureAiTable::default();
        let batch = table
            .reserve_current_thinks(runtime, 0)
            .ok_or("actual empty owner reservation")?;
        PendingNormalPrimal::prepare(batch).map_err(|_| "retained owner batch".into())
    }
    #[test]
    fn cancelled_private_phase_treats_actual_hp0_and_retirement_as_known_no_fresh_think()
    -> TestResult {
        use std::future::Future;
        let (mut runtime, actor) = runtime(2)?;
        let phase = pending(&mut runtime)?;
        let mut canonical = PrimalCallbacks {
            normal: Some(Arc::clone(&phase)),
            ..PrimalCallbacks::default()
        };
        assert!(
            source_snapshot_or_skip(&runtime, actor, &phase)
                .map_err(|_| "live source snapshot")?
                .is_some()
        );
        assert!(!phase.source_known());
        let retained = Arc::clone(&phase);
        let mut cancelled = Box::pin(async move {
            let _lease = retained;
            std::future::pending::<()>().await;
        });
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(matches!(
            cancelled.as_mut().poll(&mut context),
            std::task::Poll::Pending
        ));
        assert_eq!(Arc::strong_count(&phase), 3);
        drop(cancelled);
        assert_eq!(Arc::strong_count(&phase), 2);
        let hit = runtime
            .borrow_exact_actor_commit_at_us(1000)
            .commit_damage(
                actor,
                OwnerDamageCommand {
                    target: b"fixture:source-lifecycle",
                    occurrence: b"lifecycle-actual-lethal",
                    binding: b"lifecycle-actual-lethal\0source-lifecycle",
                    damage: 20,
                },
            )
            .map_err(|error| format!("actual lethal: {error:?}"))?;
        assert_eq!(hit.health_after, 0);
        assert!(
            source_snapshot_or_skip(&runtime, actor, &phase)
                .map_err(|_| "actual HP0 classification")?
                .is_none()
        );
        assert!(phase.source_known());
        assert!(
            !phase.ai_known(),
            "source no-op cannot wholesale-complete original native batch"
        );
        assert!(
            !phase.source_ready(),
            "retained due callbacks still have independent work"
        );
        assert_eq!(phase.batch().observed_at_us(), 0);
        assert!(Arc::ptr_eq(
            &canonical
                .normal_pending()
                .ok_or("canonical original phase")?,
            &phase
        ));
        assert!(
            canonical.complete_normal(&phase).is_err(),
            "known source no-op cannot clear an unfinished original AI reservation"
        );
        let retired = pending(&mut runtime)?;
        runtime
            .remove_arena_opponent(actor)
            .map_err(|error| format!("retire: {error:?}"))?;
        assert!(
            source_snapshot_or_skip(&runtime, actor, &retired)
                .map_err(|_| "retired incarnation")?
                .is_none()
        );
        assert!(retired.source_known());
        assert!(!retired.ai_known());
        Ok(())
    }
    #[test]
    fn private_phase_never_turns_wrong_scope_or_retired_owner_into_known_empty() -> TestResult {
        let (mut first, actor) = runtime(2)?;
        let (other, _) = runtime(5)?;
        let phase = pending(&mut first)?;
        assert!(source_snapshot_or_skip(&other, actor, &phase).is_err());
        assert!(!phase.source_known());
        first.retire_owner_cycle();
        assert!(source_snapshot_or_skip(&first, actor, &phase).is_err());
        assert!(!phase.source_known());
        Ok(())
    }
}
