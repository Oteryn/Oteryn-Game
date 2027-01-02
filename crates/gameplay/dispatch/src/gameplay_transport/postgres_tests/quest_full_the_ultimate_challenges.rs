use super::arena_match_fixtures::fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::arena_match::donor;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use oteryn_gameplay_quests::quest::{arena_completion, loader, log};
use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction as A, ArenaDisposition as D};
use std::time::Instant;

const NAME: &str = "the_ultimate_challenges_full_journey";

#[test]
fn the_ultimate_challenges_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: A,
) -> TestResult<wire::ArenaResult> {
    let id = admitted.continuity.next_command_id;
    let (status, bytes) = super::guild_wire_fixtures::exchange(
        owner,
        admitted,
        id,
        wire::COMMAND_TYPE_ARENA_MATCH,
        &wire::encode_match_request(action).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    wire::decode_match_result(&bytes).map_err(debug)
}

async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    content: &log::QuestLogContent,
    rank: usize,
    won: bool,
) -> TestResult {
    let copy = owner
        .root
        .read_character_quest_state(
            owner.character,
            crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    let index = content
        .active()
        .quests()
        .iter()
        .position(|q| q.key == arena_completion::JOURNAL_QUEST)
        .ok_or("arena journal")?;
    let line = content
        .line(&copy, u32::try_from(index)?)
        .ok_or("paid rank missing from journal")?;
    assert_eq!(line.missions.len(), rank);
    for (i, mission) in line.missions.iter().enumerate() {
        assert_eq!(mission.done, i + 1 < rank || won);
        assert!(!mission.text.is_empty());
    }
    assert_eq!(
        line.completed,
        won && rank == arena_completion::JOURNAL_TRACKS.len()
    );
    Ok(())
}

fn journey() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "ultimate_challenges", false, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;

        let (bytes, pins) = fixture::bundle_with_pillars(native)?;
        let world = fixture::boot_world(&deps, native, &bytes, &pins)?;
        fixture::runtime(&mut deps, active, &pin, &world)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();

        let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
        let content = log::loader::load_embedded_quest_log(&lowered)
            .map_err(debug)?
            .content;
        owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
        {
            let runtime = deps.runtime.lock().await;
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
                        vocation: crate::spell::Vocation::Knight,
                        magic_level: 0,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("player spell initialization")?;
        }
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let mut admitted = deps.admitted;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        deps.bind_lease(admitted.item_fence.ok_or("arena session fence")?)
            .await?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[4, 6, 17, 170],
        )
        .ok_or("capability selection")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(world.frame_binding_digest(deps.admitted.world_id).as_slice()).execute(&harness.pool).await?;

        // Start at the entrance with a trained knight, sword and two crystal coins.
        super::item_look_fixtures::seed_main_backpack(&harness, &[("oteryn:item.tibia.i3043", 2)])
            .await?;
        fixture::equip_sword(&harness).await?;
        owner.admit_progression_session(&mut admitted).await;
        assert!(
            owner
                .progression_binding(admitted.game_session_id)
                .is_some(),
            "production progression binding"
        );
        fixture::train_character(&owner, admitted.game_session_id).await?;
        let build = harness
            .root
            .read_character_build_state(
                &authority,
                admitted.item_fence.ok_or("fence")?.character_id,
            )
            .await?;
        {
            let runtime = deps.runtime.lock().await;
            assert!(owner.states.spell_states.lock().await.load_owned_build(
                &runtime,
                deps.actor,
                admitted.game_session_id,
                &build
            ));
        }
        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        harness
            .root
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
            Some(harness.root.clone()),
        );
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), admitted.game_session_id);

        let name = harness
            .root
            .read_character_chat_name(
                &authority,
                admitted.item_fence.ok_or("character")?.character_id,
            )
            .await
            .map_err(debug)?
            .ok_or("character name")?;
        let access: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/encounters/arenas/svargrond-access.json"
        ))?;
        let inscription = access["award"]
            .as_str()
            .ok_or("goblet text")?
            .replace("{}", name.as_str());
        let catalogue_id = admitted.continuity.next_command_id;
        let (status, catalogue) = super::guild_wire_fixtures::exchange(
            &owner,
            &mut admitted,
            catalogue_id,
            wire::COMMAND_TYPE_ARENA_CATALOGUE,
            &[],
        )
        .await?;
        assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
        let challenges = wire::decode_catalogue(&catalogue).map_err(debug)?;
        assert_eq!(challenges.len(), donor::ACHIEVEMENTS.len());
        let pits = 1..=u8::try_from(donor::CENTERS.len())?;
        for (i, achievement) in donor::ACHIEVEMENTS.iter().enumerate() {
            let rank = u8::try_from(i + 1)?;
            let entry = command(&owner, &mut admitted, A::Enter).await?;
            assert_eq!(entry.disposition, D::Applied);
            // https://tibia.fandom.com/wiki/Svargrond_Arena#Battling includes the portal step.
            assert_eq!(challenges[i].room_seconds, wire::SVARGROND_PIT_SECONDS);
            assert_eq!(
                entry.state.remaining_seconds,
                u32::from(challenges[i].room_seconds)
            );
            assert_eq!(
                (
                    entry.state.active_rank,
                    entry.state.completed_rank,
                    entry.state.pit
                ),
                (rank, rank - 1, 1)
            );
            journal(&owner, &content, i + 1, false).await?;
            for pit in pits.clone() {
                assert_eq!(
                    command(&owner, &mut admitted, A::Advance)
                        .await?
                        .disposition,
                    D::WrongState,
                    "client cannot report a kill"
                );
                let target = {
                    let runtime = deps.runtime.lock().await;
                    runtime
                        .visible_entities()
                        .creatures
                        .iter()
                        .find(|c| runtime.contains_live_creature(c.actor))
                        .ok_or("live opponent")?
                        .actor
                };
                fixture::fight(&mut owner, &mut admitted, deps.actor, target).await?;
                owner.clock_origin -= std::time::Duration::from_secs(3);
                owner.drain_monster_melee().await;
                assert!(
                    crate::gameplay_transport::arena_match::pit_exit_open(
                        &owner,
                        admitted.game_session_id
                    ),
                    "credited death opens the source pit without another client command"
                );
                let committed: (i32, i32, i32) = sqlx::query_as(
                    "SELECT (body->>'rank')::int, (body->>'pit')::int, (body->>'phase')::int
                     FROM game_character_arena_matches WHERE character_id=encode($1,'hex')::uuid",
                )
                .bind(id(41).as_slice())
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(
                    committed,
                    (i32::from(rank), i32::from(pit), 2),
                    "the native death owner persists the exact pit before its portal is visible"
                );
                let layout = oteryn_gameplay_quests::quest::barbarian_arena::Pit::new(pit)
                    .ok_or("source pit")?
                    .layout();
                let [x, y, floor] = layout.pillar;
                {
                    let mut runtime = deps.runtime.lock().await;
                    let before = runtime.read_actor_position(deps.actor).map_err(debug)?;
                    runtime
                        .relocate_arena_player(
                            deps.actor,
                            admitted.game_session_id,
                            before,
                            crate::foundation::MovementLocalPosition {
                                x: x + 1,
                                y,
                                floor: -floor as i16,
                            },
                        )
                        .map_err(debug)?;
                }
                let expected = if pit == *pits.end() {
                    donor::REWARD_ROOM
                } else {
                    let (x, y) = donor::CENTERS[usize::from(pit)];
                    (x, y, -floor as i16)
                };
                let moved = crate::gameplay_transport::connection::regression_routed_step(
                    &owner,
                    admitted,
                    deps.actor,
                    oteryn_protocol_oteryn::world_spatial::StepDirection::West,
                )
                .await?;
                assert_eq!(
                    moved.disposition,
                    oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved,
                    "native portal STEP in pit {pit}"
                );
                let at = deps
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position();
                assert_eq!(
                    (at.x, at.y, at.floor),
                    expected,
                    "portal must use its native progression owner"
                );

                let next = command(&owner, &mut admitted, A::Status).await?;
                assert_eq!(next.disposition, D::Applied);
                if pit == *pits.end() {
                    assert_eq!((next.state.completed_rank, next.state.pit), (rank, 0));
                } else {
                    assert_eq!((next.state.active_rank, next.state.pit), (rank, pit + 1));
                }
            }
            journal(&owner, &content, i + 1, true).await?;
            let earned: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
            )
            .bind(*achievement)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(earned, 1);
            // First weapon choice and the separately claimable inscribed goblet.
            for category in [3, 4] {
                let claim = A::ClaimReward {
                    rank,
                    category,
                    choice: 1,
                };
                let expected = donor::reward(rank, category, 1).ok_or("arena prize")?;
                let result = command(&owner, &mut admitted, claim).await?;
                assert_eq!(result.disposition, D::Applied, "{result:?}");
                assert_eq!(
                    command(&owner, &mut admitted, claim).await?.disposition,
                    D::AlreadyClaimed
                );
                let items: Vec<(i64, Option<String>)> = sqlx::query_as(
                    "SELECT i.quantity::bigint, t.text FROM game_item_instances i
                     JOIN game_item_container_entries e USING(item_instance_id)
                     LEFT JOIN game_item_texts t USING(item_instance_id)
                     WHERE i.definition_production_key=$1 AND i.lifecycle=1
                       AND e.character_id=encode($2,'hex')::uuid LIMIT 2",
                )
                .bind(format!("oteryn:item.tibia.i{}", expected.root))
                .bind(id(41).as_slice())
                .fetch_all(&harness.pool)
                .await?;
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].0, 1);
                assert_eq!(
                    items[0].1.as_deref(),
                    (category == 4).then_some(inscription.as_str())
                );
            }
            assert_eq!(
                command(&owner, &mut admitted, A::Leave).await?.disposition,
                D::Applied
            );
        }
        journal(
            &owner,
            &content,
            arena_completion::JOURNAL_TRACKS.len(),
            true,
        )
        .await?;
        eprintln!(
            "POSTGRES_JOURNAL_COMPLETE {}",
            arena_completion::JOURNAL_QUEST
        );
        Ok(())
    })
}
