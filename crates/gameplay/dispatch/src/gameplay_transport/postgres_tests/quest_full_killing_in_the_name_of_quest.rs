//! One Premium druid, starting at level 8. The fixture places Grizzly by the
//! first portal, supplies native targets, level 130 eligibility and an empty
//! backpack. Deaths earn the whole first hunt. In each later hunt they earn the first and
//! the last kills, and the kills between them are saved progress.
use super::fixture::{Harness, debug, id, run};
use super::{
    grizzly_npc_fixtures::{questpc8_campaign::lethal, wire},
    kill_reward_e2e_fixtures::scenario_thread,
    killing_in_the_name_of_journey_fixtures::{journal_at, relog},
};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, encode_step_intent};

use super::{Dependencies, TestResult, prepare_current_session, reset};

use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use crate::foundation::{
    ChannelContentPin, CharacterLease, MovementFacing, NpcPlacement, NpcPlacementTable,
    NpcPlacements,
};

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};

use crate::gameplay_transport::npc_talk::NpcTalkBook;

use crate::gameplay_transport::quest_log::QuestLogLines;

use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};

use oteryn_gameplay_quests::quest::{grizzly_adams as quest, log::QuestLogContent};

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use std::sync::Arc;

#[test]
fn earns_every_hunt_and_claims_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = scenario_thread::run("full-grizzly-campaign", scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED full-grizzly-campaign duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "full_grizzly", true, false).await?;
        let admission = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        // The native build formula must be activated under the same content
        // interpretation as the fixture's Character root and progression state.
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("active content")?;

        let first = &quest::boss(1).ok_or("Snapper")?.portal;
        let bundle = super::grizzly_boss_fixtures::world::source_rooms(
            [1, 3, 19]
                .into_iter()
                .map(|id| quest::boss(id).ok_or("campaign boss"))
                .collect::<Result<Vec<_>, _>>()?,
        )?;
        let cells = bundle
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let policy = active
            .native_gameplay()
            .and_then(|native| native.progression())
            .ok_or("native progression")?
            .policy_for("profile-1", "ruleset-1", "content-1")
            .map_err(debug)?;
        let progression =
            crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
        let level = 8;
        let initial_xp = progression
            .policy
            .thresholds
            .iter()
            .find(|entry| entry.level == level)
            .ok_or("level threshold")?
            .minimum_experience
            .get();
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_character_progression_state SET level=$2,total_experience=$3,simulation_revision=$4,evidence_revision=$5,declaration_revision=$6,policy_revision=$7,reward_revision=$8 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).bind(i64::from(level)).bind(initial_xp)
            .bind(&progression.context.simulation).bind(&progression.context.evidence)
            .bind(&progression.context.declaration).bind(&progression.policy_revision)
            .bind(&progression.reward_revision).execute(&mut *tx).await?;
        tx.commit().await?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            bundle.map_revision_digest(),
            (
                i32::from(first.x) - 1,
                i32::from(first.y),
                i16::from(first.z),
            ),
        );
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            12,
        )?;
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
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
        super::grizzly_boss_fixtures::world::activate(
            &h,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
        )
        .await?;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        let journal =
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?.content;
        owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
        owner.quest_log_content =
            Some(QuestLogLines::new(journal.clone()).ok_or("journal bounds")?);
        let model = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?
        .service_model_for_project()
        .map_err(debug)?;
        let book = NpcTalkBook::from_model(&model);
        assert!(
            book.get(quest::NPC).is_some(),
            "the production catalogue must admit Grizzly"
        );
        owner.states.chat.install_npc_talk(Arc::new(book));
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        owner.states.chat.admit(
            admitted.game_session_id,
            "Grizzly hunter",
            owner.owner_now(),
        );
        owner.states.chat.set_npc_service(admitted.game_session_id);
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        // Use a real durable class for live level refresh, instead of an unrelated
        // process-only cast fixture that cannot be reloaded after quest XP.
        let formula = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .ok_or("native training")?;
        assert_eq!(
            formula.content_revision(),
            progression.context.content,
            "native training and XP share the Character's content interpretation"
        );
        let build = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                fence,
                crate::durability::character_build::BuildChangeRequest {
                    occurrence: crate::durability::character_build::BuildOccurrence::from_bytes(
                        id(91),
                    )
                    .map_err(debug)?,
                    cause: crate::durability::character_build::BuildCause::VocationChoice,
                    after: crate::durability::character_build::convert_vocation(
                        formula, &build, "druid",
                    )
                    .map_err(debug)?,
                    before: build,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(|error| format!("Grizzly NPC durable vocation setup: {error:?}"))?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "classed fence")?
            .ok_or("classed fence")?;
        let crate::gameplay_transport::spell_character_facts::CastFactsLoad::Ready {
            facts, ..
        } = crate::gameplay_transport::spell_character_facts::load_character_cast_facts(
            &h.root,
            &authority,
            fence.character_id,
        )
        .await
        else {
            return Err("durable Druid facts".into());
        };
        admitted.item_fence = Some(fence.item_fence());
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                active.identity().server_artifact_digest(),
                admission.operation(),
            )
            .await
            .map_err(debug)?;
        let npc = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            let at = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: quest::NPC.into(),
                            placements: vec![NpcPlacement {
                                x: u16::try_from(at.x - 1)?,
                                y: u16::try_from(at.y)?,
                                floor: -i8::try_from(at.floor)?,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let placed = runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find(|npc| runtime.npc_key(npc.actor) == Some(quest::NPC))
                .ok_or("Grizzly")?;
            let mut states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .initialize(
                        &runtime,
                        deps.actor,
                        admitted.game_session_id,
                        facts,
                        (0, 0),
                        owner.owner_now()
                    )
                    .is_some()
            );
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        assert!(
            owner.enter_input(admitted.game_session_id).await.is_some(),
            "fresh quest callback input gate"
        );
        let capabilities: &[u32] = &[3, 16];
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                capabilities,
            )
            .ok_or("NPC and journal capabilities")?;
        assert_eq!(value(&owner, &authority, quest::JOIN_STORAGE).await?, -1);
        assert_eq!(
            value(&owner, &authority, quest::QUEST_LOG_STORAGE).await?,
            -1
        );
        wire::talk(&mut owner, &mut admitted, npc, &[(1, "hi"), (2, "yes")]).await?;
        assert_eq!(value(&owner, &authority, quest::JOIN_STORAGE).await?, 1);
        assert_eq!(
            value(&owner, &authority, quest::QUEST_LOG_STORAGE).await?,
            0
        );
        // No native Premium registration: the direct task name cannot bypass Q1.
        wire::talk(
            &mut owner,
            &mut admitted,
            npc,
            &[(3, "hi"), (4, "crocodiles"), (5, "yes")],
        )
        .await?;
        assert_eq!(
            value(&owner, &authority, quest::QUEST_STORAGE_BASE + 1).await?,
            -1
        );
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), admitted.game_session_id);
        exercise(&mut owner, &mut admitted, npc, &h, &authority, &journal).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    journal: &QuestLogContent,
) -> TestResult {
    {
        let native = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native campaign content")?;
        native
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(debug)?;
    }
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "campaign fence")?
        .ok_or("campaign fence")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence
    ));
    let origin = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("hunter")?)
        .map_err(debug)?
        .position();
    let mut command = admitted.continuity.next_command_id - 1;

    let initial = experience(h).await?;
    say(owner, admitted, npc, &mut command, &["hi", "campaign"]).await?;
    assert_eq!(experience(h).await?, initial);
    assert_eq!(campaign_receipts(h).await?, 0);
    journal_at(owner, admitted, journal, 1).await?;

    for (task, round, phase) in [
        (1, 1, 2),
        (4, 1, 5),
        (1, 2, 6),
        (4, 2, 6),
        (1, 3, 6),
        (4, 3, 6),
        (32, 1, 8),
    ] {
        if task == 32 {
            assert_eq!(value(owner, authority, quest::POINTS_STORAGE).await?, 12);
            let before_promotion = experience(h).await?;
            say(owner, admitted, npc, &mut command, &["hi", "promotion"]).await?;
            assert_eq!(
                experience(h).await? - before_promotion,
                5_000,
                "one Huntsman grant including replay"
            );
            assert_eq!(value(owner, authority, quest::PROMOTION_STORAGE).await?, 0);
            journal_at(owner, admitted, journal, 7).await?;
            level_130(owner, admitted).await?;
        }
        let row = quest::task(task).ok_or("campaign task")?;
        let boss = row.boss_id.ok_or("campaign boss")?;
        let key = u32::from(task);
        let name = row.name.to_ascii_lowercase();
        say(owner, admitted, npc, &mut command, &["hi", &name, "yes"]).await?;
        assert_eq!(
            value(owner, authority, quest::QUEST_STORAGE_BASE + key).await?,
            1
        );
        assert_eq!(
            value(owner, authority, quest::KILL_COUNTER_BASE + key).await?,
            0
        );
        hunt(
            owner,
            admitted,
            &row.creatures[0].key,
            u32::try_from(row.required)?,
            command,
            h,
            (task != 1 || round != 1).then_some(quest::KILL_COUNTER_BASE + key),
        )
        .await?;
        assert_eq!(
            value(owner, authority, quest::KILL_COUNTER_BASE + key).await?,
            row.required
        );
        journal_at(owner, admitted, journal, phase).await?;
        let xp = experience(h).await?;
        say(owner, admitted, npc, &mut command, &["hi", "tasks"]).await?;
        assert_eq!(experience(h).await? - xp, row.experience.ok_or("task XP")?);
        assert_eq!(
            value(owner, authority, quest::REPEAT_STORAGE_BASE + key).await?,
            if row.repeat_limit.is_some() { round } else { 0 }
        );
        defeat_boss(owner, admitted, h, authority, boss, &mut command).await?;
        journal_at(
            owner,
            admitted,
            journal,
            if round == 1 { phase + 1 } else { 6 },
        )
        .await?;
        teleport(owner, admitted, origin).await?;
        say(owner, admitted, npc, &mut command, &["hi", "report"]).await?;
        assert_eq!(
            value(owner, authority, quest::boss(boss).ok_or("boss")?.storage).await?,
            3
        );
        journal_at(
            owner,
            admitted,
            journal,
            match phase {
                2 => 4,
                8 => 10,
                _ => 6,
            },
        )
        .await?;
        eprintln!(
            "POSTGRES_HUNT {name} round={round} kills={} boss={boss} reported",
            row.required
        );
    }
    assert_eq!(value(owner, authority, quest::POINTS_STORAGE).await?, 18);
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key LIMIT 6",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        achievements,
        [
            "oteryn:achievement/blood_red_snapper",
            // No hunt here unlocks a Bestiary entry, so the Hunting Permit stays closed.
            "oteryn:achievement/huntsman",
            "oteryn:achievement/one_less",
            "oteryn:achievement/rootless_behaviour",
        ]
    );
    let before_campaign_xp = experience(h).await?;
    command += 1;
    let greeting = command;
    command += 1;
    wire::talk_refused(
        owner,
        admitted,
        npc,
        &[(greeting, "hi"), (command, "campaign")],
    )
    .await?;
    assert_eq!(
        experience(h).await?,
        before_campaign_xp,
        "missing backpack refuses the complete reward transaction"
    );
    journal_at(owner, admitted, journal, 10).await?;
    assert_eq!(campaign_receipts(h).await?, 0);
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    say(owner, admitted, npc, &mut command, &["hi", "campaign"]).await?;
    assert_eq!(
        experience(h).await? - before_campaign_xp,
        10_000,
        "the complete chosen campaign owes its authored XP exactly once"
    );
    let minted: (String, i64, bool) = sqlx::query_as("SELECT i.definition_production_key,m.quantity,m.created_xact_id=q.created_xact_id FROM game_reward_claim_mint_receipts m JOIN game_item_instances i USING(item_instance_id) JOIN game_character_quest_receipts q ON q.character_id=m.character_id AND q.cause_id=m.game_session_id AND q.cause_ordinal=m.command_id AND q.transition_key=m.claim_production_key WHERE q.character_id=encode($1,'hex')::uuid AND q.transition_key=$2")
        .bind(id(41).as_slice()).bind("oteryn:quest-reward/chosen/hunting-campaign").fetch_one(&h.pool).await?;
    assert_eq!(
        minted,
        ("oteryn:item.tibia.i3035".into(), 50, true),
        "exact 5,000 gold value (50 platinum) shares the completion transaction"
    );
    let completed: bool = sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2")
        .bind(id(41).as_slice()).bind(quest::QUEST).fetch_one(&h.pool).await?;
    assert!(completed);
    relog(owner, *admitted, npc, h, journal).await
}

async fn value(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    storage: u32,
) -> TestResult<i64> {
    use crate::durability::{DurabilityError, character_progression::CharacterProgressionError};

    let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    let read = async || {
        owner
            .root
            .read_character_quest_state(authority, character)
            .await
    };
    let copy = match read().await {
        Err(CharacterProgressionError::Unavailable(
            DurabilityError::RootNotReady | DurabilityError::RootPassDeadlineExceeded,
        )) => {
            owner.root.await_ready().await?;
            read().await
        }
        result => result,
    }
    .map_err(debug)?;
    Ok(quest::storage_value(copy.tracks(), storage))
}

async fn experience(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn say(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    command: &mut u64,
    words: &[&str],
) -> TestResult {
    let mut commands: Vec<_> = words
        .iter()
        .map(|word| {
            *command += 1;
            (*command, *word)
        })
        .collect();
    if let Some(last) = commands.last().copied() {
        commands.push(last);
    }
    wire::talk(owner, admitted, npc, &commands).await
}

async fn hunt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    count: u32,
    command: u64,
    h: &Harness,
    saved_counter: Option<u32>,
) -> TestResult {
    /// Real deaths at each end of a hunt whose middle is saved progress.
    const EDGE: u32 = 5;
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    // The decay owner takes these together, so few of them lie at once.
    const CORPSE_BATCH: usize = 16;
    let mut corpses = Vec::with_capacity(CORPSE_BATCH);
    for index in 0..count {
        if let Some(counter) = saved_counter {
            if (EDGE..count - EDGE).contains(&index) {
                continue;
            }
            if index == count - EDGE {
                let earned: i64 = sqlx::query_scalar(
                    "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
                )
                .bind(id(41).as_slice())
                .bind(quest::storage_track(counter))
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(earned, i64::from(EDGE), "the first deaths are credited");
                super::grizzly_npc_fixtures::seed(h, &[(counter, i64::from(index))]).await?;
                // A hunt of the chosen campaign counts the same deaths in its own track.
                // Repeat hunts leave that track at 0.
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query(
                    "UPDATE game_character_quest_tracks SET value=$3 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 AND value=$4",
                )
                .bind(id(41).as_slice())
                .bind(quest::campaign::COUNT)
                .bind(i64::from(index))
                .bind(earned)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
                // The seed wrote past the owner, so its copy is read again.
                owner
                    .refresh_quest_session(admitted.game_session_id, false)
                    .await;
            }
        }
        let target = {
            let mut runtime = owner.runtime.lock().await;
            let position = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            let health = runtime
                .companion_policy(creature)
                .map_err(|error| format!("campaign creature policy {creature}: {error:?}"))?
                .maximum_health;
            let target = runtime
                .admit_encounter_actor(
                    creature,
                    health,
                    MovementLocalPosition {
                        x: position.x + 1,
                        ..position
                    },
                )
                .map_err(debug)?;
            runtime
                .install_creature_policy(target, creature)
                .map_err(debug)?;
            target
        };

        lethal(
            owner,
            admitted,
            target,
            creature,
            command,
            u16::try_from(index + 1)?,
        )
        .await?;
        let corpse = {
            let mut runtime = owner.runtime.lock().await;
            let corpse = runtime
                .bound_corpse(target.corpse_identity())
                .ok_or("native corpse")?;
            runtime.remove_encounter_actor(target).map_err(debug)?;
            corpse.item.item_instance_id
        };
        corpses.push(corpse);
        if corpses.len() == CORPSE_BATCH || index + 1 == count {
            super::corpse_decay_fixtures::retire_hunted_corpses(owner, h, &corpses).await?;
            corpses.clear();
        }
    }
    Ok(())
}

async fn defeat_boss(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    id: u8,
    command: &mut u64,
) -> TestResult {
    let boss = quest::boss(id).ok_or("boss")?;
    assert_eq!(value(owner, authority, boss.storage).await?, 1);
    teleport(
        owner,
        admitted,
        MovementLocalPosition {
            x: i32::from(boss.portal.x) - 1,
            y: i32::from(boss.portal.y),
            floor: i16::from(boss.portal.z),
        },
    )
    .await?;
    *command += 1;
    super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        *command,
        1,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    assert_eq!(value(owner, authority, boss.storage).await?, 2);
    let target = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|entry| {
                runtime
                    .companion_snapshot(entry.actor)
                    .is_ok_and(|snapshot| snapshot.state.policy.definition_key == boss.creature_key)
            })
            .ok_or("spawned native boss")?
            .actor
    };
    lethal(owner, admitted, target, &boss.creature_key, *command, 1).await?;
    assert_eq!(value(owner, authority, boss.kill_storage).await?, 1);
    // Finish this boss's decay separately from later accelerated hunts. Its
    // authored deadline can arrive during a long run of the campaign.
    let corpse = owner
        .runtime
        .lock()
        .await
        .bound_corpse(target.corpse_identity());
    if let Some(corpse) = corpse {
        super::corpse_decay_fixtures::retire_hunted_corpse(owner, h, corpse.item.item_instance_id)
            .await?;
    }
    Ok(())
}

async fn teleport(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    destination: MovementLocalPosition,
) -> TestResult {
    let _permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut runtime = owner.runtime.lock().await;
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    let before = runtime.read_actor_position(actor).map_err(debug)?;
    let doors = crate::map::floor::BundleDoors(map.facts.doors());
    let proof = crate::map::floor::prepare_quest_callback_teleport(
        &runtime,
        &owner.movement_cells,
        actor,
        admitted.game_session_id,
        before,
        destination,
        false,
        &doors,
    )
    .map_err(debug)?;
    runtime.commit_source_step(proof).map_err(debug)?;
    Ok(())
}

async fn level_130(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
    };
    let binding = owner
        .progression_binding(admitted.game_session_id)
        .ok_or("progression")?;
    let target = binding
        .policy
        .thresholds
        .iter()
        .find(|row| row.level == 130)
        .ok_or("level 130")?
        .minimum_experience
        .get();
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let before = owner
        .root
        .read_character_progression(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("progression")?;
    let amount = target
        .checked_sub(before.total_experience.get())
        .filter(|amount| *amount > 0)
        .ok_or("level eligibility XP")?;
    let outcome = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_experience(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(240)).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(amount),
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            },
            None,
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(outcome, ExperienceCommitOutcome::Committed(_)),
        "{outcome:?}"
    );
    // The helper called the durable XP owner directly. Notify the normal live
    // refresh owner, which reloads level/vocation facts before NPC admission.
    owner.states.level_refresh.mark([fence.character_id]);
    Ok(())
}

async fn campaign_receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_sources WHERE character_id=encode($1,'hex')::uuid AND transition_key='oteryn:quest-reward/chosen/hunting-campaign'").bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}
