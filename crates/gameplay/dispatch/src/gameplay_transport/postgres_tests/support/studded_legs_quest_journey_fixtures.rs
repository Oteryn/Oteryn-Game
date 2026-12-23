//! The Rookgaard reward route from the wasp tower to Lee'Delle.

use super::annihilator_route_fixtures::use_target;
use super::desert_earned_route_fixtures::step;
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{input_item, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::npc_service::{
    COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent, TALK_RANGE_TILES,
    decode_npc_intent_result, encode_npc_talk_intent,
};
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1,
    StepDirection::{self, East, North, NorthEast, NorthWest, South, SouthEast, SouthWest, West},
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
    time::Duration,
};

const QUEST: &str = "oteryn:quest.studded_legs_quest";
const TRACK: &str = "oteryn:quest-progress/rookgaard/lee-delle-flower";
const CLAIM: &str = "oteryn:reward-claim.kv.honeyflower";
const EXCHANGE: &str = "oteryn:quest-reward/lee-delle-flower-first";
const LEGS: &str = "oteryn:item.tibia.i3362";
const ROPE: &str = "oteryn:item.tibia.i3003";
const SHOPKEEPER: &str = "oteryn:npc.lee_delle";
const START: TilePos = cell(32000, 32140, -7);
const ROUTE_MIN: TilePos = cell(31744, 32000, -15);
const ROUTE_MAX: TilePos = cell(32255, 32255, 0);
const ROPESPOTS: [TilePos; 4] = [
    cell(32000, 32139, -7),
    cell(32000, 32137, -6),
    cell(32002, 32140, -5),
    cell(32000, 32140, -4),
];

const fn cell(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

pub(super) fn run_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("studded-legs", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "studded_legs", false, false).await?;
            let result = play(&h).await;
            h.cleanup().await?;
            result?;
            println!("POSTGRES_CASE_COMPLETED studded_legs_quest_full_journey");
            Ok(())
        })
    })
}

async fn play(h: &Harness) -> TestResult {
    let quests = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(quests.catalogue().clone());
    let log = load_embedded_quest_log(&quests)?.content;
    let journal_index = log
        .active()
        .quests()
        .iter()
        .position(|entry| entry.key == QUEST);
    assert!(journal_index.is_none_or(|index| !log.active().quests()[index].shown_in_quest_log));

    let [chest]: [_; 1] = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|chest| chest.claim == CLAIM)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "expected one honey flower patch")?;
    let source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00100-00199.json"
    )))?;
    let definition = source["records"]
        .as_array()
        .ok_or("quest definitions")?
        .iter()
        .map(|row| &row["definition"])
        .find(|quest| quest["identity"]["key"] == QUEST)
        .ok_or("Studded Legs definition")?;
    assert_eq!(definition["shown_in_quest_log"], false);
    assert_eq!(definition["requirements"]["premium"], true);
    let min_level = definition["requirements"]["min_level"]
        .as_i64()
        .ok_or("entry level")?;
    let [claim] = definition["claims"]
        .as_array()
        .ok_or("quest claims")?
        .as_slice()
    else {
        return Err("expected one Studded Legs reward claim".into());
    };
    assert_eq!(claim["key"], chest.claim);

    let patch = cell(chest.position.0, chest.position.1, chest.position.2);
    let placements: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    let npc_cell = placements["records"]
        .as_array()
        .ok_or("NPC placements")?
        .iter()
        .map(|row| &row["declaration"])
        .find(|npc| npc["npc"] == SHOPKEEPER)
        .ok_or("Lee'Delle placement")?;
    let coordinate = |key: &str| npc_cell["cell"][key].as_u64().ok_or("Lee'Delle coordinate");
    let shop = cell(
        coordinate("x")?.try_into()?,
        coordinate("y")?.try_into()?,
        -i8::try_from(coordinate("floor")?)?,
    );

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
    let (world, diagnostics) = super::source_world_crop::compiled_regions_with_diagnostics(
        ROUTE_MIN, ROUTE_MAX, START, native,
    )?;
    let unresolved: BTreeSet<_> = diagnostics
        .into_iter()
        .map(|d| cell(d.x, d.y, d.floor))
        .collect();
    for at in ROPESPOTS.into_iter().chain([START, patch, shop]) {
        assert!(
            !unresolved.contains(&at),
            "unresolved source geometry at {at:?}"
        );
    }
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(START.x),
            i32::from(START.y),
            -i16::from(START.floor),
        ),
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
    let reserved = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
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
    owner.test_step_wait_receipts = Some(true);

    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[3, 4, 6, 11, 13, 15, 16, 18, CAPABILITY_DIAGONAL_MOVEMENT_V1],
    )
    .ok_or("Studded Legs capabilities")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "gameplay fence")?
        .ok_or("session")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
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
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate::main(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));

    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let level: i64 = sqlx::query_scalar(
        "SELECT level::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(level >= min_level);
    let [npc] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        [SHOPKEEPER],
        [Position {
            x: shop.x,
            y: shop.y,
            floor: shop.floor,
        }],
    )
    .await?;
    assert_snapshot(
        &owner,
        &mut admitted,
        h,
        &chest.root,
        journal_index,
        (0, 0, 0),
    )
    .await?;

    // The rope is entry equipment. Both quest items must come from their production owners.
    input_item(
        &owner,
        fence.item_fence(),
        &Offering {
            position: Position {
                x: START.x,
                y: START.y,
                floor: START.floor,
            },
            item: ROPE.into(),
            count: 1,
        },
        300,
        true,
    )
    .await?;
    let rope = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", ROPE, "definition-r1"))
        .ok_or("rope definition")?;
    climb(&mut owner, &mut admitted, rope, &unresolved).await?;

    walk_to(&mut owner, &mut admitted, patch, 1, &unresolved).await?;
    let flower = target(&owner, patch, chest.appearance, Some(chest.unique))?;
    assert_eq!(
        use_target(&mut owner, &mut admitted, &flower).await?,
        UseDisposition::Committed
    );
    assert_snapshot(
        &owner,
        &mut admitted,
        h,
        &chest.root,
        journal_index,
        (1, i64::from(chest.quantity), 0),
    )
    .await?;

    let claimed_patch = target(&owner, patch, chest.appearance, Some(chest.unique))?;
    assert_eq!(
        use_target(&mut owner, &mut admitted, &claimed_patch).await?,
        UseDisposition::NothingToUse
    );

    // The descent uses the four actual holes. Walk around the rock walls between floors.
    for (x, y, floor) in [
        (32000, 32140, -3),
        (32002, 32140, -4),
        (32000, 32137, -5),
        (32000, 32139, -6),
    ] {
        let landing = cell(x, y, floor - 1);
        walk_to(&mut owner, &mut admitted, landing, 0, &unresolved).await?;
        assert_eq!(actor_cell(&owner, &admitted).await?, landing);
    }
    walk_to(
        &mut owner,
        &mut admitted,
        shop,
        TALK_RANGE_TILES,
        &unresolved,
    )
    .await?;
    exchange_flower(&mut owner, &mut admitted, npc, NpcIntentDisposition::Ok).await?;
    assert_snapshot(
        &owner,
        &mut admitted,
        h,
        &chest.root,
        journal_index,
        (1, 0, 1),
    )
    .await?;

    advance_clock(&mut owner)?;
    let at_shop = actor_cell(&owner, &admitted).await?;
    let mut successor = reconnect(&owner, admitted, h).await?;
    deps.initialize_player(
        &owner,
        successor.runtime_actor.ok_or("successor actor")?,
        successor.game_session_id,
    )
    .await;
    owner.states.chat.admit(
        successor.game_session_id,
        "Quest witness",
        owner.owner_now(),
    );
    owner.states.chat.set_npc_service(successor.game_session_id);
    assert_eq!(actor_cell(&owner, &successor).await?, at_shop);
    assert_snapshot(
        &owner,
        &mut successor,
        h,
        &chest.root,
        journal_index,
        (1, 0, 1),
    )
    .await?;
    exchange_flower(
        &mut owner,
        &mut successor,
        npc,
        NpcIntentDisposition::Rejected,
    )
    .await?;

    assert_snapshot(
        &owner,
        &mut successor,
        h,
        &chest.root,
        journal_index,
        (1, 0, 1),
    )
    .await
}

async fn climb(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    rope: std::num::NonZeroU32,
    unresolved: &BTreeSet<TilePos>,
) -> TestResult {
    for spot in ROPESPOTS {
        walk_to(owner, admitted, spot, 1, unresolved).await?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_position: None,
            use_with_map_item: Some(MapUseTarget::Object(target(owner, spot, 386, None)?)),
        })
        .map_err(debug)?;
        advance_clock(owner)?;
        let (next, disposition, _) = super::item_craft_fixtures::exchange(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &payload,
            Some(rope),
        )
        .await?;
        assert_eq!(disposition, UseDisposition::Committed, "rope spot {spot:?}");
        *admitted = next;
        let landing = actor_cell(owner, admitted).await?;
        assert_eq!(landing.floor, spot.floor + 1);
        assert!(
            !unresolved.contains(&landing),
            "unresolved source quest geometry at rope landing {landing:?} from {spot:?}"
        );
    }
    Ok(())
}

fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    at: TilePos,
    appearance: u16,
    unique: Option<u16>,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("Rookgaard map")?;
    let base = map.overlay.base();
    let tile = base.tile(at.x, at.y, at.floor).ok_or("source tile")?;
    let ordinal = super::qc_pinned_world::ordinal(tile, appearance, unique)?;
    let key = crate::map::view::placement_key(at, ordinal).ok_or("source placement")?;
    let mut placement = base.digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

fn advance_clock(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    Ok(())
}

async fn exchange_flower(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc_actor: EntityRef,
    expected: NpcIntentDisposition,
) -> TestResult {
    advance_clock(owner)?;
    // Transport teardown clears the NPC focus, so keep the two commands together.
    let commands = ["hi", "honey flower"]
        .into_iter()
        .zip(admitted.continuity.next_command_id..)
        .map(|(text, command)| {
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor,
                text: text.into(),
            })
            .map_err(debug)?;
            Ok((command, COMMAND_TYPE_NPC_TALK_INTENT, payload))
        })
        .collect::<TestResult<_>>()?;
    let replies = super::questl2_fixture::wire_sequence(owner, admitted, commands).await?;
    let [greeting, exchange] = replies.as_slice() else {
        return Err("expected greeting and flower exchange replies".into());
    };
    assert_eq!(
        decode_npc_intent_result(greeting).map_err(debug)?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(decode_npc_intent_result(exchange).map_err(debug)?, expected);
    Ok(())
}

async fn actor_cell(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<TilePos> {
    let at = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("player actor")?)
        .map_err(debug)?
        .position();
    Ok(cell(
        at.x.try_into()?,
        at.y.try_into()?,
        -i8::try_from(at.floor)?,
    ))
}

async fn walk_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    goal: TilePos,
    reach: u32,
    unresolved: &BTreeSet<TilePos>,
) -> TestResult {
    let start = actor_cell(owner, admitted).await?;
    // Bind dispatch to the landings whose source geometry the planner checked.
    for (direction, landing) in path(owner, start, goal, reach, unresolved)? {
        step(owner, admitted, direction).await?;
        assert_eq!(
            actor_cell(owner, admitted).await?,
            landing,
            "source step {direction:?} toward {goal:?}"
        );
    }
    Ok(())
}

fn path(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    start: TilePos,
    goal: TilePos,
    reach: u32,
    unresolved: &BTreeSet<TilePos>,
) -> TestResult<Vec<(StepDirection, TilePos)>> {
    use crate::content::{CollisionClass, LogicalCell};
    use crate::map::floor::{self, CellBlocker};
    let cells = owner.effective_movement_cells();
    let floors = floor::table_of(cells).ok_or("Rookgaard floor table")?;
    let map = owner.bundle_map().ok_or("Rookgaard map")?;
    use crate::movement::CardinalStep;
    let blocked = |(x, y, z): (i32, i32, i32)| {
        let coords = (u16::try_from(x), u16::try_from(y), i8::try_from(-z));
        matches!(coords, (Ok(x), Ok(y), Ok(floor)) if unresolved.contains(&cell(x, y, floor)))
            || CellBlocker::blocks(&map.facts, LogicalCell { x, y, z })
    };
    let ground = |(x, y, z)| {
        if blocked((x, y, z)) {
            return floor::Ground::Blocked;
        }
        match cells.index().lookup(cells.scope(), LogicalCell { x, y, z }) {
            Ok(CollisionClass::Walkable) => floor::Ground::Walkable,
            Ok(CollisionClass::Blocked) => floor::Ground::Blocked,
            Err(_) => floor::Ground::Absent,
        }
    };
    let mut parents = BTreeMap::from([(start, (start, North))]);
    let mut pending = VecDeque::from([start]);
    while let Some(at) = pending.pop_front() {
        if at == goal
            || at.floor == goal.floor
                && u32::from(at.x.abs_diff(goal.x)) <= reach
                && u32::from(at.y.abs_diff(goal.y)) <= reach
        {
            let mut path = Vec::new();
            let mut current = at;
            while current != start {
                let (parent, direction) = parents[&current];
                path.push((direction, current));
                current = parent;
            }
            path.reverse();
            return Ok(path);
        }
        let origin = (i32::from(at.x), i32::from(at.y), -i32::from(at.floor));
        for (cardinal, direction) in [
            (CardinalStep::North, North),
            (CardinalStep::East, East),
            (CardinalStep::South, South),
            (CardinalStep::West, West),
            (CardinalStep::NorthEast, NorthEast),
            (CardinalStep::SouthEast, SouthEast),
            (CardinalStep::SouthWest, SouthWest),
            (CardinalStep::NorthWest, NorthWest),
        ] {
            let Ok((x, y, z)) =
                floor::resolve_landing(floors, ground, |at| !blocked(at), origin, cardinal)
            else {
                continue;
            };
            let next = cell(x.try_into()?, y.try_into()?, -i8::try_from(z)?);
            if !(ROUTE_MIN.x..=ROUTE_MAX.x).contains(&next.x)
                || !(ROUTE_MIN.y..=ROUTE_MAX.y).contains(&next.y)
                || !(ROUTE_MIN.floor..=ROUTE_MAX.floor).contains(&next.floor)
                || reach > 0 && next == goal
            {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = parents.entry(next) {
                entry.insert((at, direction));
                pending.push_back(next);
            }
        }
    }
    Err(format!("No source path from {start:?} to {goal:?}").into())
}

async fn assert_snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    flower: &str,
    journal_index: Option<usize>,
    expected: (i64, i64, i64),
) -> TestResult {
    let fence = admitted.item_fence.ok_or("admitted item fence")?;
    let (claim_count, flowers, legs) = expected;
    let character = fence.character_id.as_bytes().as_slice();
    let custody: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, sum(i.quantity)::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.lifecycle=1 AND i.definition_production_key IN ($3,$4)
         GROUP BY i.definition_production_key ORDER BY i.definition_production_key",
    )
    .bind(character)
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(flower)
    .bind(LEGS)
    .fetch_all(&h.pool)
    .await?;
    let expected_custody: Vec<_> = [(flower.to_owned(), flowers), (LEGS.to_owned(), legs)]
        .into_iter()
        .filter(|(_, quantity)| *quantity != 0)
        .collect();
    assert_eq!(custody, expected_custody);
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims
         WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key",
    )
    .bind(character)
    .fetch_all(&h.pool)
    .await?;
    let expected_claims: Vec<_> = [(EXCHANGE, legs == 1), (CLAIM, claim_count == 1)]
        .into_iter()
        .filter_map(|(key, consumed)| consumed.then_some(key))
        .collect();
    assert_eq!(claims, expected_claims);

    let exchanges: Vec<String> = sqlx::query_scalar(
        "SELECT transition_key FROM game_quest_reward_sources
         WHERE character_id=encode($1,'hex')::uuid
           AND transition_key IN ('oteryn:quest-reward/lee-delle-flower-first',
                                  'oteryn:quest-reward/lee-delle-flower-repeat')",
    )
    .bind(character)
    .fetch_all(&h.pool)
    .await?;
    let expected_exchanges = (legs == 1)
        .then_some(EXCHANGE)
        .into_iter()
        .collect::<Vec<_>>();
    assert_eq!(exchanges, expected_exchanges);

    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(TRACK).copied(), (legs == 1).then_some(1));
    assert_eq!(
        state.states().get(QUEST).is_some_and(|row| row.completed),
        legs == 1
    );
    let command = admitted.continuity.next_command_id;
    let response = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&response).map_err(debug)?.view else {
        return Err("expected quest log list".into());
    };
    assert!(journal_index.is_none_or(|index| {
        entries
            .iter()
            .all(|entry| entry.quest_index as usize != index)
    }));
    Ok(())
}

async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    h: &Harness,
) -> TestResult<AdmittedSession> {
    assert_eq!(
        owner.logout_session(old).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, old.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await
        .map_err(debug)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "successor fence")?
        .ok_or("successor session")?;
    let old_fence = old.item_fence.ok_or("predecessor item fence")?;
    assert_eq!(fence.character_id, old_fence.character_id);
    assert_eq!(
        fence.character_lease_generation,
        old_fence.character_lease_generation + 1
    );
    let decided = owner
        .read_admission_position(fence)
        .await
        .map_err(|()| "successor position")?;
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
