use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{CommandId, CommandRef, GameSessionId, OwnerDamageCommand};
use crate::gameplay_transport::{
    encounter_phases,
    kill_reward::{DrainOutcome, KillSink, record_creature_kill},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

#[test]
fn new_frontier_mortal_combat_two_players_complete_and_claim() -> TestResult {
    run_arena(false)
}

#[test]
fn new_frontier_mortal_combat_timeout_ejects_and_releases_room() -> TestResult {
    run_arena(true)
}

fn run_arena(timeout: bool) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("new-frontier-mortal-combat", move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(arena(admin, timeout))
    })
}

fn arena_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{ExpectedTeleport, NativeCrop, native_scene};
    macro_rules! crop {
        ($floor:literal, $file:literal, $bounds:expr, $start:expr) => {
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/",
                    $file
                )),
                region: ($floor, 129, 121),
                bounds: $bounds,
                start: $start,
                expected: Vec::new(),
            }
        };
    }
    native_scene(
        native,
        vec![
            crop!(
                2,
                "region-z02-x129-y121.b3",
                (33048, 31013, 33083, 31019),
                (start.x, start.y)
            ),
            crop!(
                2,
                "region-z02-x129-y121.b3",
                (33077, 31021, 33079, 31024),
                (33078, 31023)
            ),
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z12-x129-y123.b3"
                )),
                region: (12, 129, 123),
                bounds: (33024, 31538, 33025, 31540),
                start: (33024, 31538),
                expected: Vec::new(),
            },
            crop!(
                3,
                "region-z03-x129-y121.b3",
                (33053, 31024, 33074, 31045),
                (33059, 31032)
            ),
            crop!(
                7,
                "region-z07-x129-y121.b3",
                (33052, 31019, 33064, 31031),
                (33062, 31029)
            ),
        ],
        &[ExpectedTeleport {
            position: (33062, 31020, 7),
            ordinal: 1,
            destination: (33080, 31022, 2),
        }],
    )
}

async fn arena(admin: String, timeout: bool) -> TestResult {
    use super::qengine_outfit_stories_fixtures::seed_production_progression_context;
    use crate::gameplay_transport::encounter_phases::sequence::local;
    let callbacks = world_callbacks::load()?;
    let lever = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-callback/new-frontier-mortal-combat")
        .ok_or("arena callback")?;
    let room = lever.effects.encounter.as_ref().ok_or("arena room")?;
    let sequence = room.sequence.as_ref().ok_or("arena sequence")?;
    let rule = oteryn_gameplay_quests::quest::source_deaths::rule(&sequence.death_transition)
        .ok_or("arena death")?;
    let address = lever.selector.position.ok_or("arena lever position")?;
    let start = room.players[0].from;
    let h = Harness::create_with_admission_seed(admin, "frontier_arena", true, false).await?;
    prepare_current_session(&h).await?;
    h.seed_appearance_observer().await?;
    super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let initial = Dependencies::new()?;
    let world_id = initial.admitted.world_id;
    let channel = initial.admitted.channel_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = arena_world(native, start)?;
    let template = activated.qualified_room();
    let cells = world
        .movement_cells(template.movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        world.frame_binding_digest(world_id),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let arena_room = template
        .bundle_view(
            cells.clone(),
            pin.frame_binding_digest(),
            pin.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )
        .ok_or("qualified arena crop")?;
    let capacity = room.monsters.len()
        + sequence
            .waves
            .iter()
            .map(|wave| wave.monsters.len())
            .sum::<usize>()
        + room.players.len()
        + 2;
    let mut deps = Dependencies::with_content_and_capacity(
        pin.clone(),
        arena_room.clone(),
        crate::spell::SpellBook::new(vec![]).map_err(debug)?,
        capacity,
    )?;
    deps.combat_room = Some(arena_room.clone());
    // The New Frontier is a Premium quest: the writer refuses the victory of a fighter whose
    // account (40 and the observer's 100) holds no current entitlement.
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    let (_, _, _, peer_premium) = purchase_fixture::current(id(100));
    consumer.prove_for_test(peer_premium);
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(&h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&arena_room), Some(&arena_room));
    owner.movement_cells = (&cells).into();
    owner.active_generation = Some(generation);
    let quests = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&quests)?.content,
        )
        .ok_or("quest log bounds")?,
    );
    owner.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(world_id.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(world_id.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    let first = deps.actor;
    let session = deps.admitted.game_session_id;
    let peer = GameSessionId::decode(&id(110)).map_err(debug)?;
    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    let first_lease = store
        .current_session_at(session)
        .await?
        .0
        .current_character_lease();
    let second_lease = store
        .current_session_at(peer)
        .await?
        .0
        .current_character_lease();
    let first_fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("first fence")?;
    let peer_fence = owner
        .current_quest_fence(peer)
        .await
        .map_err(debug)?
        .ok_or("peer fence")?;
    let questline = &rule.effects[0].track;
    let permission = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let authored = permission
        .catalogue()
        .authored_bindings()
        .ok_or("authored bindings")?;
    let permission_stage = authored
        .quests
        .iter()
        .find(|quest| quest.quest == lever.quest)
        .and_then(|quest| {
            quest
                .stages
                .iter()
                .find(|stage| stage.key == "arena-permission")
        })
        .ok_or("permission stage")?;
    let oteryn_gameplay_quests::quest::authored_bindings::Trigger::NpcDialogue { callback, .. } =
        &permission_stage.trigger
    else {
        return Err("permission trigger".into());
    };
    let eligible = callback
        .storage
        .iter()
        .find(|state| &state.track == questline)
        .ok_or("permission track")?
        .set;
    for (active, fence) in [(session, first_fence), (peer, peer_fence)] {
        seed_production_progression_context(&h, &owner, active).await?;
        let mut import = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *import)
            .await?;
        sqlx::query(include_str!(
            "../../../../../../apps/game-server/tests/support/advanced_character_fixture.sql"
        ))
        .bind(fence.character_id.as_bytes().as_slice())
        .execute(&mut *import)
        .await?;
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id, track_key, quest_key, value, committed_character_revision)
                     SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).bind(questline).bind(&lever.quest).bind(eligible)
            .execute(&mut *import).await?;
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id, track_key, quest_key, value, committed_character_revision)
                     SELECT character_id,$2,$3,1,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).bind(&rule.effects[1].track).bind(&lever.quest)
            .execute(&mut *import).await?;
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id, track_key, quest_key, value, committed_character_revision)
                     SELECT character_id,$2,$3,1,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).bind("oteryn:quest-progress/quest/u8_54/the_new_frontier/final_reward_due").bind(&lever.quest)
            .execute(&mut *import).await?;
        import.commit().await?;
    }
    let mut admitted = deps.admitted;
    // The wire connections below join a session that has already entered the world.
    admitted.first_entry = super::FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(first_fence.item_fence());
    owner.admit_progression_session(&mut admitted).await;
    let mut observer = super::AdmittedSession {
        game_session_id: peer,
        runtime_actor: None,
        item_fence: Some(peer_fence.item_fence()),
        ..admitted
    };
    owner.admit_progression_session(&mut observer).await;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(first)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(first, session, first_lease)
            .map_err(debug)?;
        owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| "fixture spell state is busy")?
            .initialize(
                &runtime,
                first,
                session,
                crate::gameplay_transport::actor_spell::tests::FACTS,
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("first spell state")?;
    }
    owner.admit_premium(id(40), session);
    owner.admit_premium(id(100), peer);
    owner.refresh_quest_session(session, true).await;
    let trigger = |ordinal: u8, at: Position| -> TestResult<WorldObjectTarget> {
        let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, ordinal)
            .ok_or("placement")?;
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        Ok(WorldObjectTarget {
            placement,
            expected_revision: world.facts().object_revision(key),
        })
    };
    use super::questpc8_authored_programmes_fixtures::use_target;
    let early = use_target(&mut owner, &mut admitted, 1, &trigger(2, address)?).await?;
    assert_eq!(early, UseDisposition::Rejected, "both pads are required");
    let second = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(peer).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(actor, local(room.players[1].from))
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, peer, second_lease)
            .map_err(debug)?;
        owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| "fixture spell state is busy")?
            .initialize(
                &runtime,
                actor,
                peer,
                crate::gameplay_transport::actor_spell::tests::FACTS,
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("peer spell state")?;
        actor
    };
    owner.refresh_quest_session(peer, true).await;
    let before = owner.owner_now().get();
    let entered = use_target(&mut owner, &mut admitted, 2, &trigger(2, address)?).await?;
    assert_eq!(entered, UseDisposition::Committed);
    let after = owner.owner_now().get();
    if timeout {
        {
            let mut runtime = owner.runtime.lock().await;
            let states = owner
                .states
                .spell_states
                .try_lock()
                .map_err(|_| "fixture spell state is busy")?;
            encounter_phases::tick(
                &mut runtime,
                &states,
                sequence.timeout(after).ok_or("timeout")?,
            );
            for actor in [first, second] {
                assert_eq!(
                    runtime
                        .read_actor_position(actor)
                        .map_err(debug)?
                        .position(),
                    local(sequence.timeout_exit)
                );
            }
            assert!(
                runtime
                    .current_live_creature_census()
                    .map_err(debug)?
                    .is_empty()
            );
            assert!(
                states
                    .encounter_phases
                    .active
                    .lock()
                    .map_err(|_| "phases")?
                    .is_empty()
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    let queue = owner.states.attack.lock().await.kills().clone();
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| "fixture spell state is busy")?;
        for (actor, pad) in [first, second].into_iter().zip(&room.players) {
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(pad.to)
            );
        }
        let has = |runtime: &crate::foundation::ChannelRuntimeV1, key: &str| {
            runtime.current_live_creature_census().is_ok_and(|actors| {
                actors
                    .into_iter()
                    .any(|actor| runtime.matches_live_creature_identity(actor, key.as_bytes()))
            })
        };
        for boss in &room.monsters {
            assert!(has(&runtime, &boss.creature));
        }
        for (index, wave) in sequence.waves.iter().enumerate() {
            let early = sequence.wave_deadline(before, index).ok_or("wave clock")? - 1;
            encounter_phases::tick(&mut runtime, &states, early);
            assert!(
                wave.monsters
                    .iter()
                    .all(|boss| !has(&runtime, &boss.creature))
            );
            let due = sequence.wave_deadline(after, index).ok_or("wave clock")?;
            encounter_phases::tick(&mut runtime, &states, due);
            assert!(
                wave.monsters
                    .iter()
                    .all(|boss| has(&runtime, &boss.creature))
            );
            if index + 1 < sequence.waves.len() {
                for boss in &wave.monsters {
                    let actor = runtime
                        .current_live_creature_census()
                        .map_err(debug)?
                        .into_iter()
                        .find(|actor| {
                            runtime.matches_live_creature_identity(*actor, boss.creature.as_bytes())
                        })
                        .ok_or("wave actor")?;
                    runtime.remove_encounter_actor(actor).map_err(debug)?;
                }
            }
        }
        let terminal = runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .find(|actor| runtime.matches_live_creature_identity(*actor, rule.creature.as_bytes()))
            .ok_or("Tirecz")?;
        let health = runtime.companion_snapshot(terminal).map_err(debug)?.health;
        let observed = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
            sequence
                .wave_deadline(after, sequence.waves.len() - 1)
                .ok_or("last wave clock")?,
        );
        runtime
            .borrow_exact_actor_commit_at(observed.get() / 1000)
            .commit_damage_for_bound_attacker(
                terminal,
                first,
                CommandRef::new(session, CommandId::new(1_000).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: rule.creature.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"mortal-combat-lethal",
                    damage: health,
                },
            )
            .map_err(debug)?;
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: Some(&states),
                activity: &[],
                queue: &queue,
                rewards: native.reward_table(),
                charms: None,
            },
            terminal,
            crate::combat::CapturedRewardPrincipal {
                character: first_lease.character_id(),
                lease_generation: first_lease.generation(),
                session,
                actor: first,
            },
            observed.get() / 1000,
            Some(observed),
        );
    }
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        DrainOutcome::Drained
    );
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| "fixture spell state is busy")?;
        encounter_phases::tick(
            &mut runtime,
            &states,
            sequence.timeout(after).ok_or("timeout")?,
        );
        for actor in [first, second] {
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(sequence.victory_exit)
            );
        }
    }
    for fence in [first_fence, peer_fence] {
        let value: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
            .bind(fence.character_id.as_bytes().as_slice()).bind(questline).fetch_one(&h.pool).await?;
        assert_eq!(Some(value), rule.effects[0].set);
    }
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(rule.achievement.as_deref().ok_or("arena achievement")?)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievements, i64::try_from(room.players.len())?);
    let wardrobe = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-callback/l1-warmaster-wardrobe")
        .and_then(|callback| callback.selector.position)
        .ok_or("wardrobe")?;
    {
        let mut runtime = owner.runtime.lock().await;
        let doors = crate::map::floor::BundleDoors(world.facts());
        let proof = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &cells,
            first,
            session,
            runtime.read_actor_position(first).map_err(debug)?,
            local(Position {
                y: wardrobe.y + 1,
                ..wardrobe
            }),
            false,
            &doors,
        )
        .map_err(debug)?;
        runtime.commit_source_step(proof).map_err(debug)?;
    }
    admitted.item_fence = Some(
        owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("wardrobe fence")?
            .item_fence(),
    );
    let command = admitted.continuity.next_command_id;
    let claim = use_target(&mut owner, &mut admitted, command, &trigger(4, wardrobe)?).await?;
    assert_eq!(claim, UseDisposition::Committed);
    let outfits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key='oteryn:outfit.warmaster/quest-grant/0'")
        .fetch_one(&h.pool).await?;
    assert_eq!(outfits, 1);
    // Fandom lists level 77 for the final mission only.
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 77).await?;
    owner.states.level_refresh.mark([first_fence.character_id]);
    owner.refresh_level_up_vitals(first, session).await;
    super::new_frontier_journey_fixtures::arena_reports(&mut owner, &mut admitted, &h).await?;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
