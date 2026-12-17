//! PostgreSQL admission and observations for the two single-claim journeys.
use super::desert_earned_route_fixtures::{step, walk_to_adjacent};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::wire;
use super::questpc8_authored_programmes_fixtures::use_target;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::world_reward_claims;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::sync::Arc;

pub(super) struct RewardJourney {
    pub quest: &'static str,
    pub track: &'static str,
    pub claim: &'static str,
    pub start: TilePos,
    pub step: StepDirection,
    pub landing: TilePos,
}

pub(super) const fn cell(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

fn local(at: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

pub(super) fn run(name: &'static str, journey: RewardJourney) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "reward_journey", false, false).await?;
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
            play(h, journey).await
        })
        .await?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn play(h: &Harness, journey: RewardJourney) -> TestResult {
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    assert!(loaded.catalogue().track(journey.track).is_some());
    let log = load_embedded_quest_log(&loaded)?.content;
    let index = log
        .active()
        .quests()
        .iter()
        .position(|q| q.key == journey.quest);
    assert!(index.is_none_or(|i| !log.active().quests()[i].shown_in_quest_log));
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let source_claims: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/interactions/reward_claims/reward-claims-00000-00099.json"
    )))?;
    let definition = source_claims["records"]
        .as_array()
        .ok_or("shipped reward records")?
        .iter()
        .find(|record| record["definition"]["identity"]["key"] == journey.claim)
        .ok_or("shipped reward definition")?;
    let placements = definition["definition"]["placements"]
        .as_array()
        .ok_or("reward placements")?;
    assert_eq!(placements.len(), 1);
    let source = &placements[0]["source_binding"]["project_position"];
    let chest = cell(
        u16::try_from(source["x"].as_u64().ok_or("reward x")?)?,
        u16::try_from(source["y"].as_u64().ok_or("reward y")?)?,
        -i8::try_from(source["z"].as_u64().ok_or("reward z")?)?,
    );
    let reward = placements[0]["reward"]["items"]
        .as_array()
        .ok_or("reward items")?;
    assert_eq!(reward.len(), 1);
    let reward_key = reward[0]["item"]["key"].as_str().ok_or("reward item")?;
    let quantity = u32::try_from(reward[0]["count"].as_u64().ok_or("reward quantity")?)?;
    let [start, landing] = [journey.start, journey.landing];
    let world = super::source_world_crop::compiled_regions(
        cell(
            start.x.min(chest.x).min(landing.x),
            start.y.min(chest.y).min(landing.y),
            start.floor.min(chest.floor),
        ),
        cell(
            start.x.max(chest.x).max(landing.x),
            start.y.max(chest.y).max(landing.y),
            start.floor.max(chest.floor),
        ),
        start,
        native,
    )?;
    let claims =
        world_reward_claims::bind_embedded_reward_claims(world.base().as_ref(), &|_| true)?;
    let claim = claims
        .served
        .iter()
        .find(|c| c.key.as_str() == journey.claim)
        .ok_or("native reward selector missing from source map")?;
    let [placement] = claim.placements.as_slice() else {
        return Err("expected a single native reward placement".into());
    };
    let mut source = world.base().digest().to_vec();
    source.extend_from_slice(&placement.bundle_placement_key.to_be_bytes());
    let target = WorldObjectTarget {
        placement: source,
        expected_revision: 0,
    };

    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = local(start);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
    )?;
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;

    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16])
            .ok_or("journey capabilities")?;
    admit(&owner, &mut admitted, &request, None).await?;
    let initial_fence = admitted.item_fence.ok_or("initial fence")?;
    let character = initial_fence.character_id;
    assert_eq!(position(&owner, &admitted).await?, start);
    let bag = || async {
        let view = h
            .root
            .read_character_backpack(&authority, character)
            .await
            .map_err(debug)?
            .ok_or("admitted backpack")?;
        Ok::<_, Box<dyn std::error::Error>>(
            view.entries
                .into_iter()
                .map(|entry| {
                    let item = entry.item;
                    (
                        item.definition.production_key,
                        item.quantity,
                        item.item_instance_id,
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    let mut expected_bag = sorted(bag().await?);
    assert!(expected_bag.iter().all(|(key, _, _)| key != reward_key));
    assert_progress(h, &admitted, &journey, false).await?;

    step(&mut owner, &mut admitted, journey.step).await?;
    assert_eq!(position(&owner, &admitted).await?, local(landing));
    assert_progress(h, &admitted, &journey, false).await?;
    assert!(
        !walk_to_adjacent(&mut owner, &mut admitted, local(chest))
            .await?
            .is_empty()
    );
    assert_progress(h, &admitted, &journey, false).await?;
    assert_eq!(sorted(bag().await?), expected_bag);
    assert_journal_hidden(&owner, &mut admitted, index).await?;

    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(&mut owner, &mut admitted, command, &target).await?,
        UseDisposition::Committed
    );
    assert_progress(h, &admitted, &journey, true).await?;
    assert_journal_hidden(&owner, &mut admitted, index).await?;
    let rewarded = bag().await?;
    let (key, count, instance) = rewarded
        .iter()
        .find(|(key, _, _)| key == reward_key)
        .ok_or("minted quest reward")?;
    assert_eq!(*count, quantity);
    expected_bag.push((key.clone(), *count, *instance));
    expected_bag.sort();
    assert_eq!(sorted(rewarded), expected_bag);

    let saved = position(&owner, &admitted).await?;
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let (session, request) = super::full_world_support::relogin_request(h).await?;
    assert_ne!(session, admitted.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await
        .map_err(debug)?;
    assert_eq!(
        current.current_character_lease().generation(),
        initial_fence.character_lease_generation + 1
    );
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reserved).map_err(debug)?
    };
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor transport")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        item_fence: None,
        ..admitted
    };
    admit(&owner, &mut successor, &request, Some(saved)).await?;
    assert_eq!(position(&owner, &successor).await?, saved);
    assert_progress(h, &successor, &journey, true).await?;
    assert_journal_hidden(&owner, &mut successor, index).await?;
    assert_eq!(sorted(bag().await?), expected_bag);
    let command = successor.continuity.next_command_id;
    assert_eq!(
        use_target(&mut owner, &mut successor, command, &target).await?,
        UseDisposition::NothingToUse
    );
    assert_progress(h, &successor, &journey, true).await?;
    assert_journal_hidden(&owner, &mut successor, index).await?;
    assert_eq!(sorted(bag().await?), expected_bag);
    Ok(())
}

fn sorted<T: Ord>(mut entries: Vec<T>) -> Vec<T> {
    entries.sort();
    entries
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<MovementLocalPosition> {
    super::full_world_support::position(owner, admitted.runtime_actor.ok_or("actor")?).await
}

async fn admit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
    saved: Option<MovementLocalPosition>,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let transport = admitted.controller.ok_or("controller")?.transport;
    let (outcome, item_fence, decided) =
        Box::pin(owner.initialize_first_entry(request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    let decided = decided.ok_or("admission position")?;
    if saved.is_some() {
        assert!(matches!(decided, AdmissionPosition::Stored(_)));
    } else {
        assert!(matches!(decided, AdmissionPosition::FirstLogin));
    }
    admitted.first_entry = outcome;
    admitted.item_fence = item_fence;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("admitted session")?;
    assert!(owner.track_restored(session, actor, &decided, fence));
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    Ok(())
}

async fn assert_progress(
    h: &Harness,
    admitted: &AdmittedSession,
    journey: &RewardJourney,
    completed: bool,
) -> TestResult {
    let character = admitted.item_fence.ok_or("item fence")?.character_id;
    let (track, states, completions, claims, mints): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
           coalesce((SELECT value FROM game_character_quest_tracks WHERE character_id=$1::uuid AND track_key=$2),0),
           (SELECT count(*) FROM game_character_quest_states WHERE character_id=$1::uuid AND quest_key=$3 AND completed_character_revision IS NOT NULL),
           (SELECT count(*) FROM game_character_quest_receipts WHERE character_id=$1::uuid AND quest_key=$3 AND completes),
           (SELECT count(*) FROM game_reward_claims WHERE character_id=$1::uuid AND claim_production_key=$4),
           (SELECT count(*) FROM game_reward_claim_mint_receipts)",
    )
    .bind(crate::gameplay_transport::canonical_uuid(character.as_bytes()))
    .bind(journey.track)
    .bind(journey.quest)
    .bind(journey.claim)
    .fetch_one(&h.pool)
    .await?;
    let expected = i64::from(completed);
    assert_eq!([track, states, completions, claims, mints], [expected; 5]);
    Ok(())
}

async fn assert_journal_hidden(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    index: Option<usize>,
) -> TestResult {
    super::reward_journey_fixtures::wait_for_journal_query(admitted).await?;
    let query = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        query,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("expected quest log list".into());
    };
    // These donor quests are script-only. Completion is durable while the
    // production journal keeps their catalogue entries hidden.
    assert!(index.is_none_or(|i| entries.iter().all(|entry| entry.quest_index as usize != i)));
    Ok(())
}
