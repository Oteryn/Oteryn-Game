//! N07c client capture: a real rat kill whose ANALYSER facts (state domain 15) the live session
//! applies through `analyser_transport::apply` as legacy or attributed typed events.
//! The row retains the original payload bytes, selection and totals. Flash behavior is outside
//! this replay. The consumer is the
//! analyser reducer in `apps/client/src/features/0010-analyser/protocol.rs`.
use super::*;
use oteryn_dev_client::client_runtime::analyser::{AnalyserFact, AnalyserImpact};
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemHandle};
use oteryn_protocol_oteryn::world_map::{CAPABILITY_WORLD_MAP_VIEW_V1, MapOrigin, WorldMapViewSnapshot};

fn rat_corpse_handles(map: &WorldMapViewSnapshot) -> impl Iterator<Item = (ActorPosition, std::num::NonZeroU64)> + '_ {
    map.tiles.iter().flat_map(|tile| {
        tile.items.iter().filter_map(|item| match item.origin {
            MapOrigin::Handle(handle) if item.appearance_id == 5964 => Some((tile.position, handle)),
            _ => None,
        })
    })
}

fn capture(bytes: &[u8]) -> TestResult {
    use std::io::Write;
    let root = required("NODE_BOOT_N07C_CAPTURE_DIR")?;
    let path = Path::new(&root).join("n07c-expected.txt");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)?;
    Ok(())
}

fn check_late_grants(
    client: &mut DevClientSession,
    sequence_after: u64,
    attributed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::analyser::{decode_analyser_facts, decode_attributed_analyser_facts};
    for delta in client.session_mut().raw_analyser_deltas() {
        if delta.server_sequence <= sequence_after {
            continue;
        }
        let facts = if attributed {
            decode_attributed_analyser_facts(&delta.payload)
                .map(|facts| facts.into_iter().map(|fact| fact.fact).collect())
        } else {
            decode_analyser_facts(&delta.payload)
        }
        .map_err(|error| format!("late analyser payload: {error:?}"))?;
        if facts.iter().any(|fact| matches!(fact,
            AnalyserFact::Kill { .. } | AnalyserFact::Experience { .. } |
            AnalyserFact::KillLoot { .. } | AnalyserFact::Dropped(_)
        )) {
            return Err(format!("late Rat grant at server sequence {}: {facts:?}", delta.server_sequence).into());
        }
    }
    Ok(())
}

fn track_aggressors(event: &SessionEvent, aggressors: &mut Vec<EntityRef>) -> TestResult {
    match event {
        SessionEvent::AnalyserAttributedFacts(delta) => {
            for attributed in &delta.value {
                if matches!(
                    attributed.fact,
                    AnalyserFact::DamageInput {
                        source: oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(_),
                        ..
                    }
                ) {
                    let attacker = attributed
                        .attacker
                        .ok_or("incoming creature damage has no exact attacker")?;
                    if !aggressors.contains(&attacker) {
                        aggressors.push(attacker);
                    }
                }
            }
        }
        SessionEvent::AnalyserFacts(delta)
            if delta.value.iter().any(|fact| {
                matches!(
                    fact,
                    AnalyserFact::DamageInput {
                        source: oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(_),
                        ..
                    }
                )
            }) =>
        {
            return Err("legacy creature damage cannot prove exact aggressor departure".into());
        }
        _ => {}
    }
    Ok(())
}

fn drain_aggressors(client: &mut DevClientSession, aggressors: &mut Vec<EntityRef>) -> TestResult {
    for event in client.take_events() {
        track_aggressors(&event, aggressors)?;
    }
    Ok(())
}

fn verify_no_aggressor(client: &DevClientSession, aggressors: &[EntityRef]) -> TestResult {
    let view = client
        .world_entities()
        .ok_or("aggressor check has no entity view")?;
    if let Some(attacker) = aggressors.iter().find(|id| {
        view.get(id)
            .is_some_and(|entry| entry.kind == EntityKind::Creature)
    }) {
        return Err(format!("Rat logout still has a live aggressor in view: {attacker:?}").into());
    }
    Ok(())
}

struct RatObservation<'a> {
    target_selected: bool,
    last_position: ActorPosition,
    inventory_before: &'a CharacterInventory,
    corpse: Option<ItemHandle>,
}

fn check_collateral(
    event: &SessionEvent,
    inventory_before: &CharacterInventory,
    corpse: Option<ItemHandle>,
) -> TestResult {
    match event {
        SessionEvent::Inventory(delta) if &delta.value != inventory_before => {
            Err("Rat observation changed the player's carried inventory".into())
        }
        SessionEvent::ContainerViews(delta) if !delta.value.views.is_empty() => {
            match delta.value.views.as_slice() {
                [view] if Some(view.container_handle) == corpse
                    && view.parent_handle.is_none() && view.browse.is_none() => Ok(()),
                _ => Err("Rat observation changed unrelated or nested container views".into()),
            }
        }
        _ => Ok(()),
    }
}

fn drain_rat_tail(
    client: &mut DevClientSession,
    aggressors: &mut Vec<EntityRef>,
    inventory_before: &CharacterInventory,
    corpse: ItemHandle,
) -> TestResult {
    for event in client.take_events() {
        check_collateral(&event, inventory_before, Some(corpse))?;
        track_aggressors(&event, aggressors)?;
    }
    Ok(())
}

/// Record original payload bytes of the validated analyser events consumed by this fight.
fn collect(
    client: &mut DevClientSession,
    selected: bool,
    facts: &mut Vec<AnalyserFact>,
    events: &mut Vec<String>,
    target: oteryn_dev_client::EntityRef,
    target_state: &mut RatObservation<'_>,
    aggressors: &mut Vec<EntityRef>,
) -> TestResult {
    for event in client.take_events() {
        check_collateral(&event, target_state.inventory_before, target_state.corpse)?;
        track_aggressors(&event, aggressors)?;
        let (kind, sequence) = match event {
            SessionEvent::AnalyserFacts(delta) if !selected => {
                facts.extend(delta.value);
                ("legacy", delta.server_sequence)
            }
            SessionEvent::AnalyserAttributedFacts(delta) if selected => {
                facts.extend(delta.value.into_iter().map(|fact| fact.fact));
                ("attributed", delta.server_sequence)
            }
            SessionEvent::AnalyserFacts(_) | SessionEvent::AnalyserAttributedFacts(_) => {
                return Err("analyser event disagrees with negotiated attribution".into());
            }
            SessionEvent::ActorCombatState(delta) => {
                target_state.target_selected |= delta.value.target == Some(target);
                continue;
            }
            SessionEvent::WorldSpatialEntities(delta) => {
                if let Some(entry) = delta
                    .value
                    .update
                    .iter()
                    .find(|entry| entry.entity == target)
                {
                    target_state.last_position = entry.position;
                }
                continue;
            }
            _ => continue,
        };
        let raw = client
            .session_mut()
            .raw_analyser_deltas()
            .iter()
            .find(|delta| delta.server_sequence == sequence)
            .ok_or("raw analyser delta no longer retained")?;
        let hex: String = raw.payload.iter().map(|byte| format!("{byte:02x}")).collect();
        events.push(format!(
            "{kind} {sequence} {} {} {hex}",
            raw.base_revision, raw.new_revision
        ));
    }
    Ok(())
}

// Honor step pacing and detour only around a confirmed creature.
async fn walk_rat_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    aggressors: &mut Vec<EntityRef>,
) -> TestResult {
    let center = tile(client.world_spatial().actor_position)?;
    let mut path = VecDeque::from(path.to_vec());
    let mut detours = 0;
    while let Some(direction) = path.pop_front() {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("Rat route landing missing")?;
        let step = client.step(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if step.disposition == StepDisposition::Blocked && actual == from {
            client.service_liveness(Duration::from_millis(100)).await?;
            let occupant = client
                .world_entities()
                .and_then(|view| {
                    view.iter().find(|entry| {
                        matches!(
                            entry.kind,
                            EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                        ) && tile(entry.position).ok() == Some(expected)
                    })
                })
                .map(|entry| (entry.entity, entry.kind));
            let Some((occupant, kind)) = occupant else {
                return Err(format!("BLOCKER-SERVER Rat route blocked without an occupant from={from:?} expected={expected:?} step={step:?}").into());
            };
            if kind != EntityKind::Creature {
                return Err(
                    format!("Rat route blocked by {kind:?} {occupant:?} at {expected:?}").into(),
                );
            }
            if detours == 8 {
                return Err("Rat route exhausted its creature detour budget".into());
            }
            detours += 1;
            client.service_liveness(Duration::from_millis(100)).await?;
            if tile(client.world_spatial().actor_position)? != from {
                return Err("Rat route actor moved while observing a blocked step".into());
            }
            let view = client
                .world_entities()
                .ok_or("Rat route entity view missing")?;
            let position = view.get(&occupant).map(|entry| entry.position);
            evidence(&format!(
                "N07C_CREATURE_BLOCK attempt={detours} entity={occupant:?} blocked={expected:?} current={position:?} step={step:?}"
            ));
            let blocked: std::collections::BTreeSet<_> = view
                .iter()
                .filter(|entry| &entry.entity.identity != view.own_identity())
                .filter_map(|entry| tile(entry.position).ok())
                .collect();
            if let Some(detour) = route_around_occupant(
                from,
                center,
                expected,
                &path,
                |at| !blocked.contains(&at),
                |at, direction| destination(world, at, direction),
            ) {
                path = detour.into();
                continue;
            }
            wait_for_rat_route_tile(client, occupant, from, expected, aggressors).await?;
            path.push_front(direction);
            continue;
        }
        if step.disposition != StepDisposition::Moved
            || step.world_spatial_delta.is_none()
            || actual != expected
        {
            return Err(format!(
                "Rat route step refused or diverged direction={direction:?} from={from:?} expected={expected:?} actual={actual:?} disposition={:?}",
                step.disposition
            ).into());
        }
        verdict::Harness::global().progress("walk");
        if step.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(step.step_wait_ms)))
                .await?;
        }
        drain_aggressors(client, aggressors)?;
    }
    Ok(())
}

async fn wait_for_rat_route_tile(
    client: &mut DevClientSession,
    occupant: EntityRef,
    from: TilePos,
    blocked: TilePos,
    aggressors: &mut Vec<EntityRef>,
) -> TestResult {
    for _ in 0..24 {
        client.service_liveness(Duration::from_millis(250)).await?;
        drain_aggressors(client, aggressors)?;
        if tile(client.world_spatial().actor_position)? != from {
            return Err("Rat route actor moved while waiting for the creature".into());
        }
        let view = client.world_entities().ok_or("Rat route entity view missing")?;
        let position = view.get(&occupant).map(|entry| entry.position);
        let tile_is_occupied = view.iter().any(|entry| {
            matches!(entry.kind, EntityKind::Creature | EntityKind::Npc | EntityKind::Player)
                && tile(entry.position).ok() == Some(blocked)
        });
        if !tile_is_occupied {
            evidence(&format!(
                "N07C_CREATURE_CLEARED entity={occupant:?} blocked={blocked:?} current={position:?}"
            ));
            return Ok(());
        }
    }
    Err(format!("Rat route creature did not clear its tile entity={occupant:?} blocked={blocked:?}").into())
}

async fn travel_to_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    aggressors: &mut Vec<EntityRef>,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let mut rats = Vec::new();
    let mut occupied = std::collections::BTreeSet::new();
    for source in &spawns.sources {
        for point in &source.points {
            let position = TilePos {
                x: point.x,
                y: point.y,
                floor: source.floor,
            };
            let creature = spawns
                .creatures
                .get(point.creature as usize)
                .ok_or("invalid Rat route spawn creature index")?;
            if creature.key == "oteryn:creature.rat" {
                rats.push(position);
            } else if from.floor.abs_diff(position.floor) <= 2
                && from.x.abs_diff(position.x).max(from.y.abs_diff(position.y)) <= 162
            {
                // Keep the approach outside neighboring spawn tiles before sending any step.
                // The shortest static path crossed an active Wolf spawn.
                for dx in -2..=2 {
                    for dy in -2..=2 {
                        if let (Some(x), Some(y)) = (
                            position.x.checked_add_signed(dx),
                            position.y.checked_add_signed(dy),
                        ) {
                            occupied.insert(TilePos {
                                x,
                                y,
                                floor: position.floor,
                            });
                        }
                    }
                }
            }
        }
    }
    let path = route_avoiding(
        world,
        from,
        |at| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
                && rats.iter().any(|rat| {
                    at.floor == rat.floor && at.x.abs_diff(rat.x).max(at.y.abs_diff(rat.y)) <= 1
                })
        },
        |at| !occupied.contains(&at),
    )
    .ok_or("no reachable Rat spawn outside neighboring spawn tiles")?;
    evidence(&format!("N07C_RAT_ROUTE steps={}", path.len()));
    walk_rat_route(client, world, &path, aggressors).await
}

/// Fight the adjacent creature and collect every analyser fact the server pushes for the kill.
async fn fight(
    client: &mut DevClientSession,
    selected: bool,
    aggressors: &mut Vec<EntityRef>,
    inventory_before: &CharacterInventory,
) -> TestResult<(Vec<AnalyserFact>, Vec<String>, ItemHandle)> {
    let here = client.world_spatial().actor_position;
    let target = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entry| {
                entry.kind == EntityKind::Creature
                    && entry
                        .display_name
                        .is_some_and(|name| name.as_str() == Ok("Rat"))
                    && entry.position.floor == here.floor
                    && entry
                        .position
                        .x
                        .abs_diff(here.x)
                        .max(entry.position.y.abs_diff(here.y))
                        <= 1
            })
        })
        .copied()
        .ok_or("no adjacent Rat after travel")?;
    if client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.target.is_some())
    {
        return Err("Rat attack requires an observed clear combat target".into());
    }
    if client
        .session_mut()
        .container_views()
        .is_none_or(|views| !views.views.is_empty())
    {
        return Err("Rat corpse proof requires an observed empty container tree".into());
    }
    let map = client.session_mut().world_map_snapshot().ok_or("Rat fight has no native map")?;
    let existing_corpses: Vec<_> = rat_corpse_handles(&map).map(|(_, handle)| handle).collect();
    let new_corpse = |map: &WorldMapViewSnapshot, target_position: ActorPosition| {
        rat_corpse_handles(map).find_map(|(position, handle)| {
            let same_tile = position.x == target_position.x
                && position.y == target_position.y
                && position.floor.unsigned_abs() == target_position.floor.unsigned_abs();
            (same_tile && !existing_corpses.contains(&handle)).then_some(handle)
        })
    };
    let attack = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("Rat attack refused: {attack:?}").into());
    }
    let mut target_state = RatObservation {
        target_selected: false,
        last_position: target.position,
        inventory_before,
        corpse: None,
    };
    let mut facts = Vec::new();
    let mut events = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    loop {
        let kill = facts
            .iter()
            .any(|fact| matches!(fact, AnalyserFact::Kill { .. }));
        let xp = facts.iter().any(|fact| matches!(fact, AnalyserFact::Experience { raw, gained } if *raw > 0 && *gained > 0));
        let target_removed = client.world_entities().is_some_and(|view| {
            view.get(&target.entity)
                .is_none_or(|entry| entry.kind != EntityKind::Creature)
        });
        let corpse_visible = client.session_mut().world_map_snapshot().is_some_and(|map| {
            new_corpse(&map, target_state.last_position).is_some()
        });
        if target_state.target_selected && kill && xp && target_removed && corpse_visible {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "Rat analyser settlement deadline target={} kill={kill} xp={xp} target_removed={target_removed} corpse_visible={corpse_visible} target_id={:?} initial={:?} last={:?} facts={facts:?}",
                target_state.target_selected, target.entity, target.position, target_state.last_position
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        collect(
            client,
            selected,
            &mut facts,
            &mut events,
            target.entity,
            &mut target_state,
            aggressors,
        )?;
    }
    let entities = client
        .world_entities()
        .ok_or("Rat settlement has no entity observation")?;
    if entities
        .get(&target.entity)
        .is_some_and(|entry| entry.kind == EntityKind::Creature)
    {
        return Err("Rat kill fact left the attacked Rat alive".into());
    }
    let map = client.session_mut().world_map_snapshot().ok_or("Rat settlement has no native map")?;
    let handle = new_corpse(&map, target_state.last_position)
        .ok_or("Rat settlement has no new corpse at the target's last position")?;
    target_state.corpse = Some(handle);
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("Rat corpse USE refused: {used:?}").into());
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    let entries = loop {
        if let Some(views) = client.session_mut().container_views() {
            match views.views.as_slice() {
                [] => {}
                [view] if view.container_handle == handle && view.parent_handle.is_none()
                    && view.browse.is_none() => break view.entries.clone(),
                _ => return Err("Rat corpse USE opened unrelated or nested container views".into()),
            }
        }
        if tokio::time::Instant::now() >= until {
            return Err("Rat corpse container delta missing".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    // Open the fresh corpse before its first decay stage, then watch for late duplicate facts.
    for _ in 0..8 {
        client.service_liveness(Duration::from_millis(100)).await?;
        collect(
            client,
            selected,
            &mut facts,
            &mut events,
            target.entity,
            &mut target_state,
            aggressors,
        )?;
    }
    let counts = |items: Vec<(u32, u32)>| {
        let mut counts = BTreeMap::<u32, u64>::new();
        for (id, count) in items {
            *counts.entry(id).or_default() += u64::from(count);
        }
        counts
    };
    let actual = counts(
        entries
            .iter()
            .map(|item| (item.item_definition_ref.get(), item.count.get()))
            .collect(),
    );
    let reported = counts(
        facts
            .iter()
            .filter_map(|fact| match fact {
                AnalyserFact::KillLoot { corpse_items, .. } => Some(corpse_items),
                _ => None,
            })
            .flatten()
            .map(|item| (item.item_type.get(), u32::from(item.count.get())))
            .collect(),
    );
    let mut actual_gold = 0;
    let mut actual_cheese = 0;
    for item in &entries {
        match item.appearance_id {
            3031 => actual_gold += u64::from(item.count.get()),
            3607 => actual_cheese += u64::from(item.count.get()),
            appearance => {
                return Err(format!("unexpected Rat corpse item appearance={appearance}").into());
            }
        }
    }
    let reported_gold: u64 = facts
        .iter()
        .filter_map(|fact| match fact {
            AnalyserFact::KillLoot { gold, .. } => Some(*gold),
            _ => None,
        })
        .sum();
    if actual_gold != reported_gold || actual_gold > 4 || actual_cheese > 1 {
        return Err(format!("Rat corpse totals gold={actual_gold} cheese={actual_cheese} analyser_gold={reported_gold}").into());
    }
    if actual != reported {
        return Err(format!(
            "Rat corpse loot differs from analyser facts actual={actual:?} reported={reported:?}"
        )
        .into());
    }
    evidence(&format!(
        "N07C_RAT_CORPSE gold={actual_gold} cheese={actual_cheese}"
    ));
    Ok((facts, events, handle))
}

fn line(fact: &AnalyserFact) -> String {
    match fact {
        AnalyserFact::Kill { .. } => "kill".into(),
        AnalyserFact::Experience { raw, gained } => format!("xp {raw} {gained}"),
        AnalyserFact::KillLoot {
            corpse_items, gold, ..
        } => format!(
            "loot {gold} {}",
            corpse_items
                .iter()
                .map(|item| u64::from(item.count.get()))
                .sum::<u64>()
        ),
        AnalyserFact::SupplyUsed(item) => format!("supply {}", item.count.get()),
        AnalyserFact::Impact(AnalyserImpact::Damage { value, .. }) => format!("damage {value}"),
        AnalyserFact::Impact(AnalyserImpact::Healing(value)) => format!("healing {value}"),
        AnalyserFact::DamageInput { value, .. } => format!("received {value}"),
        AnalyserFact::Dropped(count) => format!("dropped {count}"),
    }
}

async fn experience(client: &mut DevClientSession) -> TestResult<u64> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await?;
    general_stats::validate(&reply.payload, general_stats::selected(client))?;
    if reply.status != CommandStatus::Accepted || reply.payload.first() != Some(&1) {
        return Err("Rat experience read did not return GeneralStats".into());
    }
    Ok(u64::from_le_bytes(
        reply
            .payload
            .get(1..9)
            .ok_or("Rat experience absent")?
            .try_into()?,
    ))
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("Rat capture logout refused: {reply:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_world(clients, 0x35).await?;
    if !client.selected_capabilities().contains(&10) {
        return Err("analyser capability 10 not selected".into());
    }
    if !client.selected_capabilities().contains(&CAPABILITY_WORLD_MAP_VIEW_V1) {
        return Err("Rat corpse proof requires the native map capability".into());
    }
    if !client.selected_capabilities().contains(&oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1) {
        return Err("Rat corpse proof requires the native container tree capability".into());
    }
    let mut aggressors = Vec::new();
    travel_to_rat(&mut client, world, &metadata.spawns, &mut aggressors).await?;
    verdict::Harness::global().progress("rat-attack");
    let attribution_selected = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1);
    let before_xp = experience(&mut client).await?;
    drain_aggressors(&mut client, &mut aggressors)?;
    let combat_session = client.join_snapshot().game_session_id;
    let sequence_before = client.last_server_sequence();
    let inventory_before = client.inventory().cloned().ok_or("Rat fight inventory missing")?;
    let (facts, events, corpse) =
        fight(&mut client, attribution_selected, &mut aggressors, &inventory_before).await?;
    let sequence_after = client.last_server_sequence();
    if sequence_after <= sequence_before {
        return Err("Rat combat did not advance the admitting session's sequence".into());
    }
    let kills = facts
        .iter()
        .filter(|fact| matches!(fact, AnalyserFact::Kill { race: Some(race) } if race.get() == 615))
        .count();
    let (mut raw, mut gained, mut gold, mut items, mut damage) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for fact in &facts {
        match fact {
            AnalyserFact::Impact(AnalyserImpact::Damage { value, .. }) => {
                damage += u64::from(value.get());
            }
            AnalyserFact::Experience { raw: r, gained: g } => {
                raw += r;
                gained += g;
            }
            AnalyserFact::KillLoot {
                corpse_items,
                gold: g,
                ..
            } => {
                gold += g;
                items += corpse_items
                    .iter()
                    .map(|item| u64::from(item.count.get()))
                    .sum::<u64>();
            }
            _ => {}
        }
    }
    if kills != 1
        || damage != 20
        || raw != 5
        || gained == 0
        || facts
            .iter()
            .any(|fact| matches!(fact, AnalyserFact::Dropped(_))
                || matches!(fact, AnalyserFact::Kill { race } | AnalyserFact::KillLoot { race, .. }
                    if race.is_none_or(|race| race.get() != 615)))
    {
        return Err(format!(
            "incomplete Rat analyser settlement kills={kills} damage={damage} raw_xp={raw} gained_xp={gained} gold={gold}"
        ).into());
    }
    let expected_xp = before_xp
        .checked_add(gained)
        .ok_or("Rat experience overflow")?;
    let after_xp = experience(&mut client).await?;
    if after_xp != expected_xp {
        return Err(format!(
            "Rat experience before={before_xp} expected={expected_xp} actual={after_xp}"
        )
        .into());
    }
    let saved_position = client.world_spatial().actor_position;
    drain_rat_tail(&mut client, &mut aggressors, &inventory_before, corpse)?;
    check_late_grants(&mut client, sequence_after, attribution_selected)?;
    verify_no_aggressor(&client, &aggressors)?;
    let combat_expiry = tokio::time::Instant::now() + Duration::from_secs(60);
    verdict::Harness::global().bounded_wait(combat_expiry, "pve-logout-lock");
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.in_fight)
    {
        if tokio::time::Instant::now() >= combat_expiry {
            return Err("Rat combat did not release the observed PvE logout lock".into());
        }
        client.service_liveness(Duration::from_millis(200)).await?;
        drain_rat_tail(&mut client, &mut aggressors, &inventory_before, corpse)?;
        check_late_grants(&mut client, sequence_after, attribution_selected)?;
        verify_no_aggressor(&client, &aggressors)?;
    }
    logout(&mut client).await?;
    drain_rat_tail(&mut client, &mut aggressors, &inventory_before, corpse)?;
    if client.inventory() != Some(&inventory_before) {
        return Err("Rat observation changed the player's carried inventory".into());
    }
    check_late_grants(&mut client, sequence_after, attribution_selected)?;
    drop(client);
    wait_character_released(clients, 1).await?;

    let mut fresh = connect_world(clients, 0x36).await?;
    let durable_xp = experience(&mut fresh).await?;
    if fresh.join_snapshot().game_session_id == combat_session
        || fresh.world_spatial().actor_position != saved_position
        || durable_xp != expected_xp
    {
        return Err(format!(
            "Rat relog state mismatch expected_xp={expected_xp} actual_xp={durable_xp}"
        )
        .into());
    }
    logout(&mut fresh).await?;
    drop(fresh);
    wait_character_released(clients, 1).await?;

    let session_hex = combat_session
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    evidence(&format!(
        "N07C_DURABLE_XP before={before_xp} after={after_xp} relog={durable_xp}"
    ));
    let lines: Vec<String> = facts.iter().map(line).collect();
    let mut expected = format!(
        "capture_kind=raw-analyser-v1\nsession={session_hex}\nsequence_before={sequence_before}\nsequence_after={sequence_after}\nattribution_selected={attribution_selected}\ncoverage=totals-and-typed-events;flash-not-exercised\nevent_count={}\nkills={kills}\nraw_xp={raw}\ngained_xp={gained}\ngold={gold}\nloot_items={items}\nfacts={}\n",
        events.len(),
        lines.join("|")
    );
    for (index, event) in events.iter().enumerate() {
        expected.push_str(&format!("event_{index}={event}\n"));
    }
    capture(expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(900), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=N07c.client status=CAPTURED evidence=raw-analyser-deltas;{observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=N07c.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=N07c.client status=FAIL evidence=timeout"),
    }
}
