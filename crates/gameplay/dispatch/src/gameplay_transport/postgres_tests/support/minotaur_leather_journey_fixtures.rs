//! Follow the retained Thais raft to the one-use box.
use super::fixture::{Harness, debug, id, run};
use super::full_world_support::{self, BACKPACK};
use super::quest_world_callbacks_fixtures::wire;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::quest_log::{
    CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView,
    decode_quest_log, encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_ITEM_USE_V1, UseDisposition, WorldObjectTarget,
};
use oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1;
use oteryn_protocol_oteryn::world_spatial::StepDirection::West;
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.minotaur_leather_quest";
const CLAIM: &str = "oteryn:reward-claim.kv.minotaurleatherquest";
const TRACK: &str = "oteryn:quest-progress/kv/minotaurleatherquest/claimed";

pub(super) fn journey() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "minotaur_leather", false, false).await?;
        let result = play(&h).await;
        h.cleanup().await?;
        result
    })
}

async fn play(h: &Harness) -> TestResult {
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = &definitions["records"][59]["definition"];
    assert_eq!(quest["identity"]["key"], QUEST);
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(quest["shown_in_quest_log"], false);
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level": 0, "premium": false})
    );
    let [claim] = quest["claims"].as_array().ok_or("quest claims")?.as_slice() else {
        return Err("expected one declared raft claim".into());
    };
    assert_eq!(claim["key"], CLAIM);
    let selected = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|chest| chest.claim == CLAIM)
        .collect::<Vec<_>>();
    let [chest] = selected.as_slice() else {
        return Err("expected one raft placement".into());
    };
    assert!(chest.servable && chest.contents.is_empty());
    let (x, y, floor) = chest.position;
    let tile = |x, y| TilePos { x, y, floor };
    let start = tile(x + 4, y - 1);
    let approach = tile(x + 1, y - 1);
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let mut player = deps.admitted;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            player.world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::world(tile(x, y - 1), tile(start.x, y), start, native)?;
    let claims = crate::content::world_reward_claims::bind_embedded_reward_claims(
        world.base().as_ref(),
        &|item| {
            native
                .item_policy(item.key().as_str(), item.revision().as_str())
                .is_some_and(|policy| policy.record().admission.materializable)
        },
    )?;
    let [placement] = claims
        .served
        .iter()
        .find(|claim| claim.key.as_str() == CLAIM)
        .ok_or("native raft claim")?
        .placements
        .as_slice()
    else {
        return Err("expected one native raft box".into());
    };
    assert_eq!(
        (placement.cell.x, placement.cell.y, placement.cell.floor),
        chest.position
    );
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let server_digest = generation.identity().server_artifact_digest();
    let pin = ChannelContentPin::from_activation(
        player.world_id,
        1,
        server_digest,
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        player.world_id,
        player.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        1,
        pin,
    )
    .map_err(debug)?;
    let reserved = runtime
        .reserve_fresh_session(player.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let sessions = FreshAdmissionStore::from_root(h.root.clone());
    let current = sessions
        .current_session(player.game_session_id)
        .await
        .map_err(debug)?;
    runtime
        .bind_attacker_lease(
            deps.actor,
            player.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let journal_index = log
        .active()
        .quests()
        .iter()
        .position(|entry| entry.key == QUEST);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    let fence = owner
        .current_quest_fence(player.game_session_id)
        .await
        .map_err(|()| "first admission fence")?
        .ok_or("first admission")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server_digest,
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: BACKPACK.into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    player.runtime_actor = Some(deps.actor);
    player.first_entry = FirstEntryOutcome::Positioned;
    player.item_fence = Some(fence.item_fence());
    player.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_PACED_MOVEMENT_V1,
            CAPABILITY_ITEM_USE_V1,
            CAPABILITY_QUEST_LOG_V1,
        ],
    )
    .ok_or("raft capabilities")?;
    owner.admit_progression_session(&mut player).await;
    owner.admit_quest_session(&player).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        player.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));
    assert_eq!(
        full_world_support::position(&owner, deps.actor).await?,
        movement_position(start)
    );

    assert_claim(h, &owner, &player, chest, false).await?;
    let map = owner.bundle_map().ok_or("raft map")?;
    let key = placement.bundle_placement_key;
    let mut selector = map.overlay.base().digest().to_vec();
    selector.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement: selector,
        expected_revision: map.facts.object_revision(key),
    };
    // Walk the approach explicitly. Using the box from here would auto-walk to it.
    for _ in approach.x..start.x {
        super::annihilator_route_fixtures::step(&mut owner, &mut player, West).await?;
    }
    assert_eq!(
        full_world_support::position(&owner, deps.actor).await?,
        movement_position(approach)
    );
    assert_journal(&owner, &mut player, journal_index).await?;
    assert_claim(h, &owner, &player, chest, false).await?;

    assert_eq!(
        use_box(&mut owner, &mut player, &target).await?,
        UseDisposition::Committed
    );
    let reward = assert_claim(h, &owner, &player, chest, true).await?;
    assert_journal(&owner, &mut player, journal_index).await?;
    assert_eq!(
        owner.logout_session(player).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let session = full_world_support::relogin(h).await?;
    assert_ne!(session, player.game_session_id);
    let current = sessions.current_session(session).await.map_err(debug)?;
    let successor_fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "successor fence")?
        .ok_or("successor admission")?;
    assert_eq!(successor_fence.character_id, fence.character_id);
    assert_eq!(
        successor_fence.character_lease_generation,
        fence.character_lease_generation + 1
    );
    let restored = owner
        .read_admission_position(successor_fence)
        .await
        .map_err(|()| "successor position")?;
    assert!(matches!(restored, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &restored)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &restored, successor_fence));
    let mut relogged = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        item_fence: Some(successor_fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: player.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..player
    };
    owner.admit_progression_session(&mut relogged).await;
    owner.admit_quest_session(&relogged).await;
    deps.initialize_player(&owner, actor, session).await;
    assert_eq!(
        full_world_support::position(&owner, actor).await?,
        movement_position(approach)
    );
    assert_journal(&owner, &mut relogged, journal_index).await?;
    assert_eq!(
        assert_claim(h, &owner, &relogged, chest, true).await?,
        reward
    );
    assert_eq!(
        use_box(&mut owner, &mut relogged, &target).await?,
        UseDisposition::NothingToUse
    );
    assert_eq!(
        assert_claim(h, &owner, &relogged, chest, true).await?,
        reward
    );
    assert_eq!(
        owner.logout_session(relogged).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    Ok(())
}

fn movement_position(tile: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(tile.x),
        y: i32::from(tile.y),
        floor: -i16::from(tile.floor),
    }
}

async fn use_box(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    target: &WorldObjectTarget,
) -> TestResult<UseDisposition> {
    let command = player.continuity.next_command_id;
    super::questpc8_authored_programmes_fixtures::use_target(owner, player, command, target).await
}

async fn assert_journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    index: Option<usize>,
) -> TestResult {
    let command = player.continuity.next_command_id;
    let result = wire(
        owner,
        player,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&result).map_err(debug)?.view else {
        return Err("expected the production quest list".into());
    };
    // The source definition marks this reward-only quest hidden.
    assert!(
        entries
            .iter()
            .all(|entry| Some(entry.quest_index as usize) != index)
    );
    Ok(())
}

async fn assert_claim(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
    chest: &super::quest_catalogue_chests_fixtures::CatalogueChest,
    claimed: bool,
) -> TestResult<Option<[u8; 16]>> {
    let character = player.item_fence.ok_or("character fence")?.character_id;
    let bag = h
        .root
        .read_character_backpack(owner.character, character)
        .await
        .map_err(debug)?
        .ok_or("starter backpack")?;
    assert_eq!(bag.entries.len(), usize::from(claimed));
    let reward = bag.entries.first().map(|entry| {
        assert_eq!(entry.item.definition.production_key, chest.root);
        assert_eq!(entry.item.quantity, chest.quantity);
        entry.item.item_instance_id
    });
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT
           (SELECT count(*) FROM game_reward_claims
            WHERE character_id = encode($1,'hex')::uuid AND claim_production_key = $2),
           (SELECT count(*) FROM game_reward_claim_mint_receipts
            WHERE character_id = encode($1,'hex')::uuid AND claim_production_key = $2)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(CLAIM)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(counts, (i64::from(claimed), i64::from(claimed)));
    let state = h
        .root
        .read_character_quest_state(owner.character, character)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(TRACK).copied(), claimed.then_some(1));
    assert_eq!(
        state.states().get(QUEST).is_some_and(|row| row.completed),
        claimed
    );
    Ok(reward)
}
