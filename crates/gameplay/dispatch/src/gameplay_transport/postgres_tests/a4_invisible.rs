//! A4/C17b: production spell completion under real Character and Content fences.
use super::death_ml_loss_composed_fixtures::{
    current_fence, production_generation_with_cosmetics, production_generation_with_source,
};
use super::fixture::{Harness, debug, id, run};
use super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{
    ChannelContentPin, CharacterId, CharacterLease, GameSessionId, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::{AutoWalkTarget, connection::FreshAdmissionAuthority};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_domain::domain::condition::ConflictKey;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::creature_push::{CreaturePushDisposition, CreaturePushIntent};
use oteryn_protocol_oteryn::world_spatial::StepDisposition;

#[path = "client_e2e/c17b.rs"]
mod c17b;

#[test]
fn a4_invisible_postgres_real_dispatch() -> TestResult {
    invisibility_case::<false>(false)
}

#[test]
fn a4_invisible_postgres_other_player_cannot_see_or_target_caster() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    invisibility_case::<true>(false)
}

#[test]
fn a4_invisible_postgres_other_player_cannot_see_status_on_nologout_tile() -> TestResult {
    invisibility_case_on_tile::<true>(false, true)
}

fn invisibility_case<const WITH_OBSERVER: bool>(client: bool) -> TestResult {
    invisibility_case_on_tile::<WITH_OBSERVER>(client, false)
}

fn invisibility_case_on_tile<const WITH_OBSERVER: bool>(client: bool, no_logout: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_with_stack("a4-invisible", 256 << 20, move || {
        run(async |admin| {
            let h = if WITH_OBSERVER {
                Harness::create_appearance(admin, "a4_invisible").await?
            } else {
                Harness::create_with_admission_seed(admin, "a4_invisible", true, false).await?
            };
            prepare_current_session(&h).await?;
            if WITH_OBSERVER {
                h.seed_appearance_observer().await?;
                super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(&h).await?;
            }
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let source = include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            );
            let flagged_source;
            let source: &[u8] = if no_logout {
                let mut document: serde_json::Value = serde_json::from_slice(source)?;
                let tile = document["tiles"]
                    .as_array_mut()
                    .and_then(|tiles| {
                        tiles.iter_mut().find(|tile| {
                            tile["native_position"] == serde_json::json!([2, 11, -7])
                        })
                    })
                    .ok_or("caster source tile")?;
                let flags = tile["otbm_flags"].as_u64().ok_or("caster tile flags")?;
                tile["otbm_flags"] = serde_json::json!(flags | 8);
                flagged_source = serde_json::to_vec(&document)?;
                &flagged_source
            } else {
                source
            };
            let (controller, pin) = if WITH_OBSERVER {
                let mut cosmetics = crate::content::native_gameplay::test_support::cosmetics_fixture::cosmetics_test_packet();
                cosmetics["authoring"]["document"]["content_revision"] = "content-1".into();
                production_generation_with_cosmetics(
                    world, "content-1", Some(source), serde_json::to_vec(&cosmetics)?,
                )?
            } else {
                production_generation_with_source(world, "content-1", Some(source))?
            };
            let active = controller.active().ok_or("active")?;
            let native = active.native_gameplay().ok_or("native")?;
            let room = pin.qualified_room();
            let cp = ChannelContentPin::from_activation(
                world,
                1,
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                room.map_revision_digest(),
                (2, 11, -7),
            );
            let mut deps = Dependencies::with_content_and_capacity(
                cp.clone(),
                room.clone(),
                native.spell_book().clone(),
                if WITH_OBSERVER { 3 } else { 2 },
            )?;
            let (actor, session) = (deps.actor, deps.admitted.game_session_id);
            {
                let mut runtime = deps.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        actor,
                        session,
                        CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                            .map_err(debug)?,
                    )
                    .map_err(debug)?;
                runtime
                    .install_companion_policies(native.policies().clone())
                    .map_err(debug)?;
                runtime
                    .realize_native_qualification_spawn(
                        cp,
                        "oteryn:creature.rat",
                        MovementLocalPosition {
                            x: -2,
                            y: 11,
                            floor: -7,
                        },
                    )
                    .map_err(debug)?;
            }
            let (consumer, clock, _activation, _) = purchase_fixture::current(id(40));
            let premium =
                SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(h.root.clone()));
            deps.combat_room = Some(room.clone());
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), session);
            let formula = native.training_formula().ok_or("training")?;
            let build =
                convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                        cause: BuildCause::VocationChoice,
                        before: DurableBuildState::default(),
                        after: build.clone(),
                        pruned_stance: None,
                    },
                    formula,
                )
                .await
                .map_err(debug)?;
            let CastFactsLoad::Ready { facts, .. } = load_character_cast_facts(
                &h.root,
                &authority,
                current_fence(&owner, session).await?.character_id,
            )
            .await
            else {
                return Err("durable caster facts".into());
            };
            assert_eq!(facts.level, 50);
            {
                let runtime = deps.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                    .ok_or("caster")?;
                assert!(states.load_owned_build(&runtime, actor, session, &build));
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .enable_owned_training(&build, formula)
                    .map_err(debug)?;
            }
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
            if WITH_OBSERVER {
                // A forced step on source ground reads the pushed player's persisted equipment.
                sqlx::query(
                    "INSERT INTO game_character_equipment_state(character_id,revision)
                     VALUES(encode($1,'hex')::uuid,1)",
                )
                .bind(id(101).as_slice())
                .execute(&h.pool)
                .await?;
            }
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
            let spell = (1..=u32::try_from(native.spell_book().source_len())?)
                .filter_map(std::num::NonZeroU32::new)
                .find(|i| {
                    native
                        .spell_book()
                        .indexed(*i)
                        .is_some_and(|s| s.name.eq_ignore_ascii_case("Invisibility"))
                })
                .ok_or("spell index")?;
            owner.clock_origin -= std::time::Duration::from_secs(10);
            owner.drain_monster_melee().await;
            let rat = deps.runtime.lock().await.visible_entities().creatures[0].actor;
            {
                let states = owner.states.spell_states.lock().await;
                let ai = states
                    .monster_melee
                    .creature_ai
                    .state(rat)
                    .ok_or("rat AI")?;
                assert_eq!(ai.target(), Some(actor));
            }
            let observer = if WITH_OBSERVER {
                Some(
                    super::appearance_change_postgres_fixtures::observer_visibility_tests::initialize(
                        &deps, &owner,
                    )
                    .await?,
                )
            } else {
                None
            };
            let status_view = if let Some(observer) = observer {
                use crate::gameplay_transport::{
                    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
                    connection::{prime_player_status_clock, regression_player_status},
                    world_spatial::{EntityRef, SessionVisibility},
                };
                use oteryn_protocol_oteryn::zones_nologout::{PlayerPresence, PlayerStatus};

                prime_player_status_clock(&owner, deps.admitted);
                let mut reader = deps.admitted;
                reader.runtime_actor = Some(observer);
                reader.game_session_id = GameSessionId::decode(&id(110)).map_err(debug)?;
                reader.continuity.selected_capabilities =
                    SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 600])
                        .ok_or("player status capability")?;
                let target = EntityRef {
                    identity: actor.placement_identity(),
                    generation: actor.actor_local_generation(),
                };
                let channel = owner
                    .observe_visible_entities(observer)
                    .await
                    .ok_or("visible caster")?;
                let mut view = SessionVisibility::default();
                view.snapshot(&channel, &mut |_| Ok(())).map_err(debug)?;
                let visible = regression_player_status(&owner, reader, target, &view)
                    .await
                    .and_then(|bytes| PlayerStatus::decode(&bytes))
                    .ok_or("visible player status")?;
                assert_eq!(visible.presence, PlayerPresence::Online);
                assert_eq!(
                    visible.no_logout, no_logout,
                    "visible status reflects the pinned caster tile"
                );
                let caster_at = deps.runtime.lock().await.read_actor_position(actor).map_err(debug)?;
                let at = caster_at.position();
                super::autowalk_fixtures::place(
                    &owner,
                    reader,
                    MovementLocalPosition { x: at.x - 2, ..at },
                )
                .await?;
                let mut follow = owner
                    .item_walk_route(observer, reader.game_session_id, AutoWalkTarget::Follow(target))
                    .await
                    .map_err(|_| "path to visible caster")?
                    .ok_or("visible caster can be followed")?;
                assert_eq!(follow.follow, Some((actor, caster_at)));
                let direction = follow.steps.pop_front().ok_or("queued follow step")?;
                Some((reader, target, view, follow, direction))
            } else {
                None
            };
            if client {
                use crate::gameplay_transport::connection::FirstEntryOutcome;
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.item_fence = Some(current_fence(&owner, session).await?.item_fence());
                let paid = c17b::exercise(&owner, admitted, spell).await?;
                let costs: Vec<(i64, i64)> = sqlx::query_as(
                    "SELECT (convert_from(cost,'UTF8')::jsonb->>'mana_before')::bigint,
                            (convert_from(cost,'UTF8')::jsonb->>'mana_after')::bigint
                     FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid",
                ).bind(session.as_bytes().as_slice()).fetch_all(&h.pool).await?;
                assert_eq!(costs, [(i64::from(paid.0), i64::from(paid.1))]);
                eprintln!("POSTGRES_CASE_COMPLETED client_e2e_c17b_invisibility_appears_in_conditions_and_cannot_be_recast");
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let outcome = owner
                .cast_spell_completion(
                    actor,
                    session,
                    1,
                    SpellCastIntent {
                        spell,
                        target: SpellTarget::None,
                        aim_at_target: false,
                    },
                )
                .await
                .ok_or("terminal spell completion")?;
            assert_eq!(
                outcome.disposition,
                SpellCastDisposition::Cast,
                "C17b donor Invisible must cast"
            );
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let conditions = &states
                .get(&runtime, actor, session)
                .ok_or("caster")?
                .conditions;
            let instance = conditions
                .get(ConflictKey::Invisible)
                .ok_or("invisibility condition")?;
            let start = instance.started_at();
            assert!(conditions.invisible_at(start + 199_999_999));
            assert!(!conditions.invisible_at(start + 200_000_000));
            drop(states);
            drop(runtime);
            if let Some((reader, target, view, follow, direction)) = status_view {
                assert!(
                    crate::gameplay_transport::connection::regression_player_status(
                        &owner, reader, target, &view,
                    )
                    .await
                    .is_none(),
                    "a published incarnation cannot reveal a newly invisible player's status",
                );
                let follower = reader.runtime_actor.ok_or("follower")?;
                let observer_session = reader.game_session_id;
                let can_follow = owner
                    .item_walk_route(follower, observer_session, AutoWalkTarget::Follow(target))
                    .await
                    .map_err(|_| "hidden target must be absent from the route lookup")?
                    .is_some();
                let (step, duration, current) = owner
                    .item_walk_step(follower, observer_session, follow.expected, direction, follow.follow)
                    .await;
                let after_follow = deps.runtime.lock().await.read_actor_position(follower).map_err(debug)?;
                let caster_at = deps.runtime.lock().await.read_actor_position(actor).map_err(debug)?;
                let at = caster_at.position();
                super::autowalk_fixtures::place(
                    &owner,
                    reader,
                    MovementLocalPosition { x: at.x - 1, ..at },
                )
                .await?;
                let destination = {
                    let runtime = deps.runtime.lock().await;
                    owner
                        .wire_observation(&runtime, MovementLocalPosition { x: at.x + 1, ..at })
                        .ok_or("adjacent push destination")?
                        .actor_position
                };
                let push = owner
                    .push_creature(follower, observer_session, CreaturePushIntent { target, destination })
                    .await;
                assert_eq!(
                    (can_follow, step.disposition, duration, current, after_follow, push),
                    (false, StepDisposition::Rejected, None, None, follow.expected, CreaturePushDisposition::NotPossible),
                    "invisibility removes the published target from new FOLLOW, queued FOLLOW and PUSH",
                );
                assert_eq!(
                    deps.runtime.lock().await.read_actor_position(actor).map_err(debug)?,
                    caster_at,
                    "the hidden caster's position must not change",
                );

                let landing = MovementLocalPosition { x: at.x - 2, ..at };
                let destination = {
                    let runtime = deps.runtime.lock().await;
                    owner
                        .wire_observation(&runtime, landing)
                        .ok_or("visible player's push destination")?
                        .actor_position
                };
                let push = owner
                    .push_creature(actor, session, CreaturePushIntent {
                        target: oteryn_protocol_oteryn::appearance::EntityRef {
                            identity: follower.placement_identity(),
                            generation: follower.actor_local_generation(),
                        },
                        destination,
                    })
                    .await;
                assert_eq!(
                    push,
                    CreaturePushDisposition::Moved,
                    "an invisible pusher can see and push a visible player",
                );
                assert_eq!(
                    deps.runtime.lock().await.read_actor_position(follower).map_err(debug)?.position(),
                    landing,
                );
            }
            if let Some(observer) = observer {
                // SRV6 owner difference: unlike Crystal player.cpp:1383-1396,
                // another player must receive no invisible player entity.
                let channel = owner
                    .observe_visible_entities(observer)
                    .await
                    .ok_or("observer visibility")?;
                let snapshot =
                    crate::gameplay_transport::world_spatial::SessionVisibility::default()
                        .snapshot(&channel, &mut |_| Ok(()))
                        .map_err(debug)?;
                let (_, bytes) =
                    crate::gameplay_transport::world_spatial::encode_visibility_snapshot(
                        &[6],
                        &snapshot,
                    )
                    .map_err(debug)?;
                let received = oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_snapshot(&bytes).map_err(debug)?;
                assert!(
                    !received.entities.iter().any(|entity| entity.entity.identity
                        == actor.placement_identity()
                        && entity.entity.generation == actor.actor_local_generation()),
                    "the spectator must not receive the invisible player entity"
                );
                let entity = oteryn_protocol_oteryn::appearance::EntityRef {
                    identity: actor.placement_identity(),
                    generation: actor.actor_local_generation(),
                };
                let observer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
                assert!(owner.appearance_available());
                let own = owner
                    .appearance_observation_projected(actor, session, true, vec![entity])
                    .await
                    .ok_or("own invisible appearance")?;
                assert!(matches!(
                    own.bindings[0].look,
                    oteryn_protocol_oteryn::appearance::Look::Outfit { .. }
                ));
                let projected = owner
                    .appearance_observation_projected(
                        observer,
                        observer_session,
                        true,
                        vec![entity],
                    )
                    .await
                    .ok_or("invisible appearance projection")?;
                assert!(
                    projected.bindings.is_empty(),
                    "invisible appearance must not leak to another player"
                );
                let legacy = owner
                    .appearance_observation_projected(
                        observer,
                        observer_session,
                        false,
                        vec![entity],
                    )
                    .await
                    .ok_or("legacy invisible appearance projection")?;
                assert!(
                    legacy.bindings.is_empty(),
                    "visibility is independent of empty-outfit capability"
                );
                assert_eq!(
                    owner
                        .attack_target(observer, observer_session, 2, Some(entity))
                        .await,
                    oteryn_protocol_oteryn::attack::AttackIntentDisposition::TargetNotVisible,
                    "a known entity reference cannot bypass invisibility"
                );
            }
            owner.clock_origin -= std::time::Duration::from_secs(2);
            owner.drain_monster_melee().await;
            {
                let states = owner.states.spell_states.lock().await;
                let ai = states
                    .monster_melee
                    .creature_ai
                    .state(rat)
                    .ok_or("rat AI")?;
                if WITH_OBSERVER {
                    assert_ne!(
                        ai.target(),
                        Some(actor),
                        "the rat drops the invisible caster"
                    );
                } else {
                    assert_eq!(
                        ai.target(),
                        None,
                        "a rat without sense_invisible loses the caster"
                    );
                }
            }
            if let Some(observer) = observer {
                owner.clock_origin -= std::time::Duration::from_secs(199);
                let restored = owner
                    .appearance_observation_projected(
                        observer,
                        GameSessionId::decode(&id(110)).map_err(debug)?,
                        true,
                        vec![oteryn_protocol_oteryn::appearance::EntityRef {
                            identity: actor.placement_identity(),
                            generation: actor.actor_local_generation(),
                        }],
                    )
                    .await
                    .ok_or("expired invisibility appearance projection")?;
                assert!(matches!(
                    restored.bindings[0].look,
                    oteryn_protocol_oteryn::appearance::Look::Outfit { .. }
                ));
                let visible = owner
                    .observe_visible_entities(observer)
                    .await
                    .ok_or("restored entities")?;
                let snapshot =
                    crate::gameplay_transport::world_spatial::SessionVisibility::default()
                        .snapshot(&visible, &mut |_| Ok(()))
                        .map_err(debug)?;
                let (_, bytes) =
                    crate::gameplay_transport::world_spatial::encode_visibility_snapshot(
                        &[6],
                        &snapshot,
                    )
                    .map_err(debug)?;
                let received = oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_snapshot(&bytes).map_err(debug)?;
                assert!(
                    received
                        .entities
                        .iter()
                        .any(|entity| entity.entity.identity == actor.placement_identity())
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
