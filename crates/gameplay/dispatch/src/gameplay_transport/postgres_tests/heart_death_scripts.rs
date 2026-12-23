//! The Heart of Destruction forms through the real owner: the native think in the qualified
//! room, then the recorded death of the charged form through `prepare_source_death_head`.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, ExactActorRef, MovementLocalPosition, OwnerDamageCommand,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[derive(Clone, Copy)]
struct Form {
    slug: &'static str,
    room: PinnedActivitySourceRoom,
    origin: (i32, i32),
    boss: &'static str,
    boss_at: (i32, i32),
    charged: &'static str,
    /// The boss health before its first threshold and of the boss which returns.
    health: fn(i64) -> (i64, i64),
}

fn at((x, y): (i32, i32)) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor: 14 }
}

fn living(runtime: &ChannelRuntimeV1, key: &str) -> Vec<ExactActorRef> {
    runtime
        .source_registered_creature_census()
        .into_iter()
        .flatten()
        .map(|(actor, _)| actor)
        .filter(|&actor| {
            runtime.contains_live_creature(actor)
                && runtime.matches_live_creature_identity(actor, key.as_bytes())
        })
        .collect()
}

fn charged_death_case(form: Form) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let mut deps = Dependencies::new()?;
                let (controller, pin) =
                    super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                        deps.admitted.world_id,
                        "content-1",
                    )?;
                let active = controller.active().ok_or("native activation")?;
                let native = active.native_gameplay().ok_or("native gameplay")?;
                let source = active
                    .qualify_activity_source_room(pin.qualified_room(), form.room)
                    .map_err(debug)?;
                let room = crate::gameplay_transport::activity_runtime::source_bundle::qualify(
                    &source,
                    form.room,
                    active,
                    deps.admitted.world_id,
                    deps.admitted.channel_id,
                )
                .map_err(|_| "exact source Bundle")?;
                let cells = room.movement_cells().clone();
                deps.room = pin.qualified_room().clone();
                deps.combat_room = Some(room.clone());
                let origin = at(form.origin);
                let content = ChannelContentPin::from_activation(
                    deps.admitted.world_id,
                    1,
                    active.identity().server_artifact_digest(),
                    active.identity().client_artifact_digest(),
                    room.frame_binding().digest(),
                    room.map_revision_digest(),
                    (origin.x, origin.y, origin.floor),
                );
                let h = Harness::create_with_admission_seed(
                    admin,
                    &format!("t15_death_{}", form.slug),
                    false,
                    false,
                )
                .await?;
                super::reset();
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                    deps.admitted.world_id,
                    deps.admitted.channel_id,
                    crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                    1,
                    1,
                    1,
                    "runtime-scope-assignment:1",
                    32,
                    content,
                )
                .map_err(debug)?;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                let reservation = runtime
                    .reserve_fresh_session(deps.admitted.game_session_id)
                    .map_err(debug)?;
                deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        deps.actor,
                        deps.admitted.game_session_id,
                        crate::foundation::CharacterLease::new(
                            crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                            2,
                        )
                        .map_err(debug)?,
                    )
                    .map_err(debug)?;
                runtime
                    .initialize_pinned_test_position(deps.actor, origin)
                    .map_err(debug)?;
                let boss = runtime
                    .spawn_arena_opponent(form.boss, at(form.boss_at), |_, _| Some(true))
                    .map_err(debug)?;
                let maximum = runtime
                    .companion_policy(form.boss)
                    .map_err(debug)?
                    .maximum_health;
                let (injured, returned) = (form.health)(maximum);
                runtime
                    .set_test_creature_health(boss, injured)
                    .map_err(debug)?;
                deps.admitted.runtime_actor = Some(deps.actor);
                deps.runtime = tokio::sync::Mutex::new(runtime);
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(active);
                owner.movement_cells = (&cells).into();
                {
                    let runtime = owner.runtime.lock().await;
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .initialize(
                            &runtime,
                            deps.actor,
                            deps.admitted.game_session_id,
                            crate::spell::cast::CharacterCastFacts {
                                max_health: oteryn_protocol_oteryn::actor_spell::MAX_VITAL_POOL,
                                ..crate::gameplay_transport::actor_spell::tests::FACTS
                            },
                            (0, 0),
                            owner.owner_now(),
                        )
                        .ok_or("player spell state")?;
                }
                owner.clock_origin -= std::time::Duration::from_secs(10);

                let mut charged = None;
                for _ in 0..128 {
                    owner.drain_monster_melee().await;
                    charged = living(&*owner.runtime.lock().await, form.charged)
                        .first()
                        .copied();
                    if charged.is_some() {
                        break;
                    }
                    owner.clock_origin -= std::time::Duration::from_secs(2);
                }
                let charged = charged.ok_or("the native think did not transform the boss")?;
                {
                    let death_us = owner.owner_now().get();
                    let mut runtime = owner.runtime.lock().await;
                    assert!(!runtime.contains_live_creature(boss), "the boss left");
                    let damage = runtime
                        .companion_policy(form.charged)
                        .map_err(debug)?
                        .maximum_health;
                    let hit = runtime
                        .borrow_exact_actor_commit_at_us(death_us)
                        .commit_damage(
                            charged,
                            OwnerDamageCommand {
                                target: form.charged.as_bytes(),
                                occurrence: b"charged-death",
                                binding: b"charged-death\0current",
                                damage,
                            },
                        )
                        .map_err(debug)?;
                    assert_eq!(hit.health_after, 0);
                }

                let mut born = None;
                for _ in 0..128 {
                    owner.clock_origin -= std::time::Duration::from_secs(2);
                    owner.drain_monster_melee().await;
                    let runtime = owner.runtime.lock().await;
                    born = living(&runtime, form.boss).first().copied();
                    if let Some(actor) = born {
                        let snapshot = runtime.companion_snapshot(actor).map_err(debug)?;
                        assert_eq!(snapshot.health, returned);
                        let position =
                            runtime.read_movement_actor_position(actor).map_err(debug)?;
                        assert_eq!(position.position(), at(form.boss_at), "the donor tile");
                        break;
                    }
                }
                assert!(born.is_some(), "the recorded death brings the boss back");
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "heart death script thread panicked")??;
    Ok(())
}

#[test]
fn a_charged_anomaly_death_returns_a_weaker_anomaly_postgres() -> TestResult {
    charged_death_case(Form {
        slug: "anomaly",
        room: PinnedActivitySourceRoom::CallbackAnomaly,
        origin: (32271, 31255),
        boss: "oteryn:creature.anomaly",
        boss_at: (32271, 31249),
        charged: "oteryn:creature.charged_anomaly",
        health: |maximum| (maximum * 3 / 4, maximum - 72_500),
    })
}

#[test]
fn a_charging_outburst_death_returns_the_outburst_postgres() -> TestResult {
    charged_death_case(Form {
        slug: "outburst",
        room: PinnedActivitySourceRoom::CallbackOutburst,
        origin: (32234, 31292),
        boss: "oteryn:creature.outburst",
        boss_at: (32234, 31285),
        charged: "oteryn:creature.charging_outburst",
        health: |_| (232_000, 232_000),
    })
}
