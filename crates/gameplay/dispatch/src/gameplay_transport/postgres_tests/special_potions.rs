//! Crystal 201189f8 potions.lua:21-26,36-42,57,62,78-110,141-147.
//! Real USE frames, actual player condition owner, fenced PostgreSQL burn and flask.
use super::special_potions_fixtures::{exchange};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::condition::{ConflictKey, DotElement};
use crate::foundation::{ChannelContentPin, GameSessionId};
use crate::foundation::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionValues,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, decode_use_result, encode_item_use_intent,
};
use std::{future::Future, num::NonZeroU64, time::Duration};

#[test]
fn antidote_potion_postgres_use_cures_poison_flask_cooldown_replay() -> TestResult {
    run_case(7644)
}

#[test]
fn magic_shield_potion_postgres_use_capacity_expiry_requirements_replay() -> TestResult {
    run_case(35563)
}

fn run_case(item: u32) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            scenario(item, "druid", 50).map_err(|error| error.to_string())?;
            if item == 35563 {
                scenario(item, "druid", 13).map_err(|error| error.to_string())?;
                scenario(item, "knight", 50).map_err(|error| error.to_string())?;
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| "special potion thread panicked")??;
    Ok(())
}

async fn inventory_fingerprint(h: &Harness) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id)::text FROM game_item_instances i",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn potion_progress(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE((SELECT progress FROM game_character_achievement_progress WHERE character_id=encode($1,'hex')::uuid AND achievement_key='oteryn:achievement/potion_addict'),0)")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn observe_peer_during_potion_commit<T>(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    potion_use: impl Future<Output = TestResult<T>>,
) -> TestResult<T> {
    let peer_session = GameSessionId::decode(&id(51)).map_err(debug)?;
    let peer = {
        let mut runtime = deps.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(peer_session).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    deps.initialize_player(owner, peer, peer_session).await;
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, peer, peer_session)
            .ok_or("peer state")?;
        assert!(state.restore_wheel_gift(0, owner.owner_now().get()));
        crate::gameplay_transport::pvp_live::lock_mut(&mut states, peer, peer_session);
    }

    // The potion commit checks the active Content pin after reserving the actor.
    // Hold that check in PostgreSQL while reading the peer's cached vitals.
    let mut blocker = h.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:content-activation:' || encode($1::bytea, 'hex')::uuid::text || ':' || encode($2::bytea, 'hex')::uuid::text, 0))")
        .bind(deps.admitted.world_id.as_bytes().as_slice())
        .bind(deps.admitted.channel_id.as_bytes().as_slice())
        .execute(&mut *blocker).await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let observe = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))")
                    .bind(blocker_pid).fetch_one(&h.pool).await?;
                if waiting {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::task::yield_now().await;
            }
        }).await??;
        let observed = tokio::time::timeout(Duration::from_millis(250), async {
            let vitals = owner.observe_actor_vitals(peer, peer_session).await;
            let reserved = deps.runtime.lock().await.actor_spell_reserved(deps.actor);
            (vitals, reserved)
        })
        .await;
        blocker.rollback().await?;
        Ok::<_, Box<dyn std::error::Error>>(observed)
    };
    let (outcome, observed) = tokio::try_join!(potion_use, observe)?;
    assert!(
        matches!(observed, Ok((Some(_), true))),
        "peer vitals must remain readable while the potion waits with its actor reserved"
    );
    Ok(outcome)
}

fn scenario(item: u32, vocation: &'static str, level: u32) -> TestResult {
    run(async move |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "i14_special_potion", true, false).await?;
        eprintln!("PG_MARKER i14-special-potion-start {item}");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let (controller, activation) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, map_pins) = crate::map::boot::tests::bundle_with_item_ids(
            (
                "oteryn:item.tibia.i2854",
                reference("oteryn:item.tibia.i2854").ok_or("bag")?.get() - 1,
            ),
            (
                "oteryn:item.tibia.i2535",
                reference("oteryn:item.tibia.i2535").ok_or("oven")?.get() - 1,
            ),
        );
        let base = crate::map::load(&bytes, &map_pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: map_pins,
                start: crate::map::overlay::TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(activation.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = super::rust_lottery_fixtures::bundle_action_room(
            activation.qualified_room(),
            &map,
            world,
            &cells,
        )?;
        let pin = ChannelContentPin::from_activation(
            world,
            activation.activation_sequence(),
            activation.identity().server_artifact_digest(),
            activation.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (6, 0, 7),
        );
        let deps = Dependencies::with_content(
            pin.clone(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.server_artifact_digest().as_slice())
            .bind(pin.client_artifact_digest().as_slice())
            .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
        }
        let key = format!("oteryn:item.tibia.i{item}");
        super::item_look_fixtures::seed_main_backpack(&h, &[(&key, 5)]).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&deps.room));
        let clock = NativeOwnerClock::new(&owner);
        clock.set(60_000_000);
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let facts = crate::spell::cast::CharacterCastFacts {
                vocation: crate::spell::Vocation::from_key(vocation).ok_or("vocation")?,
                level,
                magic_level: 12,
                max_health: 500,
                max_mana: 1_000,
                max_soul: 100,
            };
            states
                .initialize(
                    &runtime,
                    deps.actor,
                    deps.admitted.game_session_id,
                    facts,
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("potion player state")?;
            let build = crate::durability::character_build::DurableBuildState::new(
                vocation,
                (12, 0),
                [(50, 0); 7],
            )
            .map_err(debug)?;
            let state = states
                .get_mut(&runtime, deps.actor, deps.admitted.game_session_id)
                .ok_or("state")?;
            state.load_owned_build(&build).map_err(debug)?;
            if item == 7644 {
                let decision =
                    oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([9; 32]);
                for (key, element) in [
                    ("oteryn:test.poison", DotElement::Poison),
                    ("oteryn:test.fire", DotElement::Fire),
                ] {
                    let definition = ConditionDefinition::new(
                        key,
                        1,
                        ConditionValues::DamageOverTime {
                            element,
                            total_min: 100,
                            total_max: 100,
                            per_tick: 1,
                            interval_ms: 10_000,
                            delayed: true,
                        },
                    )
                    .ok_or("fixture DOT")?;
                    state
                        .conditions
                        .apply(
                            &definition,
                            None,
                            ConditionSourceKind::SelfUse,
                            &[],
                            &ApplicationFacts {
                                now: owner.owner_now().get(),
                                base_speed: 0,
                                mana_shield_capacity: 0,
                                target_reentry_protected: false,
                                source_reentry_protected: false,
                                target_is_player: true,
                                decision_root: &decision,
                                occurrence:
                                    oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                                        id(90),
                                    ),
                            },
                        )
                        .map_err(debug)?;
                }
            }
        }
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 15, 18])
                .ok_or("potion capabilities")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(NonZeroU64::new(2).ok_or("potion handle")?),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let before = inventory_fingerprint(&h).await?;
        let use_potion = exchange(&owner, admitted, 1, &payload, reference(&key), None);
        let (next, status, result, committed_payload) = if item == 35563 && vocation == "druid" && level >= 14 {
            observe_peer_during_potion_commit(&h, &deps, &owner, use_potion).await?
        } else {
            use_potion.await?
        };
        admitted = next;
        assert_eq!(status, CommandStatus::Accepted);
        if item == 35563 && (level < 14 || vocation == "knight") {
            assert_eq!(
                decode_use_result(&result).map_err(debug)?,
                UseDisposition::RequirementNotMet
            );
            assert_eq!(inventory_fingerprint(&h).await?, before);
            eprintln!("PG_MARKER i14-magic-shield-requirement-refusal {vocation} {level}");
            drop(clock);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        assert_eq!(
            decode_use_result(&result).map_err(debug)?,
            UseDisposition::Committed
        );
        let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(quantity, 4);
        let flasks: i64 = sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i285' AND lifecycle=1")
            .fetch_one(&h.pool).await?;
        assert_eq!(
            flasks,
            i64::from(item == 7644),
            "only antidote returns the donor flask"
        );
        assert_eq!(potion_progress(&h).await?, i64::from(item == 7644));
        let (applied, expires): (String,String) = sqlx::query_as("SELECT applied_owner_micros::text,expires_owner_micros::text FROM game_item_condition_potion_receipts WHERE condition_key=$1")
            .bind(&key).fetch_one(&h.pool).await?;
        let applied: u64 = applied.parse()?;
        let expires: u64 = expires.parse()?;
        let expected_duration_ms = if item == 35563 { 60_000 } else { 0 };
        assert_eq!(expires - applied, expected_duration_ms * 1_000);
        super::cl6_status_fixtures::check_timer(
            &owner,
            deps.actor,
            admitted.game_session_id,
            &key,
            item == 35563,
            expected_duration_ms,
        )
        .await?;
        // Settle the first condition pass at the pinned time before comparing replay.
        owner.root.await_ready().await?;
        let _ = owner
            .tick_spell_periodic_at(deps.actor, admitted.game_session_id, owner.owner_now())
            .await;
        let after_conditions = {
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("used state")?;
            if item == 7644 {
                assert!(
                    state
                        .conditions
                        .get(ConflictKey::Element(DotElement::Poison))
                        .is_none()
                );
                assert!(
                    state
                        .conditions
                        .get(ConflictKey::Element(DotElement::Fire))
                        .is_some()
                );
            } else {
                let shield = state
                    .conditions
                    .get(ConflictKey::ManaShield)
                    .ok_or("shield installed")?;
                assert_eq!(
                    shield.mana_shield(),
                    (764, 764),
                    "min(max mana, 300 + 7.6*50 + 7*12)"
                );
                assert_eq!(shield.remaining_duration_ms(expires), Some(0));
            }
            state.conditions.clone()
        };
        let after = inventory_fingerprint(&h).await?;
        let (next, _, replay, _) =
            exchange(&owner, admitted, 1, &committed_payload, None, None).await?;
        admitted = next;
        assert_eq!(
            decode_use_result(&replay).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(inventory_fingerprint(&h).await?, after);
        assert_eq!(
            potion_progress(&h).await?,
            i64::from(item == 7644),
            "replay cannot advance the donor counter"
        );
        {
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, deps.actor, admitted.game_session_id)
                    .ok_or("replayed state")?
                    .conditions,
                after_conditions,
                "replay neither reapplies nor extends a condition"
            );
        }
        // Place the next framed USE inside the source action delay on the fixture's owner clock.
        clock.set(applied + 100_000);
        let (next, _, exhausted, _) =
            exchange(&owner, admitted, 2, &payload, reference(&key), None).await?;
        admitted = next;
        assert_eq!(
            decode_use_result(&exhausted).map_err(debug)?,
            UseDisposition::Exhausted
        );
        assert_eq!(inventory_fingerprint(&h).await?, after);
        if item == 7644 {
            clock.set(applied + 2_100_000);
            let (_, _, clean_use, _) =
                exchange(&owner, admitted, 3, &payload, reference(&key), None).await?;
            assert_eq!(
                decode_use_result(&clean_use).map_err(debug)?,
                UseDisposition::Committed,
                "the donor permits antidote use even when poison is already absent"
            );
            assert_eq!(potion_progress(&h).await?, 2);
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).fetch_one(&h.pool).await?, 3);
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i285' AND lifecycle=1")
                .fetch_one(&h.pool).await?, 2);
        } else {
            clock.set(expires);
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states
                .tick(
                    &runtime,
                    deps.actor,
                    admitted.game_session_id,
                    owner.owner_now(),
                )
                .ok_or("actual condition owner tick")?;
            assert!(
                states
                    .get(&runtime, deps.actor, admitted.game_session_id)
                    .ok_or("expired owner")?
                    .conditions
                    .get(ConflictKey::ManaShield)
                    .is_none(),
                "the production condition owner expires the shield"
            );
            drop(states);
            drop(runtime);
            assert_eq!(
                inventory_fingerprint(&h).await?,
                after,
                "expiry cannot consume another potion"
            );
        }
        super::cl6_status_fixtures::check_timer(
            &owner,
            deps.actor,
            admitted.game_session_id,
            &key,
            false,
            expected_duration_ms,
        )
        .await?;
        eprintln!("PG_MARKER i14-special-potion-effect-burn-flask-replay-cooldown {item}");
        drop(clock);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
