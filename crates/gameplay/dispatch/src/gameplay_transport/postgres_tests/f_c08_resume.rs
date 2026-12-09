use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_use::ItemUseError;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::item_fence_of;
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionValues, DotElement,
    TickFacts,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

#[test]
fn poison_deadline_disconnect_and_resume_does_not_repeat_the_committed_pulse() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "C08 resume PostgreSQL thread panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c08_resume", true, false).await?;
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        let clock = NativeOwnerClock::new(&owner);
        clock.set(1_000_000);
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        deps.initialize(&owner).await;
        let current = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(current);
        let predecessor = admitted.item_fence.ok_or("predecessor fence")?;

        let occurrence = DecisionOccurrenceId::from_bytes(id(8));
        let periodic = |states: &mut ChannelSpellStates,
                        runtime: &mut crate::foundation::ChannelRuntimeV1,
                        at| {
            states.tick_source_player_conditions(
                runtime,
                actor,
                session,
                occurrence,
                TickFacts::default(),
                SemanticTimeMicros::from_micros(at),
            )
        };
        let (health, after_first) = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("live condition owner")?;
            let health = state.vitals().health;
            let definition = ConditionDefinition::new(
                "oteryn:test.resume.poison",
                1,
                ConditionValues::DamageOverTime {
                    element: DotElement::Poison,
                    total_min: 14,
                    total_max: 14,
                    per_tick: 7,
                    interval_ms: 2_000,
                    delayed: true,
                },
            )
            .ok_or("poison fixture")?;
            let root = GameplayDecisionRoot::from_bytes([8; 32]);
            state
                .conditions
                .apply(
                    &definition,
                    None,
                    ConditionSourceKind::SelfUse,
                    &[],
                    &ApplicationFacts {
                        now: owner.owner_now().get(),
                        base_speed: 220,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: true,
                        decision_root: &root,
                        occurrence,
                    },
                )
                .map_err(debug)?;

            clock.set(3_000_000);
            let first =
                periodic(&mut states, &mut runtime, 3_000_000).ok_or("first poison pulse")?;
            assert_eq!(first.damage, 7);
            let state = states
                .get(&runtime, actor, session)
                .ok_or("player after first pulse")?;
            assert_eq!(state.vitals().health, health - 7);
            (health, state.owned_conditions().clone())
        };

        assert!(owner.save_conditions_at_actor_end(actor, session).await);
        let checkpoint = h
            .root
            .read_character_conditions(&authority, predecessor.character_id)
            .await
            .map_err(debug)?
            .ok_or("checkpoint after first pulse")?;
        owner.states.command_ingress.admit(session);
        let (mut server, client) = tokio::io::duplex(1 << 20);
        drop(client);
        let ended = match serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await {
            ConnectionEnd::AdmittedThenDisconnected(ended)
            | ConnectionEnd::AdmittedThenClosed(ended, _) => ended,
            end => return Err(format!("poison connection end {end:?}").into()),
        };
        assert_eq!(
            owner
                .lose_control_for_cause(ended, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(7)?;
        let resumed = resume_same_session(&owner, session, &token, 10, &[]).await?;
        assert_eq!(resumed.game_session_id, session);
        assert_eq!(resumed.runtime_actor, Some(actor));
        let successor = resumed.item_fence.ok_or("resume fence")?;
        assert_eq!(
            successor.connection_generation.get(),
            predecessor.connection_generation.get() + 1,
        );
        assert_eq!(
            successor.character_lease_generation,
            predecessor.character_lease_generation
        );

        let mut stale = checkpoint.clone();
        stale.conditions = serde_json::json!({"schema": 1, "conditions": []});
        assert!(matches!(
            h.root
                .save_character_conditions(
                    &authority,
                    &h.node,
                    predecessor,
                    *resumed.channel_id.as_bytes(),
                    stale,
                )
                .await,
            Err(ItemUseError::AuthorityRejected)
        ));
        let retained = h
            .root
            .read_character_conditions(&authority, predecessor.character_id)
            .await
            .map_err(debug)?
            .ok_or("checkpoint after stale write")?;
        assert_eq!(retained.conditions, checkpoint.conditions);
        {
            let mut runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            assert!(
                periodic(&mut states, &mut runtime, 3_000_000)
                    .is_none_or(|receipt| receipt.damage == 0 && receipt.ticks.is_empty())
            );
            let state = states
                .get(&runtime, actor, session)
                .ok_or("resumed player")?;
            assert_eq!(state.owned_conditions(), &after_first);
            assert_eq!(state.vitals().health, health - 7);

            clock.set(5_000_000);
            let second =
                periodic(&mut states, &mut runtime, 5_000_000).ok_or("second poison pulse")?;
            assert_eq!(second.damage, 7);
            let state = states
                .get(&runtime, actor, session)
                .ok_or("player after final pulse")?;
            assert_eq!(state.vitals().health, health - 14);
            assert!(state.owned_conditions().instances().is_empty());
        }
        drop(clock);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED poison_deadline_disconnect_and_resume_does_not_repeat_the_committed_pulse"
        );
        Ok(())
    })
}
