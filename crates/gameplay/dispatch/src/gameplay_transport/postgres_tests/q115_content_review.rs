use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{local, world_cells};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::{ChannelRuntimeV1, CharacterId, CharacterLease, NodeId};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader,
    world_callbacks::{self, Callback, NativeSelector},
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const DRAGON: &str = "oteryn:quest-progress/quest/u11_02/the_first_dragon/";
const ROOKIE: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/";

fn pg(name: &'static str, case: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, case)
}

#[test]
fn q115_rookie_herbs_mint_through_npc_dispatch() -> TestResult {
    pg("q115_c7_profiles", || {
        npc(
            "q115_c7_profiles",
            &[("mission04", 1)],
            "lily",
            &["mission", "yes"],
            Some((12671, 1)),
            ("mission04", 2),
            0,
        )
    })
}

#[test]
fn q115_rookie_lost_items_recover_through_npc_dispatch() -> TestResult {
    pg("q115_c7_recovery", || {
        for (name, stage, speaker, words, item, after, xp) in [
            (
                "herbs",
                ("mission04", 2),
                "lily",
                &["no", "yes", "yes"][..],
                Some((12671, 1)),
                2,
                0,
            ),
            (
                "book",
                ("mission07", 1),
                "vascalir",
                &["yes"][..],
                None,
                2,
                100,
            ),
            (
                "bone",
                ("mission10", 1),
                "vascalir",
                &["yes"][..],
                None,
                2,
                80,
            ),
            (
                "flask1",
                ("mission11", 1),
                "vascalir",
                &["yes"][..],
                Some((12785, 1)),
                1,
                0,
            ),
            (
                "flask2",
                ("mission11", 2),
                "vascalir",
                &["yes"][..],
                Some((12785, 1)),
                2,
                0,
            ),
            (
                "poison",
                ("mission11", 3),
                "vascalir",
                &["yes", "yes"][..],
                Some((12785, 1)),
                1,
                0,
            ),
        ] {
            let mut tracks = vec![stage];
            match name {
                "book" => tracks.extend([("library_chest", 1), ("library_door", 1)]),
                "bone" => tracks.push(("sarcophagus", 1)),
                // The wasp mission follows the finished catapult and rat missions; without
                // them Vascalir still offers those on "yes".
                "poison" => tracks.extend([("mission02", 5), ("mission03", 2)]),
                _ => {}
            }
            npc(name, &tracks, speaker, words, item, (stage.0, after), xp)?;
        }
        Ok(())
    })
}

#[test]
fn q115_rookie_donor_rewards_commit_with_the_dialogue() -> TestResult {
    pg("q115_c7_rookie_rewards", || {
        for (name, tracks, words, item, after, xp) in [
            (
                "spider",
                &[("mission05", 3)][..],
                &["yes"][..],
                Some((3378, 1)),
                ("mission05", 6),
                50,
            ),
            (
                "troll",
                &[("mission09", 8)][..],
                &["yes"][..],
                Some((3354, 1)),
                ("mission09", 10),
                50,
            ),
            (
                "tomb",
                &[("mission09", 10)][..],
                &["yes"][..],
                Some((3083, 1)),
                ("mission10", 1),
                0,
            ),
            (
                "sword",
                &[("mission10", 2)][..],
                &["yes"][..],
                Some((3264, 1)),
                ("mission10", 3),
                0,
            ),
        ] {
            npc(name, tracks, "vascalir", words, item, after, xp)?;
        }
        Ok(())
    })
}

fn npc(
    name: &str,
    tracks: &[(&str, i64)],
    speaker: &str,
    words: &[&str],
    item: Option<(u32, i64)>,
    after: (&str, i64),
    xp: i64,
) -> TestResult {
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            super::fixture::fence(1)?.runtime_scope.world_id(),
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let room = activation.qualified_room().clone();
        let deps = Dependencies::with_content(
            activation.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        owner.quest_catalogue = Some(quest_catalogue()?);
        prepare_items(&h, &owner, &mut admitted).await?;
        deps.initialize(&owner).await;
        let [npc] = super::classic_quests_fixtures::install(
            &owner,
            &admitted,
            [&format!("oteryn:npc.{speaker}")],
        )
        .await?;
        seed(
            &h,
            &owner,
            &admitted,
            ROOKIE,
            "oteryn:quest.the_rookie_guard_quest",
            tracks,
        )
        .await?;
        let experience = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT coalesce((SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid),0)",
            ).bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await
        };
        let before = experience().await?;
        let mut replies = Vec::new();
        for (i, word) in std::iter::once(&"hi").chain(words).enumerate() {
            let outcome = super::qengine_rewards_fixtures::talk_outcome(
                &mut owner,
                &mut admitted,
                npc,
                2000 + u64::try_from(i)?,
                word,
            )
            .await?;
            replies.push((
                *word,
                outcome.disposition,
                outcome.conversation.map(|conversation| conversation.lines),
            ));
        }
        if let Some((item, count)) = item {
            assert_eq!(
                quantity(&h, item).await?,
                count,
                "{name} reward {item}: {replies:?}"
            );
        }
        assert_eq!(
            super::classic_quests_fixtures::progress(
                &owner,
                &admitted,
                &authority,
                &format!("{ROOKIE}{}", after.0)
            )
            .await?,
            after.1,
            "{name} progression"
        );
        assert_eq!(experience().await? - before, xp, "{name} experience");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn quest_catalogue()
-> TestResult<std::sync::Arc<oteryn_gameplay_quests::quest::QuestStateCatalogue>> {
    Ok(std::sync::Arc::new(
        loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ))
}

async fn seed(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    prefix: &str,
    quest: &str,
    tracks: &[(&str, i64)],
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/advanced_character_fixture.sql"
    ))
    .bind(fence.character_id.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    for (track, value) in tracks {
        assert_eq!(sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
            .bind(fence.character_id.as_bytes().as_slice()).bind(format!("{prefix}{track}")).bind(quest).bind(value)
            .execute(&mut *tx).await?.rows_affected(), 1);
    }
    tx.commit().await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn quantity(h: &Harness, item: u32) -> TestResult<i64> {
    super::questpc7_outfit_items_fixtures::quantity(h, item).await
}

async fn prepare_items(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    let actor = admitted.runtime_actor.ok_or("actor")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            actor,
            session,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(character_id) DO NOTHING")
        .bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    Ok(())
}

const PORTAL: &str = "first-dragon-kalyassa-entry";
const BACKPACK: &str = "first-dragon-backpack";
const OPALS: &str = "first-dragon-treasure-33677-31753";
const TALONS: &str = "first-dragon-treasure-32701-31458";

#[test]
fn q115_first_dragon_four_actual_chests_open_kalyassa() -> TestResult {
    pg("q115_c7_kalyassa", || dragon(DragonCase::Portal))
}

#[test]
fn q115_first_dragon_chest_items_and_twentieth_achievement_commit_together() -> TestResult {
    pg("q115_c7_treasure", || dragon(DragonCase::Treasure))
}

#[test]
fn q115_first_dragon_backpack_requires_season_and_365_days() -> TestResult {
    pg("q115_c7_backpack", || dragon(DragonCase::Backpack))
}

#[derive(Clone, Copy)]
enum DragonCase {
    Portal,
    Treasure,
    Backpack,
}

fn dragon(case: DragonCase) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::StepDirection;
    let catalog = quest_catalogue()?;
    let callbacks = world_callbacks::load_for(&catalog)?;
    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(suffix))
            .ok_or("First Dragon callback")
    };
    let portal = find(PORTAL)?;
    let backpack = find(BACKPACK)?;
    let mut selected: Vec<&Callback> = match case {
        DragonCase::Portal => callbacks
            .iter()
            .filter(|c| c.key.contains("/first-dragon-treasure-") && !c.key.ends_with("-twentieth"))
            .take(4)
            .collect(),
        DragonCase::Treasure => vec![find(OPALS)?, find(TALONS)?],
        DragonCase::Backpack => vec![backpack],
    };
    if matches!(case, DragonCase::Portal) {
        selected.push(portal);
    }
    let first = selected.first().ok_or("First Dragon start")?;
    let primary = selector(first)?;
    let mut objects = Vec::new();
    let mut cells = Vec::new();
    for callback in &selected[1..] {
        let at = selector(callback)?;
        for padding in 1..at.ordinal {
            objects.push((at.position, 100 + u16::from(padding)));
        }
        objects.push((at.position, at.appearance));
        cells.push(oteryn_gameplay_quests::quest::world_callbacks::Position {
            x: at.position.x - 1,
            ..at.position
        });
        cells.extend(callback.teleport);
        if let Some(encounter) = &callback.effects.encounter {
            cells.extend(encounter.players.iter().map(|p| p.to));
            cells.extend(encounter.monsters.iter().map(|m| m.position));
        }
    }
    let world = world_cells(
        first,
        primary.position,
        primary.appearance,
        primary.ordinal,
        &objects,
        &[],
        None,
        &cells,
    )?;
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "q115_c7_dragon", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let room = activation.qualified_room();
        let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
        let origin = local(world_callbacks::Position {
            x: primary.position.x - 2,
            ..primary.position
        });
        let map_revision = world.map_revision_digest();
        let frame = activation.frame_binding().digest();
        deps.combat_room = Some(
            room.bundle_view(
                cells.clone(),
                frame,
                map_revision,
                NativeEntryStart {
                    x: origin.x,
                    y: origin.y,
                    floor: origin.floor,
                },
            )
            .ok_or("bundle room")?,
        );
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
            map_revision,
            (origin.x, origin.y, origin.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let session = deps.admitted.game_session_id;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.quest_catalogue = Some(catalog);
        prepare_items(&h, &owner, &mut admitted).await?;
        // A World-admitted callback commits only against the channel's recorded activation
        // (quest_world_callback.rs `context_facts_are_current`).
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;
        deps.initialize(&owner).await;
        let relocate = async |at: &NativeSelector| -> TestResult {
            super::qengine_kill_stories_fixtures::move_actor(
                &owner,
                deps.actor,
                local(world_callbacks::Position {
                    x: at.position.x - 1,
                    ..at.position
                }),
            )
            .await
        };
        let seed_track = async |t| seed(&h, &owner, &admitted, DRAGON, &first.quest, t).await;
        let achievements = || async {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/treasure_hunter'")
                .fetch_one(&h.pool).await
        };
        match case {
            DragonCase::Portal => {
                seed_track(&[("questline", 1)]).await?;
                generation
                    .native_gameplay()
                    .ok_or("native generation")?
                    .install_companion_policies(&mut *owner.runtime.lock().await)
                    .map_err(debug)?;
                // Production admission projects the World party; the staged fight freezes
                // its kill credits from that snapshot (`capture_encounter_admission`).
                assert!(
                    owner
                        .refresh_source_party_presence(deps.actor, session)
                        .await,
                    "native party projection"
                );
                for (ordinal, callback) in selected[..4].iter().enumerate() {
                    let at = selector(callback)?;
                    relocate(at).await?;
                    assert_eq!(
                        use_chest(&owner, &admitted, 100 + u64::try_from(ordinal)?, at).await?,
                        UseDisposition::Committed
                    );
                }
                let at = selector(portal)?;
                relocate(at).await?;
                owner
                    .states
                    .test_owner_time
                    .store(1_000_000, std::sync::atomic::Ordering::Relaxed);
                let stepped = owner
                    .paced_step(deps.actor, session, StepDirection::East)
                    .await;
                let pending = owner.states.step_publications.contains(deps.actor, session);
                assert_eq!(
                    owner
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    local(
                        portal
                            .effects
                            .encounter
                            .as_ref()
                            .and_then(|encounter| encounter.players.first())
                            .ok_or("portal destination")?
                            .to
                    ),
                    "paced_step={stepped:?} pending_publication={pending}"
                );
            }
            DragonCase::Treasure => {
                seed_track(&[("chest_counter", 18)]).await?;
                relocate(selector(selected[0])?).await?;
                assert_eq!(
                    use_chest(&owner, &admitted, 100, selector(selected[0])?).await?,
                    UseDisposition::Committed
                );
                assert_eq!(quantity(&h, 22194).await?, 3);
                assert_eq!(achievements().await?, 0);
                relocate(selector(selected[1])?).await?;
                assert_eq!(
                    use_chest(&owner, &admitted, 101, selector(selected[1])?).await?,
                    UseDisposition::Committed
                );
                assert_eq!(quantity(&h, 3034).await?, 3);
                assert_eq!(achievements().await?, 1);
                assert_eq!(
                    use_chest(&owner, &admitted, 102, selector(selected[1])?).await?,
                    UseDisposition::Rejected
                );
                assert_eq!(quantity(&h, 3034).await?, 3);
                assert_eq!(achievements().await?, 1);
            }
            DragonCase::Backpack => {
                // February 12 2026, UTC. The next opening is 29 days before expiry.
                let prior_claim = 1_770_854_400;
                let expiry = prior_claim + 365 * 86_400;
                seed_track(&[("feathers", 2), ("reward_backpack_claimed_at", prior_claim)]).await?;
                relocate(primary).await?;
                for (ordinal, date, expected) in [
                    (100, expiry - 29 * 86_400, UseDisposition::Rejected),
                    (101, expiry - 86_400, UseDisposition::Rejected),
                    (102, expiry, UseDisposition::Committed),
                    (103, expiry + 366 * 86_400, UseDisposition::Rejected),
                ] {
                    let _clock = h.root.scoped_test_quest_clock(date).map_err(debug)?;
                    assert_eq!(
                        use_chest(&owner, &admitted, ordinal, primary).await?,
                        expected,
                        "backpack at {date}"
                    );
                }
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn selector(callback: &Callback) -> TestResult<&NativeSelector> {
    callback
        .selector
        .native
        .as_ref()
        .ok_or_else(|| "native selector".into())
}

async fn use_chest(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    command_id: u64,
    at: &NativeSelector,
) -> TestResult<UseDisposition> {
    use crate::map::view::MapFacts;
    let map = owner.bundle_map().ok_or("map")?;
    let key = oteryn_world_bundle::bundle::placement_key(
        at.position.floor,
        at.position.x,
        at.position.y,
        at.ordinal,
    )
    .ok_or("placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    // Each USE here is its own player action, past the 200 ms World action cooldown.
    *owner.states.world_gate.lock().map_err(debug)? = Default::default();
    let outcome = owner
        .use_object(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            WorldObjectTarget {
                placement,
                // A committed reward with its own cycle publishes a new object
                // revision; a stale one is answered before the callback rules.
                expected_revision: map.facts.object_revision(key),
            },
        )
        .await;
    Ok(outcome.disposition)
}
