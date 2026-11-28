use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::Duration,
};

use super::fixture::{Harness, debug, id, run};
use super::quest_catalogue_chests_fixtures::{CatalogueChest, cases_including};
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{
    CollisionClass, LogicalCell, channel_content_pin::ChannelContentPin,
    native_gameplay::NativeGameplayState,
};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
        SessionContinuity,
    },
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::QuestLogLines,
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
        COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
        encode_use_intent,
    },
    world_spatial::StepDirection,
};
use serde_json::Value;

const SCALE_ARMOR: &str = "oteryn:quest.scale_armor_quest";

pub(super) fn run_scale_armor() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("scale-armor-quest", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "scale_armor_journey", false, false)
                .await?;
            let result = scale_armor(&h).await;
            h.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED scale_armor_quest_full_journey");
            Ok(())
        })
    })
}

const fn pos(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

fn cell(p: MovementLocalPosition) -> Cell {
    (p.x, p.y, i32::from(p.floor))
}

struct Journey {
    chest: CatalogueChest,
}

impl Journey {
    fn load() -> TestResult<Self> {
        let shard: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/quests/definitions/quests-00000-00099.json"
        )))?;
        let definition = shard["records"]
            .as_array()
            .ok_or("quest records")?
            .iter()
            .map(|row| &row["definition"])
            .find(|row| row["identity"]["key"] == SCALE_ARMOR)
            .ok_or("quest definition")?;
        assert_eq!(definition["kind"], "reward_only");
        assert_eq!(definition["requirements"]["min_level"], 0);
        assert_eq!(definition["requirements"]["premium"], false);
        assert_eq!(definition["shown_in_quest_log"], false);
        let claims = definition["claims"].as_array().ok_or("quest claims")?;
        assert_eq!(claims.len(), 1);
        let chests = cases_including(|key| claims.iter().any(|r| r["key"] == key))?
            .into_iter()
            .filter(|chest| claims.iter().any(|r| r["key"] == chest.claim))
            .collect::<Vec<_>>();
        let [chest]: [CatalogueChest; 1] =
            chests.try_into().map_err(|_| "single Scale Armor chest")?;
        assert!(chest.servable);
        Ok(Self { chest })
    }

    async fn log(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        player: &mut AdmittedSession,
        journal_index: Option<u32>,
    ) -> TestResult {
        let command = player.continuity.next_command_id;
        let reply = wire(
            owner,
            player,
            command,
            COMMAND_TYPE_QUEST_LOG_QUERY,
            encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
        )
        .await?;
        let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view
        else {
            return Err("quest log list reply missing".into());
        };
        // Classic reward-only quests are hidden in the source quest log.
        assert!(
            entries
                .iter()
                .all(|entry| Some(entry.quest_index) != journal_index),
            "{}",
            SCALE_ARMOR
        );
        Ok(())
    }
}

async fn scale_armor(h: &Harness) -> TestResult {
    let journey = Journey::load()?;
    let chest = &journey.chest;
    let dig =
        super::classic_quest_parity_fixtures::access("classic-quest-access/scale-armor-shovel")
            .ok_or("Scale Armor shovel placement")?;
    let well =
        super::classic_quest_parity_fixtures::access("classic-quest-access/scale-armor-well-32354")
            .ok_or("Scale Armor well placement")?;
    with_journey(
        h,
        dig.start,
        |native| {
            compiled_world(
                native,
                dig.start,
                pos(32320, 32118, -9),
                pos(32368, 32185, -7),
            )
        },
        async |owner, player, journal_index, deps| {
            assert_scale_state(h, owner, chest, false, false).await?;
            Journey::log(owner, player, journal_index).await?;

            let capabilities = player.continuity.selected_capabilities;
            super::classic_quest_parity_fixtures::access_exercise(owner, player, h, dig).await?;
            player.continuity.selected_capabilities = capabilities;
            super::annihilator_route_fixtures::step(owner, player, StepDirection::East).await?;
            let basement = Position {
                floor: dig.source.floor - 1,
                ..dig.source
            };
            assert_eq!(at(owner, player).await?, local(basement));
            assert_scale_state(h, owner, chest, true, false).await?;
            Journey::log(owner, player, journal_index).await?;

            walk(owner, player, well.start).await?;
            assert_eq!(
                use_at(owner, player, well.source, well.ordinal).await?,
                UseDisposition::Committed
            );
            assert_eq!(at(owner, player).await?, local(well.destination));
            assert_scale_state(h, owner, chest, true, false).await?;
            Journey::log(owner, player, journal_index).await?;

            let (claim_pos, ordinal) = bound_chest(owner, chest)?;
            walk(
                owner,
                player,
                Position {
                    x: claim_pos.x - 1,
                    y: well.destination.y,
                    ..claim_pos
                },
            )
            .await?;
            assert_eq!(
                use_at(owner, player, claim_pos, ordinal).await?,
                UseDisposition::Committed
            );
            assert_scale_state(h, owner, chest, true, true).await?;
            Journey::log(owner, player, journal_index).await?;

            reconnect(h, deps, owner, player).await?;
            Journey::log(owner, player, journal_index).await?;
            assert_scale_state(h, owner, chest, true, true).await?;
            assert_eq!(
                use_at(owner, player, claim_pos, ordinal).await?,
                UseDisposition::NothingToUse
            );
            assert_scale_state(h, owner, chest, true, true).await
        },
    )
    .await
}

async fn assert_scale_state(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    chest: &CatalogueChest,
    dug: bool,
    complete: bool,
) -> TestResult {
    let shovel = ("oteryn:item.tibia.i3457".to_owned(), 1);
    let inventory = carried(h, owner).await?;
    let mut expected = Vec::new();
    let opened: i64 = sqlx::query_scalar("SELECT count(*) FROM game_terrain_tool_transforms")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(opened, i64::from(dug));
    if dug {
        expected.push(shovel);
    }
    if complete {
        expected.push((chest.root.clone(), i64::from(chest.quantity)));
        expected.extend(
            chest
                .contents
                .iter()
                .map(|(item, count, _)| (item.clone(), *count)),
        );
    }
    expected.sort_unstable();
    assert_eq!(inventory, expected);
    if complete {
        assert_reward_contents(h, chest).await?;
        assert_claims(h, &[&chest.claim]).await
    } else {
        assert_claims(h, &[]).await
    }
}

async fn assert_reward_contents(h: &Harness, chest: &CatalogueChest) -> TestResult {
    let children: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity::bigint
         FROM game_reward_claim_mint_receipts r
         JOIN game_item_nested_entries e ON e.parent_item_instance_id=r.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id AND i.lifecycle=1
         WHERE r.character_id=encode($1,'hex')::uuid AND r.claim_production_key=$2
         ORDER BY e.placement_ordinal LIMIT 8",
    )
    .bind(id(41).as_slice())
    .bind(&chest.claim)
    .fetch_all(&h.pool)
    .await?;
    let expected = chest
        .contents
        .iter()
        .map(|(key, count, _)| (key.clone(), *count))
        .collect::<Vec<_>>();
    assert_eq!(children, expected);
    Ok(())
}

async fn assert_claims(h: &Harness, expected: &[&str]) -> TestResult {
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key LIMIT 3",
    ).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    let receipts: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claim_mint_receipts WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key LIMIT 3",
    ).bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(claims, expected);
    assert_eq!(receipts, expected);
    Ok(())
}

async fn carried(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item AND i.lifecycle=1
         WHERE c.kind IN ('container','nested') ORDER BY i.definition_production_key,i.quantity LIMIT 12",
    ).bind(id(41).as_slice()).bind(owner.world_id.as_bytes().as_slice()).fetch_all(&h.pool).await?)
}

fn compiled_world(
    native: &NativeGameplayState,
    start: Position,
    minimum: Position,
    maximum: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::source_world_crop::compiled_regions(tile(minimum), tile(maximum), tile(start), native)
}

async fn with_journey(
    h: &Harness,
    start: Position,
    build_world: impl FnOnce(&NativeGameplayState) -> TestResult<crate::map::boot::BundleWorld>,
    play: impl AsyncFnOnce(
        &mut ComposedFreshAdmission<'_, '_, '_>,
        &mut AdmittedSession,
        Option<u32>,
        &Dependencies,
    ) -> TestResult,
) -> TestResult {
    let admission = super::prepare_current_session(h).await?;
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
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = build_world(native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let entry = local(start);
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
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
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    runtime
        .bind_attacker_lease(deps.actor, session, current.current_character_lease())
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let journal_index = log
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == SCALE_ARMOR)
        .map(u32::try_from)
        .transpose()?;

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "admission fence")?
        .ok_or("fresh character")?;
    let position = owner
        .read_admission_position(fence)
        .await
        .map_err(|()| "first entry position")?;
    assert!(matches!(position, AdmissionPosition::FirstLogin));
    {
        let mut runtime = owner.runtime.lock().await;
        owner
            .initialize_admitted_position(&mut runtime, deps.actor, session, &position)
            .await
            .map_err(debug)?;
    }
    let mut player = deps.admitted;
    player.runtime_actor = Some(deps.actor);
    player.first_entry = FirstEntryOutcome::Positioned;
    player.item_fence = Some(fence.item_fence());
    player.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    backpack(h, &owner, &player, native).await?;
    owner.admit_progression_session(&mut player).await;
    assert!(!owner.quest_tracker_is_premium(session).await);
    owner.admit_quest_session(&player).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(session, deps.actor, &position, fence));
    assert_eq!(at(&owner, &player).await?, local(start));
    play(&mut owner, &mut player, journal_index, &deps).await
}

async fn backpack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
    native: &NativeGameplayState,
) -> TestResult {
    let template = StarterTemplate {
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            owner.character,
            &h.node,
            &player.item_fence.ok_or("item fence")?,
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    Ok(())
}

async fn at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
) -> TestResult<MovementLocalPosition> {
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(player.runtime_actor.ok_or("journey actor")?)
        .map_err(debug)?
        .position())
}

fn bound_chest(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    chest: &CatalogueChest,
) -> TestResult<(Position, u8)> {
    let map = owner.bundle_map().ok_or("journey Bundle")?;
    let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
        map.overlay.base().as_ref(),
        &|_| true,
    )?;
    let claim = report
        .served
        .iter()
        .find(|row| row.key.as_str() == chest.claim)
        .ok_or_else(|| format!("source claim did not bind: {}", chest.claim))?;
    assert_eq!(claim.placements.len(), 1);
    let binding = &claim.placements[0];
    let (x, y, floor) = chest.position;
    assert_eq!(
        (binding.cell.x, binding.cell.y, binding.cell.floor),
        chest.position
    );
    let (bound, ordinal) = crate::map::view::placement_of(binding.bundle_placement_key)
        .ok_or("bound source placement")?;
    assert_eq!(bound, tile(pos(x, y, floor)));
    Ok((pos(x, y, floor), ordinal))
}

async fn use_at(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    p: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("use clock")?;
    let map = owner.bundle_map().ok_or("journey Bundle")?;
    let key = crate::map::view::placement_key(tile(p), ordinal).ok_or("source placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
    .map_err(debug)?;
    let command = player.continuity.next_command_id;
    let reply = wire(owner, player, command, COMMAND_TYPE_USE_INTENT, payload).await?;
    decode_use_result(&reply).map_err(debug)
}

async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    goal: Position,
) -> TestResult {
    let start = cell(at(owner, player).await?);
    let goal = cell(local(goal));
    let directions = {
        let map = owner.bundle_map().ok_or("journey Bundle")?;
        let cells = owner.effective_movement_cells();
        let ground = |(x, y, z)| match cells.index().lookup(cells.scope(), LogicalCell { x, y, z })
        {
            Ok(CollisionClass::Walkable) => Ground::Walkable,
            Ok(CollisionClass::Blocked) => Ground::Blocked,
            _ => Ground::Absent,
        };
        let mut parents = BTreeMap::from([(start, (start, StepDirection::North))]);
        let mut queue = VecDeque::from([start]);
        while !parents.contains_key(&goal) {
            let from = queue
                .pop_front()
                .ok_or_else(|| format!("no native route from {start:?} to {goal:?}"))?;
            for (native, wire) in [
                (CardinalStep::North, StepDirection::North),
                (CardinalStep::East, StepDirection::East),
                (CardinalStep::South, StepDirection::South),
                (CardinalStep::West, StepDirection::West),
            ] {
                if let Ok(to) = resolve_landing(&map.floors, ground, |_| true, from, native)
                    && let std::collections::btree_map::Entry::Vacant(entry) = parents.entry(to)
                {
                    entry.insert((from, wire));
                    queue.push_back(to);
                }
            }
        }
        let mut path = Vec::new();
        let mut to = goal;
        while to != start {
            let (from, direction) = parents[&to];
            path.push((direction, to));
            to = from;
        }
        path.reverse();
        path
    };
    for (direction, expected) in directions {
        super::annihilator_route_fixtures::step(owner, player, direction).await?;
        assert_eq!(cell(at(owner, player).await?), expected);
    }
    Ok(())
}

async fn reconnect(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
) -> TestResult {
    let old_position = at(owner, player).await?;
    let old_fence = player.item_fence.ok_or("initial item fence")?;
    assert_eq!(
        owner.logout_session(*player).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, player.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "successor fence")?
        .ok_or("successor session")?;
    assert_eq!(fence.character_id, old_fence.character_id);
    assert_eq!(
        fence.character_lease_generation,
        old_fence.character_lease_generation + 1
    );
    let position = owner
        .read_admission_position(fence)
        .await
        .map_err(|()| "successor position")?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &position)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &position, fence));
    *player = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: player.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..*player
    };
    owner.admit_progression_session(player).await;
    owner.admit_quest_session(player).await;
    deps.initialize_player(owner, actor, session).await;
    assert_eq!(at(owner, player).await?, old_position);
    Ok(())
}
