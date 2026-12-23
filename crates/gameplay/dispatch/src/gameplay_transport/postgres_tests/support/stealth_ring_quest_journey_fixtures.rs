use super::fixture::{Harness, debug, id};
pub(super) use super::steel_helmet_quest_journey_fixtures::STEEL;
use super::steel_helmet_quest_journey_fixtures::steel;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
        SessionContinuity,
    },
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::QuestLogLines,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::{
    logout::LogoutResult,
    quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    },
    world_object::{UseDisposition, WorldObjectTarget},
    world_spatial::{
        CAPABILITY_DIAGONAL_MOVEMENT_V1,
        StepDirection::{self, East, North, NorthEast, NorthWest, South, SouthWest, West},
    },
};
use std::sync::Arc;

pub(super) enum Route {
    Pyramid,
    Hideout,
}

pub(super) struct Journey {
    pub(super) slug: &'static str,
    pub(super) quest: &'static str,
    pub(super) track: &'static str,
    pub(super) minimum: TilePos,
    pub(super) maximum: TilePos,
    pub(super) start: TilePos,
    pub(super) premium: bool,
    pub(super) route: Route,
    pub(super) tools: &'static [&'static str],
    pub(super) rewards: &'static [Reward],
}

pub(super) struct Reward {
    pub(super) key: &'static str,
    pub(super) marker: &'static str,
    pub(super) at: TilePos,
    pub(super) item: &'static str,
    pub(super) quantity: i64,
}

pub(super) const STEALTH: Journey = Journey {
    slug: "stealth_ring_quest",
    quest: "oteryn:quest.stealth_ring_quest",
    track: "oteryn:quest-progress/authored/stealth-ring/stage",
    minimum: tile(33294, 32270, -11),
    maximum: tile(33320, 32298, -7),
    start: tile(33313, 32281, -7),
    premium: true,
    route: Route::Pyramid,
    tools: &[],
    rewards: &[
        Reward {
            key: "oteryn:reward-claim.kv.stealhring1",
            marker: "oteryn:quest-progress/kv/stealhring1/claimed",
            at: tile(33315, 32277, -11),
            item: "oteryn:item.tibia.i3084",
            quantity: 1,
        },
        Reward {
            key: "oteryn:reward-claim.kv.stealhring2",
            marker: "oteryn:quest-progress/kv/stealhring2/claimed",
            at: tile(33315, 32282, -11),
            item: "oteryn:item.tibia.i3049",
            quantity: 1,
        },
    ],
};

pub(super) const fn tile(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

pub(super) async fn journey(admin: String, config: &Journey) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, config.slug, false, false).await?;
    let result = play(&h, config).await;
    h.cleanup().await?;
    result
}

async fn play(h: &Harness, config: &Journey) -> TestResult {
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let start = config.start;
    let world =
        super::source_world_crop::compiled_region(config.minimum, config.maximum, start, native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activation.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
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
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        2,
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let fresh = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&source)?.content;
    let log_index = journal
        .active()
        .quests()
        .iter()
        .position(|row| row.key == config.quest);
    assert!(log_index.is_none_or(|index| !journal.active().quests()[index].shown_in_quest_log));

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
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal).ok_or("quest log bounds")?);
    owner.premium_coordinator = config.premium.then_some(&premium);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 11, 13, 15, 16, 18, CAPABILITY_DIAGONAL_MOVEMENT_V1],
    )
    .ok_or("journey capabilities")?;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh character fence")?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    if config.premium {
        owner.admit_premium(id(40), session);
    }
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    for (index, item) in config.tools.iter().enumerate() {
        super::quest_world_callbacks_fixtures::input_item(
            &owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: oteryn_gameplay_quests::quest::world_callbacks::Position {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                item: (*item).to_owned(),
                count: 1,
            },
            90_000 + u64::try_from(index)?,
            true,
        )
        .await?;
    }

    checkpoint(&owner, &mut admitted, h, log_index, config, 0, 0).await?;
    if config.premium {
        owner.premium_coordinator = None;
        walk(&mut owner, &mut admitted, &[West]).await?;
        assert_eq!(position(&owner, admitted).await?, local(start));
        checkpoint(&owner, &mut admitted, h, log_index, config, 0, 0).await?;
        owner.premium_coordinator = Some(&premium);
        assert!(owner.session_premium_gate(session).await.premium_current());
    }
    match config.route {
        Route::Pyramid => stealth(&mut owner, &mut admitted, h, log_index, config).await?,
        Route::Hideout => steel(&mut owner, &mut admitted, h, log_index, config).await?,
    }

    let after_reward = position(&owner, admitted).await?;
    let mut successor = reconnect(&owner, admitted, h).await?;
    deps.initialize_player(
        &owner,
        successor.runtime_actor.ok_or("successor actor")?,
        successor.game_session_id,
    )
    .await;
    assert_eq!(position(&owner, successor).await?, after_reward);
    let count = config.rewards.len();
    checkpoint(&owner, &mut successor, h, log_index, config, 2, count).await?;
    let final_reward = config.rewards.last().ok_or("final reward")?;
    claim(
        &mut owner,
        &mut successor,
        final_reward.at,
        UseDisposition::NothingToUse,
    )
    .await?;
    checkpoint(&owner, &mut successor, h, log_index, config, 2, count).await
}

pub(super) fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    at: TilePos,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("bundle map")?;
    let key = placement_key(at, ordinal).ok_or("native placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend(key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

pub(super) async fn use_placement(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: TilePos,
    ordinal: u8,
    expected: UseDisposition,
) -> TestResult {
    let target = target(owner, at, ordinal)?;
    let actual = super::annihilator_route_fixtures::use_target(owner, admitted, &target).await?;
    assert_eq!(actual, expected, "{at:?}");
    Ok(())
}

pub(super) async fn claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: TilePos,
    expected: UseDisposition,
) -> TestResult {
    use_placement(owner, admitted, at, 1, expected).await
}

// Paths through the compiled Crystal placement regions. Each USE and STEP
// goes through the same gameplay ingress as a connected player.
async fn stealth(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    log_index: Option<usize>,
    config: &Journey,
) -> TestResult {
    walk(owner, admitted, &[West]).await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(33312, 32282, -8))
    );
    checkpoint(owner, admitted, h, log_index, config, 1, 0).await?;
    walk(
        owner,
        admitted,
        &[
            South, SouthWest, West, West, West, West, West, SouthWest, SouthWest, SouthWest,
            SouthWest, SouthWest, SouthWest,
        ],
    )
    .await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(33300, 32291, -9))
    );
    walk(
        owner,
        admitted,
        &[
            East, East, East, NorthEast, NorthEast, East, East, East, East, East, NorthEast,
            NorthEast, North, NorthEast, NorthEast, NorthEast,
        ],
    )
    .await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(33315, 32284, -10))
    );
    walk(
        owner,
        admitted,
        &[
            West, West, West, NorthWest, NorthWest, North, North, NorthWest, NorthWest,
        ],
    )
    .await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(33308, 32279, -11))
    );
    walk(owner, admitted, &[East, East, East, East, East, NorthEast]).await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(33314, 32278, -11))
    );
    checkpoint(owner, admitted, h, log_index, config, 2, 0).await?;
    claim(
        owner,
        admitted,
        config.rewards[0].at,
        UseDisposition::Committed,
    )
    .await?;
    checkpoint(owner, admitted, h, log_index, config, 2, 1).await?;
    walk(owner, admitted, &[South; 3]).await?;
    claim(
        owner,
        admitted,
        config.rewards[1].at,
        UseDisposition::Committed,
    )
    .await?;
    checkpoint(owner, admitted, h, log_index, config, 2, 2).await
}

pub(super) fn local(tile: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(tile.x),
        y: i32::from(tile.y),
        floor: -i16::from(tile.floor),
    }
}

pub(super) async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<MovementLocalPosition> {
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position())
}

pub(super) async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    steps: &[StepDirection],
) -> TestResult {
    for &step in steps {
        super::annihilator_route_fixtures::step(owner, admitted, step).await?;
    }
    Ok(())
}

pub(super) async fn checkpoint(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    log_index: Option<usize>,
    config: &Journey,
    stage: i64,
    claim_count: usize,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?;
    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(
        state.tracks().get(config.track).copied(),
        (stage > 0).then_some(stage)
    );
    assert_eq!(
        state
            .states()
            .get(config.quest)
            .is_some_and(|row| row.completed),
        claim_count == config.rewards.len(),
    );
    super::reward_journey_fixtures::wait_for_journal_query(admitted).await?;
    let command = admitted.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("quest log list reply absent".into());
    };
    assert!(log_index.is_none_or(|index| {
        entries
            .iter()
            .all(|entry| entry.quest_index as usize != index)
    }));

    let character = fence.character_id.as_bytes();
    let mut expected_items = config
        .tools
        .iter()
        .map(|item| ((*item).to_owned(), 1_i64))
        .collect::<Vec<_>>();
    let mut expected_claims = Vec::new();
    for (index, reward) in config.rewards.iter().enumerate() {
        let claimed = index < claim_count;
        assert_eq!(
            state.tracks().get(reward.marker).copied(),
            claimed.then_some(1)
        );
        if claimed {
            expected_items.push((reward.item.to_owned(), reward.quantity));
            expected_claims.push(reward.key.to_owned());
        }
    }
    expected_items.sort_unstable();
    expected_claims.sort_unstable();
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid
         ORDER BY claim_production_key",
    ).bind(character.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(claims, expected_claims);
    let mut items: Vec<(String, i64)> = sqlx::query_as(
        "SELECT definition_production_key, quantity::bigint FROM game_item_container_entries
         JOIN game_item_instances USING (item_instance_id) WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).fetch_all(&h.pool).await?;
    items.sort_unstable();
    assert_eq!(items, expected_items);
    let texts: Vec<String> = sqlx::query_scalar(
        "SELECT text FROM game_item_texts JOIN game_item_container_entries USING (item_instance_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_all(&h.pool)
    .await?;
    if matches!(config.route, Route::Hideout) && claim_count == config.rewards.len() {
        use sha2::{Digest, Sha256};
        let [text] = texts.as_slice() else {
            return Err("expected the Steel Helmet book's single native text".into());
        };
        assert_eq!(text.len(), 70);
        assert_eq!(
            Sha256::digest(text.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "3d95b7c96da6a14a36118fbbd5a8397239e7e3cc9931c5f60f65d136bd72ff27"
        );
    } else {
        assert!(texts.is_empty());
    }
    let states: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM game_character_quest_obligations WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(states, vec!["CONSUMED".to_owned(); claim_count]);
    Ok(())
}

async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    h: &Harness,
) -> TestResult<AdmittedSession> {
    let prior = owner
        .current_quest_fence(old.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("predecessor fence")?;
    assert_eq!(
        owner.logout_session(old).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, old.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("successor fence")?;
    assert_eq!(fence.character_id, prior.character_id);
    assert_eq!(
        fence.character_lease_generation,
        prior.character_lease_generation + 1
    );
    let decided = owner.read_admission_position(fence).await.map_err(debug)?;
    assert!(matches!(decided, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &decided)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &decided, fence));
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: old.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..old
    };
    owner.admit_progression_session(&mut successor).await;
    owner.admit_premium(id(40), session);
    owner.admit_quest_session(&successor).await;
    Ok(successor)
}
