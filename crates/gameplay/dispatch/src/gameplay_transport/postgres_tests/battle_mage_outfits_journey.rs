//! Dedoras's reward route uses the Secret Library journal. Outfit addons have
//! their own durable progress and grants, but no separate donor journal entry.

use super::fixture::{Harness, debug, id};
use super::qengine_outfit_stories_fixtures::{earn_level, seed_quest_prerequisites, supply};
use super::qengine_rewards_fixtures::wire_reward;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::quest_log::{QUEST_LOG_QUERY_WINDOW, QuestLogLines};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    reward_callbacks::{RewardCallback, offered_for},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::sync::Arc;

const NAME: &str = "battle_mage_outfits_full_journey";
const QUEST: &str = "oteryn:quest.battle_mage_outfits_quest";
const LIBRARY: &str = "oteryn:quest.the_secret_library_quest";
const DEDORAS: &str = "oteryn:npc.dedoras";
const OUTFIT: &str = "oteryn:outfit.battle_mage";
const BASE: &str = "oteryn:quest-reward/l2-battle-mage-base";
const BOOK: &str = "oteryn:quest-reward/l2-battle-mage-book";
const EPAULETTES: &str = "oteryn:quest-reward/l2-battle-mage-epaulettes-complete";

#[test]
fn battle_mage_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_quest_reward(admin, NAME, true).await?;
        eprintln!("POSTGRES_CASE_STARTED {NAME}");
        let result = play(&h).await;
        h.cleanup().await?;
        result
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}

async fn play(h: &Harness) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let log = load_embedded_quest_log(&lowered)?.content;
    let quests = log.active().quests();
    let library_index = u32::try_from(
        quests
            .iter()
            .position(|q| q.key == LIBRARY)
            .ok_or("Library journal")?,
    )?;
    let outfit_index = u32::try_from(
        quests
            .iter()
            .position(|q| q.key == QUEST && !q.shown_in_quest_log)
            .ok_or("donor-hidden Battle Mage journal")?,
    )?;
    let callbacks = offered_for(&catalogue)?;
    let [base, book, epaulettes] =
        [BASE, BOOK, EPAULETTES].map(|key| callbacks.iter().find(|row| row.key == key));
    let (base, book, epaulettes) = (
        base.ok_or("outfit callback")?,
        book.ok_or("book callback")?,
        epaulettes.ok_or("epaulettes callback")?,
    );

    let record = super::npc_placement_fixtures::published(DEDORAS)?.ok_or("Dedoras placement")?;
    let cell = &record["cell"];
    let at = Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("Dedoras x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("Dedoras y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("Dedoras floor")?)?,
    };
    let tile = |x, y| TilePos {
        x,
        y,
        floor: at.floor,
    };
    let start = tile(at.x - 2, at.y + 1);
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_region(
        tile(at.x - 3, at.y - 3),
        tile(at.x + 3, at.y + 3),
        start,
        native,
    )?;
    assert!(world.enterable(start));
    assert!(world.enterable(tile(at.x - 1, at.y + 1)));
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
        4,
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
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    owner.premium_coordinator = Some(&premium);
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;

    let mut admitted = deps.admitted;
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &[3, 4, 6, 11, 15, 16, 18, 25])
            .ok_or("journey capabilities")?;
    admit(&owner, &mut admitted, h, &request).await?;
    let [npc] =
        super::classic_quests_fixtures::install_positions(&owner, &admitted, [DEDORAS], [at])
            .await?;
    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, StepDirection::East).await?;
    let approach = MovementLocalPosition {
        x: i32::from(at.x) - 1,
        y: i32::from(at.y) + 1,
        floor: -i16::from(at.floor),
    };
    assert_eq!(
        super::full_world_support::position(&owner, deps.actor).await?,
        approach
    );
    journal(
        &mut owner,
        &mut admitted,
        library_index,
        outfit_index,
        false,
    )
    .await?;
    assert_eq!(
        wire_reward(&mut owner, &mut admitted, npc, base, false)
            .await?
            .0,
        NpcIntentDisposition::Rejected
    );
    let recipe = [base, book, epaulettes];
    footprint(h, &[], recipe, false).await?;

    // The first six Library missions belong to the parent quest. Import their
    // saved terminal values, then prove Dedoras's report and every outfit grant.
    let prerequisites: Vec<_> = base
        .storage
        .iter()
        .filter(|row| row.preserve || row.track.ends_with("/library_permission"))
        .map(|row| (row.track.clone(), row.minimum))
        .collect();
    assert_eq!(prerequisites.len(), 7);
    earn_level(&owner, &admitted, &authority, 250).await?;
    seed_quest_prerequisites(h, &owner, &admitted, &prerequisites, 106).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let mut bags = Vec::new();
    let mut occurrence = 500;
    let mut earned = Vec::new();
    for (callback, mask) in recipe.into_iter().zip([0, 1, 3]) {
        for item in &callback.take {
            supply(&owner, &admitted, h, item, &mut bags, &mut occurrence).await?;
        }
        let (result, catalogues, _) =
            wire_reward(&mut owner, &mut admitted, npc, callback, true).await?;
        assert_eq!(result, NpcIntentDisposition::Ok, "{}", callback.key);
        assert!(
            catalogues.iter().any(|catalogue| catalogue
                .outfits
                .iter()
                .any(|outfit| outfit.key == OUTFIT && outfit.permitted_addons == mask)),
            "outfit mask after {}",
            callback.key
        );
        earned.push(callback);
        footprint(h, &earned, recipe, false).await?;
        journal(&mut owner, &mut admitted, library_index, outfit_index, true).await?;
    }

    let previous = admitted.item_fence.ok_or("first admission fence")?;
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    );
    let (session, request) = super::full_world_support::relogin_request(h).await?;
    assert_ne!(session, admitted.game_session_id);
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reserved).map_err(debug)?
    };
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        item_fence: None,
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..admitted
    };
    admit(&owner, &mut successor, h, &request).await?;
    let next = successor.item_fence.ok_or("successor admission fence")?;
    assert_eq!(
        next.character_lease_generation,
        previous.character_lease_generation + 1
    );
    assert_eq!(
        super::full_world_support::position(&owner, actor).await?,
        approach
    );
    journal(
        &mut owner,
        &mut successor,
        library_index,
        outfit_index,
        true,
    )
    .await?;
    footprint(h, &earned, recipe, false).await?;

    // A repeat must be refused even while the character carries a fresh
    // full batch of each hand-in item.
    for callback in recipe {
        for item in &callback.take {
            supply(&owner, &successor, h, item, &mut bags, &mut occurrence).await?;
        }
    }
    for callback in earned.iter().copied() {
        assert_eq!(
            wire_reward(&mut owner, &mut successor, npc, callback, false)
                .await?
                .0,
            NpcIntentDisposition::Rejected,
            "new command after relog must refuse {}",
            callback.key
        );
    }
    footprint(h, &earned, recipe, true).await?;
    assert_eq!(
        owner.logout_session(successor).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    );
    Ok(())
}

async fn admit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
) -> TestResult {
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("admitted controller")?;
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let (outcome, item_fence, position) =
        Box::pin(owner.initialize_first_entry(request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    admitted.first_entry = outcome;
    admitted.controller = Some(ControllerBinding {
        transport,
        account_id: id(40),
    });
    admitted.item_fence = Some(item_fence.ok_or("current item fence")?);
    admitted.continuity.connection_generation = current.current_connection_generation().get();
    owner.admit_progression_session(admitted).await;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "admitted gameplay fence")?
        .ok_or("admitted gameplay fence")?;
    assert!(owner.track_restored(
        session,
        actor,
        &position.ok_or("first entry position")?,
        fence,
    ));
    owner.admit_quest_session(admitted).await;
    owner.admit_premium(id(40), session);
    assert!(owner.session_premium_gate(session).await.premium_current());
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    Ok(())
}

async fn journal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    library: u32,
    outfit: u32,
    started: bool,
) -> TestResult {
    if started {
        // Give the list and detail requests a fresh two-query window.
        tokio::time::sleep(QUEST_LOG_QUERY_WINDOW).await;
    }
    let command = admitted.continuity.next_command_id;
    let (status, bytes) = super::guild_wire_fixtures::exchange(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        &encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    let Some(QuestLogView::List(list)) = decode_quest_log(&bytes).map_err(debug)?.view else {
        return Err("quest log list".into());
    };
    assert!(!list.iter().any(|entry| entry.quest_index == outfit));
    assert_eq!(
        list.iter().any(|entry| entry.quest_index == library),
        started
    );
    if started {
        let line = journal_line(owner, admitted, library).await?;
        assert_eq!(line.quest_index, library);
        assert_eq!(line.missions.len(), 6);
        assert!(
            line.missions
                .iter()
                .all(|mission| mission.done && !mission.text.is_empty())
        );
    }
    Ok(())
}

async fn journal_line(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    library: u32,
) -> TestResult<oteryn_protocol_oteryn::quest_log::QuestLine> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command,
    };
    use tokio::io::AsyncWriteExt as _;

    let before = *admitted;
    let id = before.continuity.next_command_id;
    let query = encode_quest_log_query(&QuestLogQuery::Quest {
        quest_index: library,
    })
    .map_err(debug)?;
    let command = encode_client_command(
        before.continuity.connection_generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &query,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async move { serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await };
    let drive = async {
        write_frame(&mut client, &command).await?;
        let mut accepted = false;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(reply.command_id, id);
                    assert_eq!(reply.status, CommandStatus::Accepted);
                    accepted = true;
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id == oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG
                        && let Some(QuestLogView::Line(line)) =
                            decode_quest_log(delta.payload).map_err(debug)?.view
                    {
                        assert!(accepted, "journal delta follows the command result");
                        client.shutdown().await?;
                        return Ok(line);
                    }
                }
                _ => {}
            }
        }
    };
    let (end, line): (_, TestResult<_>) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(serve, drive),
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
        return Err(format!("journal connection ended: {end:?}").into());
    };
    *admitted = current;
    assert_eq!(admitted.continuity.next_command_id, id + 1);
    line
}

async fn footprint(
    h: &Harness,
    earned: &[&RewardCallback],
    [base, book, epaulettes]: [&RewardCallback; 3],
    reoffered: bool,
) -> TestResult {
    let mut sources: Vec<_> = earned.iter().map(|row| row.key.as_str()).collect();
    sources.sort_unstable();
    let actual: Vec<String> = sqlx::query_scalar(
        "SELECT transition_key FROM game_quest_reward_sources ORDER BY transition_key LIMIT 4",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(actual, sources);
    let unlocks: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlock_receipts ORDER BY unlock_key LIMIT 4",
    ).fetch_all(&h.pool).await?;
    let mut expected: Vec<_> = earned
        .iter()
        .map(|row| {
            let outfit = row.outfit.as_ref().ok_or("outfit reward")?;
            Ok::<_, Box<dyn std::error::Error>>(outfit.grant_key(outfit.addons))
        })
        .collect::<TestResult<_>>()?;
    expected.sort_unstable();
    assert_eq!(unlocks, expected);
    let facts: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlocks ORDER BY unlock_key LIMIT 4",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(facts, expected);
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    let mut expected: Vec<_> = earned
        .iter()
        .filter_map(|row| row.achievement.as_deref())
        .collect();
    expected.sort_unstable();
    assert_eq!(achievements, expected);

    let permission = base
        .storage
        .iter()
        .find(|row| row.track.ends_with("/library_permission"))
        .ok_or("Library access track")?;
    let access: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
    )
    .bind(LIBRARY)
    .bind(&permission.track)
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(access, (!earned.is_empty()).then_some(permission.set));

    for callback in [book, epaulettes] {
        let claimed = earned.iter().any(|row| row.key == callback.key);
        let state = callback.storage.first().ok_or("addon track")?;
        let track: Option<i64> = sqlx::query_scalar(
            "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
        )
        .bind(QUEST)
        .bind(&state.track)
        .fetch_optional(&h.pool)
        .await?;
        assert_eq!(track, claimed.then_some(state.set));
        let item = callback.take.first().ok_or("addon hand-in")?;
        let consumed: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(quantity),0)::bigint FROM game_quest_callback_consumptions WHERE transition_key=$1",
        ).bind(&callback.key).fetch_one(&h.pool).await?;
        assert_eq!(consumed, if claimed { i64::from(item.count) } else { 0 });
        let remaining: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
        ).bind(&item.item).fetch_one(&h.pool).await?;
        let fresh_batch = if reoffered {
            i64::from(item.count) + 1
        } else {
            0
        };
        assert_eq!(remaining, i64::from(claimed) + fresh_batch);
    }
    let completed: bool = sqlx::query_scalar(
        "SELECT coalesce((SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1),false)",
    ).bind(QUEST).fetch_one(&h.pool).await?;
    assert_eq!(
        completed,
        earned.len() == 3,
        "the second addon completes the outfit quest"
    );
    Ok(())
}
