//! Source-map journeys for the classic, hidden reward-only quests.
use super::fixture::{Harness, debug, id, run};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, annihilator_route_fixtures,
    classic_quest_parity_fixtures, full_world_support, quest_catalogue_chests_fixtures,
    quest_world_callbacks_fixtures, rust_lottery_fixtures, source_world_crop,
};
use crate::content::{CollisionClass, LogicalCell, channel_content_pin::ChannelContentPin};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::WorldId;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
        SessionContinuity,
    },
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::{QUEST_LOG_QUERY_WINDOW, QuestLogLines},
};
use crate::map::{
    floor::{Cell, Ground, resolve_landing},
    overlay::TilePos,
    view::MapFacts,
};
use crate::movement::CardinalStep;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::{
    logout::LogoutResult,
    quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    },
    world_object::{
        MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
        encode_item_use_intent,
    },
    world_spatial::StepDirection::{self, East, North, South, West},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque, btree_map::Entry},
    num::NonZeroU64,
    sync::Arc,
    time::Duration,
};

pub(super) const fn tile(x: u16, y: u16, z: i8) -> TilePos {
    TilePos { x, y, floor: -z }
}

pub(super) struct Stage {
    dig: Option<(u16, TilePos, StepDirection)>,
    landing: TilePos,
}

impl Stage {
    pub(super) const fn walk_to(landing: TilePos) -> Self {
        Self { dig: None, landing }
    }

    pub(super) const fn dig(
        tool: u16,
        source: TilePos,
        enter: StepDirection,
        landing: TilePos,
    ) -> Self {
        Self {
            dig: Some((tool, source, enter)),
            landing,
        }
    }
}

pub(super) struct Route<'a> {
    pub slug: &'static str,
    pub start: TilePos,
    pub minimum: TilePos,
    pub maximum: TilePos,
    pub stages: &'a [Stage],
}

pub(super) fn journey(route: Route<'_>) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, route.slug, false, false).await?;
        eprintln!("POSTGRES_CASE_STARTED {}_full_journey", route.slug);
        let result = play(&h, &route).await;
        h.cleanup().await?;
        result
    })
}

async fn play(h: &Harness, route: &Route<'_>) -> TestResult {
    let definitions: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = format!("oteryn:quest.{}_quest", route.slug);
    let definition = definitions["records"]
        .as_array()
        .ok_or("quest definitions")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["identity"]["key"] == quest)
        .ok_or("source quest definition")?;
    assert_eq!(definition["kind"], "reward_only");
    assert_eq!(definition["shown_in_quest_log"], false);
    assert_eq!(
        definition["requirements"],
        serde_json::json!({"min_level": 0, "premium": false})
    );
    let claims = definition["claims"].as_array().ok_or("quest claims")?;
    assert_eq!(claims.len(), 1);
    let claim = claims[0]["key"].as_str().ok_or("source claim")?;
    let mut chests: Vec<_> = quest_catalogue_chests_fixtures::cases_including(|key| key == claim)?
        .into_iter()
        .filter(|chest| chest.claim == claim)
        .collect();
    assert_eq!(chests.len(), 1);
    let chest = chests.pop().ok_or("source chest")?;
    assert!(chest.servable);

    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world =
        source_world_crop::compiled_regions(route.minimum, route.maximum, route.start, native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let digest = generation.identity().server_artifact_digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        digest,
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (
            i32::from(route.start.x),
            i32::from(route.start.y),
            -i16::from(route.start.floor),
        ),
    );
    let room = rust_lottery_fixtures::bundle_action_room(
        activation.qualified_room(),
        &world,
        world_id,
        &cells,
    )?;
    let deps = Dependencies::with_content(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(digest.as_slice()).bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;

    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let journal_index = log
        .active()
        .quests()
        .iter()
        .position(|entry| entry.key == quest);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);

    let mut player = deps.admitted;
    let session = player.game_session_id;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(session).await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("admitted character")?;
    assert!(matches!(
        owner.read_admission_position(fence).await.map_err(debug)?,
        AdmissionPosition::FirstLogin
    ));
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    player.first_entry = FirstEntryOutcome::Positioned;
    player.item_fence = Some(fence.item_fence());
    player.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            digest,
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
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: full_world_support::BACKPACK.into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    owner.admit_progression_session(&mut player).await;
    owner.admit_quest_session(&player).await;
    deps.initialize(&owner).await;
    assert_position(&owner, &player, route.start).await?;

    let tools = route
        .stages
        .iter()
        .filter_map(|stage| stage.dig.map(|(tool, _, _)| tool))
        .collect::<std::collections::BTreeSet<_>>();
    for (index, tool) in tools.into_iter().enumerate() {
        classic_quest_parity_fixtures::supply(
            &owner,
            &player,
            &format!("oteryn:item.tibia.i{tool}"),
            Position {
                x: route.start.x,
                y: route.start.y,
                floor: route.start.floor,
            },
            100 + u64::try_from(index)?,
            1,
        )
        .await?;
    }

    let before = inventory(h).await?;
    let mut expected = before.clone();
    expected.push((chest.root.clone(), i64::from(chest.quantity), None));
    expected.extend(
        chest
            .contents
            .iter()
            .map(|(key, quantity, _)| (key.clone(), *quantity, Some(chest.root.clone()))),
    );
    expected.sort();
    assert_state(h, &owner, &mut player, journal_index, &[], &before).await?;

    for stage in route.stages {
        if let Some((tool, source, enter)) = stage.dig {
            let object = target(&owner, source, 0)?;
            let item = native
                .item_index()
                .and_then(|index| {
                    index.definition_ref(
                        "Item",
                        &format!("oteryn:item.tibia.i{tool}"),
                        "definition-r1",
                    )
                })
                .ok_or("native tool")?;
            let payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(NonZeroU64::MIN),
                use_with: None,
                use_with_position: None,
                use_with_map_item: Some(MapUseTarget::Object(object)),
            })
            .map_err(debug)?;
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(2))
                .ok_or("owner clock")?;
            let (next, disposition, _) = rust_lottery_fixtures::exchange(
                &owner,
                player,
                player.continuity.next_command_id,
                &payload,
                Some(item),
                None,
            )
            .await?;
            player = next;
            assert_eq!(
                disposition,
                UseDisposition::Committed,
                "access USE at {source:?}"
            );
            assert_state(h, &owner, &mut player, journal_index, &[], &before).await?;
            annihilator_route_fixtures::step(&mut owner, &mut player, enter).await?;
        } else {
            let current =
                full_world_support::position(&owner, player.runtime_actor.ok_or("journey actor")?)
                    .await?;
            let start = (current.x, current.y, i32::from(current.floor));
            for direction in walk_route(&owner, route, start, stage.landing)? {
                annihilator_route_fixtures::step(&mut owner, &mut player, direction).await?;
            }
        }
        assert_position(&owner, &player, stage.landing).await?;
        assert_state(h, &owner, &mut player, journal_index, &[], &before).await?;
    }

    let (x, y, floor) = chest.position;
    let source = TilePos { x, y, floor };
    let source_tile = world
        .base()
        .tile(x, y, floor)
        .ok_or("retained reward tile")?;
    let ordinal =
        super::qc_pinned_world::ordinal(source_tile, chest.appearance, Some(chest.unique))?;
    let reward = target(&owner, source, ordinal)?;
    assert_eq!(
        annihilator_route_fixtures::use_target(&mut owner, &mut player, &reward).await?,
        UseDisposition::Committed,
        "source reward USE at {source:?}"
    );
    let consumed = [claim.to_owned()];
    assert_state(h, &owner, &mut player, journal_index, &consumed, &expected).await?;

    let exit =
        full_world_support::position(&owner, player.runtime_actor.ok_or("journey actor")?).await?;
    assert_eq!(
        owner.logout_session(player).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let successor = full_world_support::relogin(h).await?;
    assert_ne!(successor, session);
    let next = store.current_session(successor).await?;
    assert_eq!(
        next.current_character_lease().generation(),
        current.current_character_lease().generation() + 1
    );
    let fence = owner
        .current_quest_fence(successor)
        .await
        .map_err(debug)?
        .ok_or("successor character")?;
    let position = owner.read_admission_position(fence).await.map_err(debug)?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let reserved = owner
        .runtime
        .lock()
        .await
        .reserve_fresh_session(successor)
        .map_err(debug)?;
    let actor = owner.commit_runtime_player(reserved).await.map_err(debug)?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(actor, successor, next.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, successor, &position)
            .await
            .map_err(debug)?;
    }
    assert!(owner.track_restored(successor, actor, &position, fence));
    player = AdmittedSession {
        game_session_id: successor,
        runtime_actor: Some(actor),
        item_fence: Some(fence.item_fence()),
        controller: Some(ControllerBinding {
            transport: next.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            selected_capabilities: player.continuity.selected_capabilities,
            connection_generation: next.current_connection_generation().get(),
            ..SessionContinuity::FRESH
        },
        ..player
    };
    owner.admit_progression_session(&mut player).await;
    owner.admit_quest_session(&player).await;
    deps.initialize_player(&owner, actor, successor).await;
    assert_eq!(full_world_support::position(&owner, actor).await?, exit);
    assert_state(h, &owner, &mut player, journal_index, &consumed, &expected).await?;
    let reward = target(&owner, source, ordinal)?;
    assert_eq!(
        annihilator_route_fixtures::use_target(&mut owner, &mut player, &reward).await?,
        UseDisposition::NothingToUse,
        "the consumed RewardClaim refuses a fresh command under the successor lease"
    );
    assert_state(h, &owner, &mut player, journal_index, &consumed, &expected).await
}

// Pick a walk through the qualified collision and stair facts. The production
// STEP dispatcher still admits every command and the journey asserts each landing.
fn walk_route(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    route: &Route<'_>,
    start: Cell,
    landing: TilePos,
) -> TestResult<Vec<StepDirection>> {
    let cells = owner.effective_movement_cells();
    let map = owner.bundle_map().ok_or("source map")?;
    let goal = (
        i32::from(landing.x),
        i32::from(landing.y),
        -i32::from(landing.floor),
    );
    let ground = |(x, y, z)| match cells.index().lookup(cells.scope(), LogicalCell { x, y, z }) {
        Ok(CollisionClass::Walkable) => Ground::Walkable,
        Ok(CollisionClass::Blocked) => Ground::Blocked,
        Err(_) => Ground::Absent,
    };
    let mut parents = BTreeMap::from([(start, (start, North))]);
    let mut pending = VecDeque::from([start]);
    while let Some(at) = pending.pop_front() {
        if at == goal {
            let mut steps = Vec::new();
            let mut current = at;
            while current != start {
                let (parent, direction) = parents[&current];
                steps.push(direction);
                current = parent;
            }
            steps.reverse();
            return Ok(steps);
        }
        for (wire, movement) in [
            (North, CardinalStep::North),
            (East, CardinalStep::East),
            (South, CardinalStep::South),
            (West, CardinalStep::West),
        ] {
            let Ok(next) = resolve_landing(&map.floors, ground, |_| true, at, movement) else {
                continue;
            };
            if next != goal && next.2 != start.2
                || !(i32::from(route.minimum.x)..=i32::from(route.maximum.x)).contains(&next.0)
                || !(i32::from(route.minimum.y)..=i32::from(route.maximum.y)).contains(&next.1)
            {
                continue;
            }
            if let Entry::Vacant(parent) = parents.entry(next) {
                parent.insert((at, wire));
                pending.push_back(next);
            }
        }
    }
    Err(format!("no source walk from {start:?} to {landing:?}").into())
}

fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    tile: TilePos,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("source map")?;
    let key = crate::map::view::placement_key(tile, ordinal).ok_or("source placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn assert_position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
    at: TilePos,
) -> TestResult {
    assert_eq!(
        full_world_support::position(owner, player.runtime_actor.ok_or("journey actor")?).await?,
        crate::foundation::MovementLocalPosition {
            x: i32::from(at.x),
            y: i32::from(at.y),
            floor: -i16::from(at.floor)
        },
    );
    Ok(())
}

type Item = (String, i64, Option<String>);

async fn inventory(h: &Harness) -> TestResult<Vec<Item>> {
    let mut items = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity::bigint,parent.definition_production_key
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         LEFT JOIN game_item_nested_entries n ON n.item_instance_id=i.item_instance_id
         LEFT JOIN game_item_instances parent ON parent.item_instance_id=n.parent_item_instance_id
         WHERE i.lifecycle=1",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .fetch_all(&h.pool)
    .await?;
    items.sort();
    Ok(items)
}

async fn assert_state(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    journal_index: Option<usize>,
    consumed: &[String],
    items: &[Item],
) -> TestResult {
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid
         ORDER BY claim_production_key",
    ).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    // The personal once-claim is the completion state of this reward-only quest.
    assert_eq!(claims, consumed);
    let minted: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claim_mint_receipts WHERE character_id=encode($1,'hex')::uuid
         ORDER BY claim_production_key",
    ).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(minted, consumed);
    assert_eq!(inventory(h).await?, items);
    // Keep the real per-session throttle and advance the test clock only when
    // all query slots are in use. Resume before issuing the wire command or SQL.
    let mut queries = player.continuity.quest_log.queries;
    if !queries.admit(tokio::time::Instant::now()) {
        tokio::time::pause();
        tokio::time::advance(QUEST_LOG_QUERY_WINDOW).await;
        tokio::time::resume();
    }
    let command = player.continuity.next_command_id;
    let reply = quest_world_callbacks_fixtures::wire(
        owner,
        player,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let log = decode_quest_log(&reply).map_err(debug)?;
    let Some(QuestLogView::List(entries)) = log.view else {
        return Err(format!("quest log command {command} did not return a list: {log:?}").into());
    };
    assert!(journal_index.is_none_or(|index| {
        entries
            .iter()
            .all(|entry| entry.quest_index as usize != index)
    }));
    Ok(())
}
