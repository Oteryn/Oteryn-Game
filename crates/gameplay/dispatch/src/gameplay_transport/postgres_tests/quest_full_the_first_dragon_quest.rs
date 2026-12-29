//! Fandom allows all treasure claims before the seasonal Tamoril conversation.
//! Use a fresh character with an empty backpack and move between distant sites.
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
use oteryn_gameplay_quests::quest::{
    loader,
    world_callbacks::{self, Callback, NativeSelector},
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const EXPLORER: &str = "dead_explorer_january_transcript";

#[test]
fn treasure_hunter_before_tamoril() -> TestResult {
    run_case("treasure_hunter_before_tamoril")
}

#[test]
fn dead_explorer_january_transcript() -> TestResult {
    run_case(EXPLORER)
}

fn run_case(name: &'static str) -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || {
            run(async |admin| {
                super::reset();
                let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
                let result = journey(&h, name == EXPLORER).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness, explorer_only: bool) -> TestResult {
    let catalog = std::sync::Arc::new(
        loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    );
    let callbacks = world_callbacks::load_for(&catalog)?;
    let chests: Vec<_> = callbacks
        .iter()
        .filter(|c| c.key.contains("/first-dragon-treasure-") && !c.key.ends_with("-twentieth"))
        .collect();
    let first = *chests.first().ok_or("treasure route")?;
    let final_chest = callbacks
        .iter()
        .find(|c| c.key.ends_with("/first-dragon-mask"))
        .ok_or("mask")?;
    let achievement = callbacks
        .iter()
        .find(|c| c.quest == first.quest && c.key.ends_with("-twentieth"))
        .ok_or("achievement")?;
    let [hunter] = achievement.achievements.as_slice() else {
        return Err("Treasure Hunter".into());
    };
    let counter = first
        .storage
        .iter()
        .find(|s| s.increment)
        .ok_or("chest counter")?;
    assert_eq!(
        i64::try_from(chests.len())?,
        achievement
            .storage
            .iter()
            .find(|s| s.track == counter.track)
            .ok_or("last chest")?
            .set
    );
    let explorer = callbacks
        .iter()
        .find(|c| c.key.ends_with("/first-dragon-dead-explorer"))
        .ok_or("Dead Explorer")?;
    let primary = selector(first)?;
    let mut objects = Vec::new();
    let mut cells = Vec::new();
    for callback in chests
        .iter()
        .skip(1)
        .copied()
        .chain([final_chest, explorer])
    {
        let at = selector(callback)?;
        for padding in 1..at.ordinal {
            objects.push((at.position, 100 + u16::from(padding)));
        }
        objects.push((at.position, at.appearance));
        cells.push(oteryn_gameplay_quests::quest::world_callbacks::Position {
            x: at.position.x - 1,
            ..at.position
        });
    }
    let programs =
        oteryn_gameplay_quests::quest::npc_rules::NpcRuleCatalog::runtime().map_err(debug)?;
    let program = &programs
        .programs()
        .iter()
        .find(|p| p.document.quest == first.quest)
        .ok_or("First Dragon dialogue")?
        .document;
    let npc_for = |suffix: &str| {
        program
            .rules
            .iter()
            .find(|r| r.npc.ends_with(suffix))
            .map(|r| r.npc.as_str())
            .ok_or("quest NPC")
    };
    let start_npc = npc_for(".tamoril")?;
    let quiz_npc = npc_for(".gelidrazah_s_thirst")?;
    let start_at = placement(start_npc)?;
    let quiz_at = placement(quiz_npc)?;
    cells.extend([start_at, beside(start_at), quiz_at, beside(quiz_at)]);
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
    prepare_current_session(h).await?;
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
        16,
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
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalog);
    prepare_items(h, &owner, &mut admitted).await?;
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

    if explorer_only {
        let at = selector(explorer)?;
        relocate(at).await?;
        let reward = explorer
            .item_reward()
            .as_ref()
            .ok_or("Blurred Transcript")?;
        let expected = reward
            .text
            .as_ref()
            .and_then(|text| text.root())
            .ok_or("First Dragon book")?;
        // UTC January 14 and February 12 are both within Tamoril's window.
        // Check February before the first claim to isolate the month guard.
        // The receipt guard of the database reads its own clock; it follows the test clock here.
        sqlx::query("CREATE TABLE public.test_quest_clock AS SELECT now() AS at")
            .execute(&h.pool)
            .await?;
        sqlx::query("GRANT SELECT ON public.test_quest_clock TO PUBLIC")
            .execute(&h.pool)
            .await?;
        sqlx::query(
            "DO $$ DECLARE body TEXT := pg_get_functiondef(
                 'game_quest_reward_effects_valid(jsonb,text[],bigint[],bigint[])'::regprocedure);
             BEGIN
                 IF position('transaction_timestamp()' IN body) = 0 THEN
                     RAISE EXCEPTION 'the receipt guard lost its clock';
                 END IF;
                 EXECUTE replace(body, 'transaction_timestamp()',
                     '(SELECT at FROM public.test_quest_clock)');
             END $$",
        )
        .execute(&h.pool)
        .await?;
        for (command, epoch, disposition) in [
            (1, 1_739_318_400, UseDisposition::Rejected),
            (2, 1_768_348_800, UseDisposition::Committed),
            (3, 1_768_348_801, UseDisposition::Rejected),
        ] {
            let _clock = h.root.scoped_test_quest_clock(epoch).map_err(debug)?;
            sqlx::query("UPDATE public.test_quest_clock SET at=to_timestamp($1::bigint)")
                .bind(epoch)
                .execute(&h.pool)
                .await?;
            assert_eq!(
                use_chest(&owner, &admitted, command, at).await?,
                disposition
            );
            let texts: Vec<String> = sqlx::query_scalar(
                "SELECT t.text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id)
                 JOIN game_item_container_entries e USING(item_instance_id)
                 WHERE e.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$2 LIMIT 2",
            )
            .bind(id(41).as_slice())
            .bind(&reward.item)
            .fetch_all(&h.pool)
            .await?;
            if command == 1 {
                assert!(texts.is_empty());
            } else {
                assert_eq!(texts, [expected]);
            }
        }
        return Ok(());
    }

    let clock = h
        .root
        .scoped_test_quest_clock(1_770_854_400)
        .map_err(debug)?; // Feb 12, 2026 UTC
    let progress = |track: &str| {
        sqlx::query_scalar::<_, Option<i64>>(
        "SELECT max(value) FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3"
    ).bind(id(41).to_vec()).bind(&first.quest).bind(track.to_owned()).fetch_one(&h.pool)
    };
    let achievements = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(hunter)
        .fetch_one(&h.pool)
    };
    let inventory = || {
        sqlx::query_as::<_,(String,i64)>("SELECT definition_production_key,sum(quantity)::bigint FROM game_item_instances WHERE lifecycle=1 GROUP BY definition_production_key ORDER BY definition_production_key").fetch_all(&h.pool)
    };
    let mut expected: std::collections::BTreeMap<_, _> = inventory().await?.into_iter().collect();
    assert_eq!(progress(&counter.track).await?, None);
    assert_eq!(achievements().await?, 0);
    // In season but without victory or the outfit, the final chest must refuse.
    let mask = selector(final_chest)?;
    relocate(mask).await?;
    assert_eq!(
        use_chest(&owner, &admitted, 1, mask).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        inventory().await?,
        expected.clone().into_iter().collect::<Vec<_>>()
    );
    for (index, chest) in chests.iter().enumerate() {
        let at = selector(chest)?;
        relocate(at).await?;
        let reward = chest.item_reward().as_ref().ok_or("treasure reward")?;
        let flag = chest
            .storage
            .iter()
            .find(|s| !s.increment)
            .ok_or("individual chest")?;
        let command = 2 + u64::try_from(index)? * 2;
        assert_eq!(
            use_chest(&owner, &admitted, command, at).await?,
            UseDisposition::Committed,
            "{}",
            chest.key
        );
        *expected.entry(reward.item.clone()).or_default() += i64::from(reward.count);
        for replay in [false, true] {
            if replay {
                assert_eq!(
                    use_chest(&owner, &admitted, command + 1, at).await?,
                    UseDisposition::Rejected
                );
            }
            assert_eq!(
                progress(&counter.track).await?,
                Some(i64::try_from(index + 1)?)
            );
            assert_eq!(progress(&flag.track).await?, Some(flag.set));
            assert_eq!(achievements().await?, i64::from(index + 1 == chests.len()));
            assert_eq!(
                inventory()
                    .await?
                    .into_iter()
                    .collect::<std::collections::BTreeMap<_, _>>(),
                expected
            );
        }
    }
    drop(clock);
    // Unlike world callbacks, NPC preview and commit use system and PostgreSQL UTC.
    // Do not substitute an acceptance receipt when the event is closed.
    let [tamoril, thirst] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        [start_npc, quiz_npc],
        [start_at, quiz_at],
    )
    .await?;
    super::qengine_kill_stories_fixtures::move_actor(&owner, deps.actor, local(beside(start_at)))
        .await?;
    let date = oteryn_gameplay_quests::quest::npc_rules::NpcUtcCalendar::from_epoch(i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
    )?)
    .map_err(debug)?;
    let open = ((1, 14)..=(2, 12)).contains(&(date.month, date.day));
    let questline = program
        .tracks
        .iter()
        .find(|t| t.key.ends_with("/questline"))
        .ok_or("questline")?;
    let access = program
        .tracks
        .iter()
        .find(|t| t.key.ends_with("/gelidrazah_access"))
        .ok_or("quiz access")?;
    for (i, word) in [
        "hi",
        "first dragon",
        "rumours",
        "descendants",
        "draconic incitements",
        "find",
        "yes",
        "yes",
    ]
    .into_iter()
    .enumerate()
    {
        let lines = super::classic_quests_fixtures::talk(
            &mut owner,
            &admitted,
            tamoril,
            100 + u64::try_from(i)?,
            word,
        )
        .await?;
        if i > 0 {
            let topic = i32::try_from(i)? - 1;
            let rule = program
                .rules
                .iter()
                .find(|r| {
                    r.npc == start_npc
                        && if open {
                            r.keywords.iter().any(|k| k == word)
                                && (word != "yes" || r.topics.as_deref() == Some(&[topic]))
                        } else {
                            r.key.ends_with("/outside-event")
                        }
                })
                .ok_or("Tamoril reply")?;
            assert_eq!(lines, rule.reply, "{word}");
        }
        assert_eq!(
            progress(&questline.key).await?,
            (open && i == 7).then_some(1)
        );
        if !open && i == 1 {
            break;
        }
    }
    assert_eq!(
        progress(&counter.track).await?,
        Some(i64::try_from(chests.len())?)
    );
    // The quiz itself has no calendar or questline guard.
    super::qengine_kill_stories_fixtures::move_actor(&owner, deps.actor, local(beside(quiz_at)))
        .await?;
    for (i, (word, reply)) in [
        ("hi", "Have you come to answer"),
        ("yes", "There are three questions."),
        ("yes", "So I ask you:"),
        ("Tahmehe", "second question:"),
        ("Svir", "I don't know"),
        ("Ishara", "third question:"),
        ("Svir", "You may pass"),
    ]
    .into_iter()
    .enumerate()
    {
        let lines = super::classic_quests_fixtures::talk(
            &mut owner,
            &admitted,
            thirst,
            200 + u64::try_from(i)?,
            word,
        )
        .await?;
        assert!(lines.join(" ").contains(reply), "{word}: {lines:?}");
        assert_eq!(
            progress(&access.key).await?,
            if i == 6 { Some(1) } else { open.then_some(0) }
        );
    }
    Ok(())
}

fn beside(p: world_callbacks::Position) -> world_callbacks::Position {
    world_callbacks::Position { x: p.x - 1, ..p }
}

fn placement(key: &str) -> TestResult<world_callbacks::Position> {
    let row = super::npc_placement_fixtures::published(key)?.ok_or("NPC placement")?;
    let cell = &row["cell"];
    Ok(world_callbacks::Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    })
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
