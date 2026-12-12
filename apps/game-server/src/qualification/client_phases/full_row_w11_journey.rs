use super::*;
use crate::map::floor::FloorTable;
use oteryn_dev_client::{EntityKind, EntityRef, SessionEvent, StepOutcome};
use oteryn_protocol_oteryn::{
    activity_scope::ActivityScope,
    attack::{AttackIntentDisposition, ChaseMode, FightModes},
    npc_service,
    world_object::UseDisposition,
};

const FIRST_NPC: &str = "oteryn:npc.flickering_soul";
const ROUTE_BUDGET: usize = 500_000;

const REWARD_APPROACH: TilePos = TilePos {
    x: 33621,
    y: 31417,
    floor: -10,
};
const REWARD_GATE: TilePos = TilePos {
    y: 31416,
    ..REWARD_APPROACH
};
const REWARD_ROOM: TilePos = TilePos {
    y: 31411,
    ..REWARD_APPROACH
};
const REWARD_EXIT: TilePos = TilePos {
    x: 33623,
    y: 31399,
    ..REWARD_APPROACH
};
const REWARD_ALT_EXIT: TilePos = TilePos {
    y: 31413,
    ..REWARD_APPROACH
};
const REWARD_TOWN_LANDING: TilePos = TilePos {
    x: 32343,
    y: 32223,
    floor: -7,
};
const HUNT_GATE_X: [u16; 5] = [33615, 33618, 33621, 33624, 33627];
const HUNT_GATE_Y: u16 = 31422;

const SOUL: &[&str] = &[
    "oteryn:creature.goshnar_s_malice",
    "oteryn:creature.goshnar_s_greed",
    "oteryn:creature.goshnar_s_spite",
    "oteryn:creature.goshnar_s_cruelty",
    "oteryn:creature.goshnar_s_hatred",
    "oteryn:creature.goshnar_s_megalomania_purple",
];
const ROTTEN: &[&str] = &[
    "oteryn:creature.murcion",
    "oteryn:creature.vemiath",
    "oteryn:creature.chagorz",
    "oteryn:creature.ichgahal",
    "oteryn:creature.bakragore",
];

pub(super) struct Rewards {
    soul_item: std::num::NonZeroU32,
    boss_chest: Vec<wire::BossRewardChestEntry>,
}

pub(super) async fn complete(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
) -> TestResult<Rewards> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;

    speak(
        client,
        world,
        &metadata.npcs,
        FIRST_NPC,
        &["hi", "task", "yes"],
    )
    .await?;
    check_access(clients, true).await?;
    chain(clients, client, world, SOUL, true).await?;
    enter_soul_reward_room(client, world).await?;
    let soul_item = claim_soul_reward(client, world).await?;
    exit_soul_reward_room(client, world).await?;

    speak(
        client,
        world,
        &metadata.npcs,
        "oteryn:npc.bloodshade_sacrifice",
        &["hi", "quest", "detour", "yes", "yes"],
    )
    .await?;
    check_access(clients, false).await?;
    chain(clients, client, world, ROTTEN, false).await?;
    let rewards = Rewards {
        soul_item,
        boss_chest: rewards_page(client).await?,
    };
    verify_rewards(clients, client, &rewards).await?;
    Ok(rewards)
}

async fn check_access(clients: &SeamClients<'_>, soul: bool) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let statement = if soul {
        "SELECT EXISTS (SELECT 1 FROM game_character_soul_war
         WHERE character_id=encode($1,'hex')::uuid AND teleport_access)"
    } else {
        "SELECT EXISTS (SELECT 1 FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key='oteryn:quest-progress/rotten-blood/access' AND value=4)"
    };
    let granted: bool = sqlx::query_scalar(statement)
        .bind(clients.characters[CHARACTER].as_slice())
        .fetch_one(&mut db)
        .await?;
    if !granted {
        return Err(if soul {
            "Flickering Soul dialogue did not grant access"
        } else {
            "Bloodshade dialogue did not complete the paid detour"
        }
        .into());
    }
    Ok(())
}

fn published_npc<'a>(
    npcs: &'a oteryn_world_bundle::npc::Table,
    key: &str,
) -> TestResult<&'a oteryn_world_bundle::npc::Npc> {
    npcs.npcs
        .iter()
        .find(|npc| npc.key == key)
        .ok_or_else(|| format!("missing published NPC {key}").into())
}

fn in_talk_range(npc: &oteryn_world_bundle::npc::Npc, at: TilePos) -> bool {
    npc.placements.iter().any(|p| {
        let distance = at.x.abs_diff(p.x).max(at.y.abs_diff(p.y));
        p.floor == at.floor && (1..=npc_service::TALK_RANGE_TILES).contains(&u32::from(distance))
    })
}

async fn speak(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    key: &str,
    lines: &[&str],
) -> TestResult {
    let npc = published_npc(npcs, key)?;
    walk_to(client, world, key, |at| in_talk_range(npc, at)).await?;
    let actor = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entity| {
                entity.kind == EntityKind::Npc
                    && npc.placements.iter().any(|p| {
                        tile(entity.position)
                            .is_ok_and(|at| (at.x, at.y, at.floor) == (p.x, p.y, p.floor))
                    })
            })
        })
        .ok_or_else(|| format!("published NPC {key} absent from entity frames"))?
        .entity;
    for text in lines {
        let disposition = oteryn_dev_client::client_runtime::npc_shop::talk(
            client.session_mut(),
            &npc_service::NpcTalkIntent {
                npc_actor: actor,
                text: (*text).into(),
            },
        )
        .await?;
        if disposition != npc_service::NpcIntentDisposition::Ok {
            return Err(format!("{key} {text}: {disposition:?}").into());
        }
    }
    Ok(())
}

async fn walk_to(
    client: &mut DevClientSession,
    world: &BundleWorld,
    label: &str,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = journey_route(
        from,
        goal,
        |at, direction| destination(world, at, direction),
        ROUTE_BUDGET,
    )
    .map_err(|reason| format!("W11 route to {label} from {from:?}: {reason}"))?;
    walk(client, world, &path).await
}

fn journey_route(
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    landing: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
    max_cells: usize,
) -> Result<Vec<StepDirection>, String> {
    // The shared BFS requests edges once per expanded cell, including dead ends.
    let remaining = std::cell::Cell::new(max_cells);
    let landing = &landing;
    find_route_with_edges(from, goal, |at| {
        let steps = if let Some(left) = remaining.get().checked_sub(1) {
            remaining.set(left);
            &CARDINAL_STEPS[..]
        } else {
            &[]
        };
        steps
            .iter()
            .copied()
            .filter_map(move |direction| landing(at, direction).map(|next| (next, direction)))
    })
    .map_err(|visited| {
        // A goal on the last frontier still counts. Only a skipped expansion
        // makes the failure inconclusive.
        if visited > max_cells {
            format!("budget exhausted (expanded={max_cells} visited={visited})")
        } else {
            format!("no path (visited={visited})")
        }
    })
}

async fn lever(
    client: &mut DevClientSession,
    world: &BundleWorld,
    key: &str,
) -> TestResult<(CommandStatus, wire::BossActivityReply)> {
    let candidates = crate::content::bosses::activity_template::captured_boss_levers()
        .map_err(|error| format!("pinned lever capture: {error:?}"))?;
    let pads = candidates
        .iter()
        .filter(|row| row.creature_key.as_deref() == Some(key))
        .flat_map(|row| row.lever_positions.iter())
        .collect::<Vec<_>>();
    if pads.is_empty() {
        return Err(format!("no pinned lever pads for {key}").into());
    }
    walk_to(client, world, key, |at| {
        pads.iter()
            .any(|p| **p == [i32::from(at.x), i32::from(at.y), -i32::from(at.floor)])
    })
    .await?;
    let payload =
        wire::encode_boss_key(key).map_err(|error| format!("{key} encoding: {error:?}"))?;
    let reply = command(client, wire::COMMAND_TYPE_BOSS_LEVER, &payload).await?;
    let result = wire::decode_boss_activity_reply(&reply.payload)
        .map_err(|error| format!("{key} lever result {:?}: {error:?}", reply.status))?;
    Ok((reply.status, result))
}

async fn chain(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    world: &BundleWorld,
    keys: &[&str],
    soul: bool,
) -> TestResult {
    let final_key = *keys.last().ok_or("W11 final boss")?;
    let before = client.join_snapshot().game_session_id;
    let refusal = lever(client, world, final_key).await?;
    if refusal
        != (
            CommandStatus::Rejected,
            wire::BossActivityReply::Refused(wire::BossActivityRefusal::AuthorityRejected),
        )
        || client.join_snapshot().game_session_id != before
    {
        return Err(
            format!("{final_key}: expected premature chain refusal, got {refusal:?}").into(),
        );
    }
    for (index, &key) in keys.iter().enumerate() {
        enter_and_defeat(clients, client, world, key).await?;
        let state = taints(client).await?;
        let final_boss = key == final_key;
        let count = if final_boss {
            0
        } else {
            u8::try_from(index + 1)?
        };
        let matches = if soul {
            state.soul_war == count
        } else {
            state.rotten_blood == count
                && state.rotten_blood_flags.count_ones() == u32::from(count)
                && state.rotten_blood_final == final_boss
        };
        if !matches {
            return Err(format!("{key}: unexpected authoritative taints {state:?}").into());
        }
    }
    Ok(())
}

async fn enter_and_defeat(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    world: &BundleWorld,
    key: &str,
) -> TestResult {
    let origin = client.join_snapshot().game_session_id;
    let result = lever(client, world, key).await?;
    let (
        CommandStatus::Accepted,
        wire::BossActivityReply::Accepted {
            handoff,
            deadline_unix_ms: Some(deadline_ms),
        },
    ) = result
    else {
        return Err(format!("{key}: expected lever handoff, got {result:?}").into());
    };
    let deadline = tokio::time::Instant::now()
        + Duration::from_millis(
            deadline_ms.saturating_sub(u64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_millis(),
            )?),
        );
    verdict::Harness::global().bounded_wait(deadline, "W11 native combat");
    while client.join_snapshot().game_session_id == origin {
        pump(client, deadline, "instance handoff").await?;
    }
    let instance = client.join_snapshot().game_session_id;
    let scope = client
        .session_mut()
        .activity_scope()
        .ok_or("missing activity scope")?;
    if scope.handoff != handoff
        || scope.source_session != *origin.as_bytes()
        || scope.session != *instance.as_bytes()
        || !matches!(scope.scope, ActivityScope::Instance { .. })
    {
        return Err(format!("{key}: wrong activity scope {scope:?}").into());
    }
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    if client
        .session_mut()
        .set_fight_modes(&modes)
        .await?
        .disposition
        != AttackIntentDisposition::Ok
    {
        return Err(format!("{key}: chase mode refused").into());
    }
    let megalomania = key == SOUL[SOUL.len() - 1];
    if megalomania {
        // Global Soul War Quest/Spoiler: four Aspects of Power open vulnerability.
        for _ in 0..4 {
            attack(client, deadline, "Aspect of Power").await?;
        }
    }
    let candidate = crate::content::bosses::activity_template::captured_boss_levers()
        .map_err(|error| format!("native boss names: {error:?}"))?;
    let name = if megalomania {
        "Goshnar's Megalomania"
    } else {
        candidate
            .iter()
            .find(|row| row.creature_key.as_deref() == Some(key))
            .and_then(|row| row.boss_name.as_deref())
            .ok_or("published boss name")?
    };
    attack(client, deadline, name).await?;
    // Only the production terminal receipt certifies victory. Leaving the
    // entity viewport or receiving a timeout return would not satisfy it.
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let return_deadline = deadline + Duration::from_secs(70);
    verdict::Harness::global().bounded_wait(return_deadline, "W11 victorious room return");
    while client.join_snapshot().game_session_id == instance {
        pump(client, return_deadline, "victory return").await?;
    }
    let victory: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_boss_room_activities
         WHERE admission=encode($1,'hex')::uuid AND state=4 AND defeat_id IS NOT NULL AND terminal_at<=deadline)"
    ).bind(handoff.as_slice()).fetch_one(&mut db).await?;
    if !victory {
        return Err(format!("{key}: channel return without a committed victory").into());
    }
    verdict::Harness::global().progress("W11 room victory");
    Ok(())
}

async fn pump(
    client: &mut DevClientSession,
    deadline: tokio::time::Instant,
    stage: &str,
) -> TestResult {
    if tokio::time::Instant::now() >= deadline {
        return Err(format!("W11 timeout waiting for {stage}").into());
    }
    client.service_liveness(Duration::from_millis(100)).await?;
    Ok(())
}

async fn attack(
    client: &mut DevClientSession,
    deadline: tokio::time::Instant,
    name: &str,
) -> TestResult {
    let target: EntityRef = loop {
        if let Some(entity) = client.world_entities().and_then(|entities| {
            entities.iter().find(|entity| {
                entity.kind == EntityKind::Creature
                    && entity
                        .display_name
                        .is_some_and(|display| display.as_str().is_ok_and(|text| text == name))
            })
        }) {
            break entity.entity;
        }
        pump(client, deadline, name).await?;
        client.take_events();
    };
    let result = client.session_mut().attack_target(Some(&target)).await?;
    if result.status != CommandStatus::Accepted || result.disposition != AttackIntentDisposition::Ok
    {
        return Err(format!("{name}: native attack refused: {result:?}").into());
    }
    loop {
        if client.take_events().into_iter().any(|event| {
            matches!(event, SessionEvent::WorldSpatialEntities(delta) if delta.value.leave.contains(&target))
        }) {
            return Ok(());
        }
        pump(client, deadline, name).await?;
    }
}

fn step_entry(at: TilePos, direction: StepDirection) -> Option<TilePos> {
    let (dx, dy) = direction.delta();
    Some(TilePos {
        x: u16::try_from(i32::from(at.x) + dx).ok()?,
        y: u16::try_from(i32::from(at.y) + dy).ok()?,
        ..at
    })
}

fn reward_walk_landing(
    floors: &FloorTable,
    at: TilePos,
    direction: StepDirection,
    resolve: impl FnOnce(TilePos, StepDirection) -> Option<TilePos>,
) -> Option<TilePos> {
    let entered = step_entry(at, direction)?;
    if [REWARD_GATE, REWARD_EXIT, REWARD_ALT_EXIT].contains(&entered)
        || (entered.floor == REWARD_APPROACH.floor
            && entered.y == HUNT_GATE_Y
            && HUNT_GATE_X.contains(&entered.x))
        || floors.teleport(entered).is_some()
    {
        return None;
    }
    // Keep only ordinary walk edges, including when a blocker detour replans.
    // A blocked teleport can resolve to its source, so check the entry above as well.
    resolve(at, direction).filter(|&landed| landed == entered)
}

fn reward_crossing_direction(
    at: TilePos,
    entry: TilePos,
    map_landing: TilePos,
    resolve: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
) -> Option<StepDirection> {
    CARDINAL_STEPS.into_iter().find(|&direction| {
        step_entry(at, direction) == Some(entry) && resolve(at, direction) == Some(map_landing)
    })
}

async fn walk_reward_to(
    client: &mut DevClientSession,
    world: &BundleWorld,
    stage: &str,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult<TilePos> {
    let from = tile(client.world_spatial().actor_position)?;
    let landing = |at, direction| {
        reward_walk_landing(world.floors(), at, direction, |at, direction| {
            destination(world, at, direction)
        })
    };
    let path = journey_route(from, &goal, landing, ROUTE_BUDGET)
        .map_err(|reason| format!("W11 {stage} route from {from:?}: {reason}"))?;
    walk_with_landings(client, &path, landing)
        .await
        .map_err(|error| format!("W11 {stage} walk from {from:?}: {error}"))?;
    let observed = tile(client.world_spatial().actor_position)?;
    if !goal(observed) {
        return Err(format!("W11 {stage} walk from {from:?} ended at {observed:?}").into());
    }
    Ok(observed)
}

async fn enter_soul_reward_room(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let at = walk_reward_to(client, world, "reward gate approach", |at| {
        at == REWARD_APPROACH
    })
    .await?;
    let Some(direction) =
        reward_crossing_direction(at, REWARD_GATE, REWARD_GATE, |at, direction| {
            destination(world, at, direction)
        })
        .filter(|_| world.floors().teleport(REWARD_GATE).is_none())
    else {
        let mapped = destination(world, at, StepDirection::North);
        return Err(format!(
            "W11 reward gate from {at:?}: north must enter {REWARD_GATE:?} without a static teleport; map landing={mapped:?}, expected scripted landing={REWARD_ROOM:?}"
        )
        .into());
    };
    step_to_reward_landing(client, "reward gate", direction, REWARD_ROOM).await
}

async fn exit_soul_reward_room(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let bound = world.floors().teleport(REWARD_EXIT);
    if bound != Some(REWARD_TOWN_LANDING) {
        return Err(format!(
            "W11 reward exit 1949 at {REWARD_EXIT:?}: expected static landing={REWARD_TOWN_LANDING:?}, map binding={bound:?}"
        )
        .into());
    }
    let exit_step = |at| {
        reward_crossing_direction(at, REWARD_EXIT, REWARD_TOWN_LANDING, |at, direction| {
            destination(world, at, direction)
        })
    };
    let at = walk_reward_to(client, world, "reward exit approach", |at| {
        exit_step(at).is_some()
    })
    .await?;
    let direction = exit_step(at).ok_or_else(|| {
        format!("W11 reward exit 1949: no STEP from {at:?} through {REWARD_EXIT:?} to {REWARD_TOWN_LANDING:?}")
    })?;
    step_to_reward_landing(client, "reward exit 1949", direction, REWARD_TOWN_LANDING).await
}

async fn step_to_reward_landing(
    client: &mut DevClientSession,
    stage: &'static str,
    direction: StepDirection,
    expected: TilePos,
) -> TestResult {
    let origin = client.world_spatial().actor_position;
    let outcome = client.step(direction).await.map_err(|error| {
        format!(
            "W11 {stage} STEP {direction:?} from {origin:?}: expected={expected:?}, observed={:?}, exchange error={error}",
            client.world_spatial().actor_position
        )
    })?;
    require_reward_landing(
        stage,
        origin,
        expected,
        client.world_spatial().actor_position,
        &outcome,
    )?;
    verdict::Harness::global().progress(stage);
    Ok(())
}

fn require_reward_landing(
    stage: &str,
    origin: ActorPosition,
    expected: TilePos,
    applied: ActorPosition,
    outcome: &StepOutcome,
) -> TestResult {
    let expected_position = spatial_basis::Basis::Native.position(expected);
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != StepDisposition::Moved
        || applied != expected_position
        || !outcome.world_spatial_delta.as_ref().is_some_and(|delta| {
            delta.server_sequence > outcome.result_server_sequence
                && delta.value.actor_position == applied
        })
    {
        return Err(format!(
            "W11 {stage} STEP from {origin:?}: expected={expected:?}, observed={applied:?}, outcome={outcome:?}"
        )
        .into());
    }
    Ok(())
}

async fn claim_soul_reward(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<std::num::NonZeroU32> {
    // Crystal (Global silent), action-reward_soul_war.lua:4–28.
    let chest = TilePos {
        x: 33620,
        y: 31400,
        floor: -10,
    };
    walk_reward_to(client, world, "Brass-Shod Chest", |at| {
        at.floor == chest.floor && at.x.abs_diff(chest.x).max(at.y.abs_diff(chest.y)) == 1
    })
    .await?;
    use crate::map::view::{EntrySource, MapFacts, compose_tile};
    // Crystal registers this reward by position. The published tile
    // uses the stone block at base ordinal 1 as its interaction target.
    let tile = compose_tile(world.overlay(), world.facts(), chest)
        .map_err(|error| format!("published Soul War chest tile: {error:?}"))?
        .ok_or("published Soul War chest tile missing")?;
    let key = tile
        .entries
        .iter()
        .find_map(|entry| match entry.source {
            EntrySource::Base {
                ordinal: 1,
                placement_key,
                ..
            } if entry.facts.appearance_id == 15487 => Some(placement_key),
            _ => None,
        })
        .ok_or("published Soul War reward placement")?;
    let revision = world.facts().object_revision(key);
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let index = provisioning::item_index()?;
    let refs = oteryn_gameplay_quests::quest::soul_war::FINAL_REWARD_ITEM_IDS
        .into_iter()
        .map(|id| provisioning::item_reference(&index, id))
        .collect::<TestResult<Vec<_>>>()?;
    let before = soul_inventory(client, &refs);
    let claimed = client.use_object(&placement, revision).await?;
    let replay = client.use_object(&placement, revision).await?;
    if claimed.disposition != UseDisposition::Committed
        || replay.disposition != UseDisposition::Rejected
    {
        return Err(format!("Soul War claim dispositions: {claimed:?} and {replay:?}").into());
    }
    let mut added = soul_inventory(client, &refs);
    for old in before {
        if let Some(index) = added.iter().position(|entry| *entry == old) {
            added.swap_remove(index);
        }
    }
    match added.as_slice() {
        &[item] => Ok(item),
        _ => Err(
            format!("expected one new Soul Set item in the carried inventory, got {added:?}")
                .into(),
        ),
    }
}

fn soul_inventory(
    client: &DevClientSession,
    refs: &[std::num::NonZeroU32],
) -> Vec<std::num::NonZeroU32> {
    client
        .inventory()
        .into_iter()
        .flat_map(|inventory| inventory.entries.iter())
        .map(|item| item.item_definition_ref)
        .filter(|reference| refs.contains(reference))
        .collect()
}

async fn rewards_page(
    client: &mut DevClientSession,
) -> TestResult<Vec<wire::BossRewardChestEntry>> {
    let reply = command(client, wire::COMMAND_TYPE_BOSS_REWARD_OPEN, &[]).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("boss reward view refused: {reply:?}").into());
    }
    Ok(client_boss::decode_rewards(&reply.payload)
        .ok_or("private reward view")?
        .entries)
}

pub(super) async fn verify_rewards(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    rewards: &Rewards,
) -> TestResult {
    if soul_inventory(client, &[rewards.soul_item]).is_empty()
        || rewards_page(client).await? != rewards.boss_chest
    {
        return Err("changed Soul War item or boss reward view".into());
    }
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let rows: (i64, i64, i64) = sqlx::query_as(
        "SELECT
         (SELECT count(*) FROM game_reward_claim_mint_receipts
          WHERE character_id=encode($1,'hex')::uuid AND claim_production_key='oteryn:reward-claim.soul-war-final'),
         (SELECT count(*) FROM game_account_appearance_unlock_receipts
          WHERE granting_character_id=encode($1,'hex')::uuid AND unlock_key='oteryn:appearance-grant/quest/rotten-blood/decaying-defender-base'),
         (SELECT count(*) FROM game_character_rotten_blood
          WHERE character_id=encode($1,'hex')::uuid AND completed AND final_taint)"
    ).bind(clients.characters[CHARACTER].as_slice()).fetch_one(&mut db).await?;
    if rows != (1, 1, 1) {
        return Err(format!(
            "expected one Soul War claim, one outfit grant and completed Rotten Blood, got {rows:?}"
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn w11_reward_routes_reserve_gate_and_exit_steps() -> TestResult {
        let mut floors = FloorTable::default();
        floors.add_teleport(REWARD_EXIT, REWARD_TOWN_LANDING);
        let unrelated_teleport = TilePos {
            x: REWARD_EXIT.x + 1,
            y: REWARD_EXIT.y + 1,
            ..REWARD_EXIT
        };
        floors.add_teleport(unrelated_teleport, REWARD_TOWN_LANDING);

        assert_eq!(
            reward_crossing_direction(REWARD_APPROACH, REWARD_GATE, REWARD_GATE, step_entry),
            Some(StepDirection::North)
        );
        assert_eq!(
            reward_crossing_direction(REWARD_APPROACH, REWARD_GATE, REWARD_GATE, |_, _| None),
            None
        );

        for entered in HUNT_GATE_X
            .map(|x| TilePos {
                x,
                y: HUNT_GATE_Y,
                ..REWARD_APPROACH
            })
            .into_iter()
            .chain([
                REWARD_GATE,
                REWARD_EXIT,
                REWARD_ALT_EXIT,
                unrelated_teleport,
            ])
        {
            let from = step_entry(entered, StepDirection::South).ok_or("test approach")?;
            // A suppressed or blocked teleport can resolve to its own source.
            assert_eq!(
                reward_walk_landing(&floors, from, StepDirection::North, step_entry),
                None
            );
        }
        assert_eq!(
            reward_walk_landing(&floors, REWARD_APPROACH, StepDirection::West, |_, _| {
                Some(REWARD_ALT_EXIT)
            }),
            None
        );

        let start = TilePos {
            y: HUNT_GATE_Y + 1,
            ..REWARD_APPROACH
        };
        let landing = |at, direction| {
            reward_walk_landing(&floors, at, direction, |at, direction| {
                step_entry(at, direction).filter(|at| {
                    at.x.abs_diff(REWARD_APPROACH.x) <= 1
                        && (REWARD_APPROACH.y..=start.y).contains(&at.y)
                })
            })
        };
        let path = journey_route(start, |at| at == REWARD_APPROACH, landing, ROUTE_BUDGET)?;
        assert_eq!(path.len(), usize::from(start.y - REWARD_APPROACH.y) + 2);
        assert_eq!(
            path.into_iter().try_fold(start, landing),
            Some(REWARD_APPROACH)
        );

        let exit_from =
            step_entry(REWARD_EXIT, StepDirection::South).ok_or("test exit approach")?;
        // Even a map edge reaching town by another tile must not qualify as this exit.
        let to_town =
            |at, direction| step_entry(at, direction).and_then(|entry| floors.teleport(entry));
        assert_eq!(
            to_town(exit_from, StepDirection::East),
            Some(REWARD_TOWN_LANDING)
        );
        assert_eq!(
            reward_crossing_direction(
                exit_from,
                REWARD_EXIT,
                REWARD_TOWN_LANDING,
                |at, direction| {
                    to_town(at, direction).filter(|_| direction != StepDirection::North)
                }
            ),
            None
        );
        assert_eq!(
            reward_crossing_direction(exit_from, REWARD_EXIT, REWARD_TOWN_LANDING, to_town),
            Some(StepDirection::North)
        );
        assert_eq!(
            reward_crossing_direction(exit_from, REWARD_EXIT, REWARD_TOWN_LANDING, step_entry),
            None
        );
        Ok(())
    }

    #[test]
    fn w11_reward_crossings_require_a_fresh_matching_step_delta() -> TestResult {
        use oteryn_dev_client::AppliedDelta;

        let position = |at| spatial_basis::Basis::Native.position(at);
        for (stage, origin, wrong, expected) in [
            ("reward gate", REWARD_APPROACH, REWARD_GATE, REWARD_ROOM),
            (
                "reward exit 1949",
                REWARD_ROOM,
                REWARD_EXIT,
                REWARD_TOWN_LANDING,
            ),
        ] {
            let origin = position(origin);
            let applied = position(expected);
            let delta = |server_sequence, actor_position| {
                Some(AppliedDelta {
                    server_sequence,
                    base_revision: 1,
                    new_revision: 2,
                    value: WorldSpatialObservation {
                        content_generation: [0; 32],
                        actor_position,
                    },
                })
            };
            let mut outcome = StepOutcome {
                command_id: 1,
                status: CommandStatus::Accepted,
                disposition: StepDisposition::Moved,
                step_wait_ms: 0,
                result_server_sequence: 2,
                world_spatial_delta: delta(3, applied),
                world_object_overlay_delta: None,
                gate_message_id: None,
            };
            require_reward_landing(stage, origin, expected, applied, &outcome)?;
            assert!(require_reward_landing(stage, origin, expected, origin, &outcome).is_err());
            for observation in [None, delta(2, applied), delta(3, position(wrong))] {
                outcome.world_spatial_delta = observation;
                assert!(
                    require_reward_landing(stage, origin, expected, applied, &outcome).is_err()
                );
            }
            outcome.world_spatial_delta = delta(3, applied);
            for disposition in [
                StepDisposition::Blocked,
                StepDisposition::Rejected,
                StepDisposition::TooEarly,
            ] {
                outcome.disposition = disposition;
                assert!(
                    require_reward_landing(stage, origin, expected, applied, &outcome).is_err()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn w11_full_caller_propagates_crossing_failures_before_use_and_dialogue() -> TestResult {
        let (_, row) = include_str!("world.rs")
            .split_once("verdict::indexed(\"W11.full\", async {")
            .ok_or("missing W11.full caller")?;
        assert!(
            row.trim_start()
                .starts_with("full_row_w11::run_packet(clients).await;")
        );
        let packet = include_str!("full_row_w11.rs");
        assert!(packet.contains("verdict::observe(journey(clients))"));
        assert!(packet.contains("#[path = \"full_row_w11_journey.rs\"]\nmod live;"));
        assert!(packet.contains("live::complete(clients, &mut client).await?;"));

        let source = include_str!("full_row_w11_journey.rs");
        let (_, complete) = source
            .split_once("pub(super) async fn complete(")
            .ok_or("W11 complete")?;
        let (mut complete, _) = complete
            .split_once("async fn check_access(")
            .ok_or("W11 complete end")?;
        for boundary in [
            "chain(clients, client, world, SOUL, true).await?;",
            "enter_soul_reward_room(client, world).await?;",
            "let soul_item = claim_soul_reward(client, world).await?;",
            "exit_soul_reward_room(client, world).await?;",
            "\"oteryn:npc.bloodshade_sacrifice\"",
        ] {
            let (_, rest) = complete.split_once(boundary).ok_or(boundary)?;
            complete = rest;
        }
        let (crossings, _) = source
            .split_once("async fn claim_soul_reward(")
            .ok_or("missing chest claim boundary")?;
        assert!(crossings.contains(
            "step_to_reward_landing(client, \"reward gate\", direction, REWARD_ROOM).await"
        ));
        assert!(crossings.contains(
            "step_to_reward_landing(client, \"reward exit 1949\", direction, REWARD_TOWN_LANDING).await"
        ));
        let (_, validator) = crossings
            .split_once("async fn step_to_reward_landing(")
            .ok_or("missing framed STEP adapter")?;
        let (validator, _) = validator
            .split_once("fn require_reward_landing(")
            .ok_or("missing STEP landing validator")?;
        assert!(validator.contains("client.step(direction).await"));
        let (_, observation_check) = validator
            .split_once("require_reward_landing(")
            .ok_or("missing observation check in framed STEP adapter")?;
        assert!(observation_check.contains("&outcome,\n    )?;"));
        Ok(())
    }

    #[test]
    fn w11_talk_range_uses_same_floor_chebyshev_distance() -> TestResult {
        use oteryn_world_bundle::npc::{Direction, Npc, Placement};

        let npc = Npc {
            key: FIRST_NPC.into(),
            placements: vec![Placement {
                x: TOWN.x,
                y: TOWN.y,
                floor: TOWN.floor,
                direction: Direction::North,
            }],
        };
        let limit = u16::try_from(npc_service::TALK_RANGE_TILES)?;
        for (dx, dy, expected) in [
            (0, 0, false),
            (1, 0, true),
            (limit, 0, true),
            (0, limit, true),
            (limit, limit, true),
            (limit + 1, 0, false),
            (0, limit + 1, false),
            (limit + 1, limit + 1, false),
        ] {
            let at = TilePos {
                x: TOWN.x + dx,
                y: TOWN.y - dy,
                ..TOWN
            };
            assert_eq!(in_talk_range(&npc, at), expected, "{at:?}");
        }
        let upstairs = TilePos {
            floor: TOWN.floor + 1,
            x: TOWN.x + 1,
            ..TOWN
        };
        assert!(!in_talk_range(&npc, upstairs));
        Ok(())
    }

    #[test]
    #[ignore = "requires the W11 NODE_BOOT_WORLD_BUNDLE and NODE_BOOT_WORLD_PIN"]
    fn w11_compiled_route_from_town_to_first_npc() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| check_compiled_route().map_err(|error| error.to_string()))?
            .join()
            .map_err(|_| "W11 compiled route check panicked")??;
        Ok(())
    }

    fn check_compiled_route() -> TestResult {
        let read = |name: &str| -> TestResult<Vec<u8>> {
            let path = required(name)?;
            Ok(std::fs::read(&path).map_err(|error| format!("{name}={path}: {error}"))?)
        };
        let bytes = read("NODE_BOOT_WORLD_BUNDLE")?;
        let pin = serde_json::from_slice(&read("NODE_BOOT_WORLD_PIN")?)?;
        let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
        let npc = published_npc(&metadata.npcs, FIRST_NPC)?;
        // Boot these exact bytes even if another test populated load_world's cache.
        let world = boot_world(
            bytes,
            &pin,
            WorldId::decode(&v7(1, 2))?,
            ChannelId::decode(&v7(1, 3))?,
        )?
        .bundle;
        let path = journey_route(
            TOWN,
            |at| in_talk_range(npc, at),
            |at, direction| destination(&world, at, direction),
            ROUTE_BUDGET,
        )
        .map_err(|reason| {
            format!(
                "W11 route from {TOWN:?} to {FIRST_NPC} at {:?}: {reason}",
                npc.placements
            )
        })?;
        assert!(!path.is_empty(), "W11 must walk from town to {FIRST_NPC}");
        let mut at = TOWN;
        for (index, &direction) in path.iter().enumerate() {
            at = destination(&world, at, direction).ok_or_else(|| {
                format!("W11 step {index} from {at:?} toward {direction:?} refused")
            })?;
        }
        assert!(in_talk_range(npc, at), "W11 ended out of range at {at:?}");
        eprintln!(
            "W11 reached {FIRST_NPC} talk range at {at:?} in {} steps",
            path.len()
        );
        Ok(())
    }

    #[test]
    fn w11_budget_allows_every_direction_per_expanded_cell() {
        let middle = TilePos {
            x: TOWN.x - 1,
            ..TOWN
        };
        let end = TilePos {
            x: middle.x - 1,
            ..middle
        };
        let landing = |at, direction| match (at, direction) {
            (TOWN, StepDirection::West) => Some(middle),
            (pos, StepDirection::West) if pos == middle => Some(end),
            _ => None,
        };
        assert_eq!(
            journey_route(TOWN, |at| at == end, landing, 2),
            Ok(vec![StepDirection::West; 2])
        );
        assert_eq!(
            journey_route(TOWN, |at| at == end, landing, 1),
            Err("budget exhausted (expanded=1 visited=2)".into())
        );
        assert_eq!(
            journey_route(TOWN, |_| false, landing, 3),
            Err("no path (visited=3)".into())
        );
    }
}
