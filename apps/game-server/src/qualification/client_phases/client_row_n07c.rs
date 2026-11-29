//! N07c client capture: a real rat kill whose ANALYSER facts (state domain 15) the live session
//! applies through `analyser_transport::apply` as legacy or attributed typed events.
//! The row retains the original payload bytes, selection and totals. Flash behavior is outside
//! this replay. The consumer is the
//! analyser reducer in `apps/client/src/features/0010-analyser/protocol.rs`.
use super::*;
use oteryn_dev_client::client_runtime::analyser::{AnalyserFact, AnalyserImpact};
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::item_view::{CharacterInventory, OpenContainer};
use oteryn_protocol_oteryn::world_map::{
    CAPABILITY_WORLD_MAP_VIEW_V1, MapOrigin, WorldMapViewSnapshot,
};

fn rat_corpse_handles(
    map: &WorldMapViewSnapshot,
) -> impl Iterator<Item = (ActorPosition, std::num::NonZeroU64)> + '_ {
    map.tiles.iter().flat_map(|tile| {
        tile.items.iter().filter_map(|item| match item.origin {
            MapOrigin::Handle(handle) if item.appearance_id == 5964 => {
                Some((tile.position, handle))
            }
            _ => None,
        })
    })
}

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    let root = required("NODE_BOOT_N07C_CAPTURE_DIR")?;
    let path = Path::new(&root).join(name);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)?;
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
        if matches!(
            event,
            SessionEvent::AnalyserFacts(_) | SessionEvent::AnalyserAttributedFacts(_)
        ) {
            return Err("unexpected analyser batch during the Rat approach".into());
        }
        track_aggressors(&event, aggressors)?;
    }
    Ok(())
}

fn live_aggressor(
    client: &DevClientSession,
    aggressors: &[EntityRef],
) -> TestResult<Option<EntityRef>> {
    let view = client
        .world_entities()
        .ok_or("aggressor check has no entity view")?;
    Ok(aggressors.iter().copied().find(|id| {
        view.get(id)
            .is_some_and(|entry| entry.kind == EntityKind::Creature)
    }))
}

fn verify_no_aggressor(client: &DevClientSession, aggressors: &[EntityRef]) -> TestResult {
    if let Some(attacker) = live_aggressor(client, aggressors)? {
        return Err(format!("Rat logout still has a live aggressor in view: {attacker:?}").into());
    }
    Ok(())
}

struct RatObservation<'a> {
    target_selected: bool,
    last_position: ActorPosition,
    inventory_before: &'a CharacterInventory,
    corpse: Option<OpenContainer>,
    health: u32,
    received: u64,
    recovered: u64,
    hp_frames: Vec<(u64, u64, u32, u32)>,
}

fn record_player_hp(state: &mut RatObservation<'_>, sequence: u64, tick: u64, next: u32) {
    if state.health != next {
        state.hp_frames.push((sequence, tick, state.health, next));
    }
    state.received += u64::from(state.health.saturating_sub(next));
    state.recovered += u64::from(next.saturating_sub(state.health));
    evidence(&format!(
        "N07C_COMBAT_VITALS sequence={sequence} before={} after={next}",
        state.health
    ));
    state.health = next;
}

fn check_collateral(
    event: &SessionEvent,
    inventory_before: &CharacterInventory,
    corpse: Option<&OpenContainer>,
) -> TestResult {
    match event {
        SessionEvent::Inventory(delta) if &delta.value != inventory_before => {
            Err("Rat observation changed the player's carried inventory".into())
        }
        SessionEvent::ContainerViews(delta) if !delta.value.views.is_empty() => {
            Err("Rat observation changed unrelated or nested container views".into())
        }
        SessionEvent::OpenContainer(delta)
            if delta.value != OpenContainer::default() && Some(&delta.value) != corpse =>
        {
            Err("Rat observation opened an unrelated corpse or changed its contents".into())
        }
        _ => Ok(()),
    }
}

fn drain_rat_tail(
    client: &mut DevClientSession,
    aggressors: &mut Vec<EntityRef>,
    inventory_before: &CharacterInventory,
    corpse: &OpenContainer,
) -> TestResult {
    for event in client.take_events() {
        check_collateral(&event, inventory_before, Some(corpse))?;
        track_aggressors(&event, aggressors)?;
        let late_sequence = match &event {
            SessionEvent::AnalyserFacts(delta) if !delta.value.is_empty() => {
                Some(delta.server_sequence)
            }
            SessionEvent::AnalyserAttributedFacts(delta) if !delta.value.is_empty() => {
                Some(delta.server_sequence)
            }
            _ => None,
        };
        if let Some(sequence) = late_sequence {
            return Err(
                format!("late Rat analyser settlement at server sequence {sequence}").into(),
            );
        }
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
        check_collateral(
            &event,
            target_state.inventory_before,
            target_state.corpse.as_ref(),
        )?;
        track_aggressors(&event, aggressors)?;
        let (kind, sequence) = match event {
            SessionEvent::AnalyserFacts(delta) if !selected => {
                facts.extend(delta.value);
                ("legacy", delta.server_sequence)
            }
            SessionEvent::AnalyserAttributedFacts(delta) if selected => {
                for attributed in delta.value {
                    if matches!(attributed.fact, AnalyserFact::DamageInput { .. })
                        && attributed.attacker != Some(target)
                    {
                        return Err(
                            format!("N07c unexpected incoming attacker: {attributed:?}").into()
                        );
                    }
                    facts.push(attributed.fact);
                }
                ("attributed", delta.server_sequence)
            }
            SessionEvent::AnalyserFacts(_) | SessionEvent::AnalyserAttributedFacts(_) => {
                return Err("analyser event disagrees with negotiated attribution".into());
            }
            SessionEvent::ActorVitals(delta) => {
                record_player_hp(
                    target_state,
                    delta.server_sequence,
                    delta.new_revision,
                    delta.value.health,
                );
                continue;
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
        let hex: String = raw
            .payload
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        events.push(format!(
            "{kind} {sequence} {} {} {hex}",
            raw.base_revision, raw.new_revision
        ));
    }
    Ok(())
}

// Honor server step pacing and fail the first refused step.
async fn walk_rat_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    mut observe: impl FnMut(&mut DevClientSession) -> TestResult<bool>,
) -> TestResult<Option<TilePos>> {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("Rat route landing missing")?;
        harness_support::route_step(client, direction, expected).await?;
        if observe(client)? {
            return Ok(None);
        }
    }
    Ok(None)
}

async fn move_to_encounter_tile(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    aggressors: &mut Vec<EntityRef>,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let mut spawn_exclusions = std::collections::BTreeSet::new();
    for source in &spawns.sources {
        for point in &source.points {
            if from.floor.abs_diff(source.floor) > 2
                || from.x.abs_diff(point.x).max(from.y.abs_diff(point.y)) > 162
            {
                continue;
            }
            for dx in -2..=2 {
                for dy in -2..=2 {
                    if let (Some(x), Some(y)) = (
                        point.x.checked_add_signed(dx),
                        point.y.checked_add_signed(dy),
                    ) {
                        spawn_exclusions.insert(TilePos {
                            x,
                            y,
                            floor: source.floor,
                        });
                    }
                }
            }
        }
    }
    let open_ground = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone() && !tile.no_logout())
            && !spawn_exclusions.contains(&at)
    };
    let path = route_avoiding(
        world,
        from,
        |at| {
            open_ground(at)
                && [
                    StepDirection::North,
                    StepDirection::East,
                    StepDirection::South,
                    StepDirection::West,
                ]
                .into_iter()
                .filter(|&direction| {
                    destination(world, at, direction)
                        .is_some_and(|adjacent| adjacent.floor == at.floor && open_ground(adjacent))
                })
                .count()
                    >= 3
        },
        |at| !spawn_exclusions.contains(&at),
    )
    .ok_or("no isolated open ground for the Rat placement")?;
    evidence(&format!("N07C_RAT_ROUTE steps={}", path.len()));
    let blocked = walk_rat_route(client, world, &path, |client| {
        drain_aggressors(client, aggressors)?;
        Ok(false)
    })
    .await?;
    if let Some(blocked) = blocked {
        return Err(format!("Rat approach has no detour around {blocked:?}").into());
    }
    verify_no_aggressor(client, aggressors)?;
    Ok(())
}

async fn place_rat(client: &mut DevClientSession) -> TestResult<EntityRef> {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let answer = full_e2ef5::with_observer_liveness(client, async {
        request_spawn(session, "oteryn:qualification.n07c-gold-rat".into())
            .await
            .map_err(Into::into)
    })
    .await?;
    let exact = parse_spawned_entity(&answer)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    verdict::Harness::global().bounded_wait(deadline, "rat-placement");
    loop {
        if let Some(rat) = client.world_entities().and_then(|view| view.get(&exact))
            && rat.kind == EntityKind::Creature
            && rat
                .display_name
                .is_some_and(|name| name.as_str() == Ok("Rat"))
        {
            evidence(&format!(
                "FIXTURE_PLACEMENT row=N07c rat={exact:?} position={:?}",
                rat.position
            ));
            return Ok(exact);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("placed Rat missing from the live entity stream".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// Fight the adjacent creature and collect every analyser fact the server pushes for the kill.
async fn fight(
    client: &mut DevClientSession,
    selected: bool,
    exact: EntityRef,
    aggressors: &mut Vec<EntityRef>,
    inventory_before: &CharacterInventory,
) -> TestResult<(Vec<AnalyserFact>, Vec<String>, OpenContainer, ActorPosition)> {
    let target = client
        .world_entities()
        .and_then(|view| view.get(&exact))
        .copied()
        .ok_or("placed Rat absent before attack")?;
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
    if client
        .open_container()
        .is_none_or(|view| view.container_handle.is_some() || !view.entries.is_empty())
    {
        return Err("Rat corpse proof requires an observed closed corpse view".into());
    }
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("Rat fight has no native map")?;
    let existing_corpses: Vec<_> = rat_corpse_handles(&map).map(|(_, handle)| handle).collect();
    let new_corpse = |map: &WorldMapViewSnapshot, target_position: ActorPosition| {
        let mut candidates = rat_corpse_handles(map).filter_map(|(position, handle)| {
            let same_tile = position.x == target_position.x
                && position.y == target_position.y
                && position.floor == target_position.floor;
            (same_tile && !existing_corpses.contains(&handle)).then_some(handle)
        });
        let handle = candidates.next()?;
        candidates.next().is_none().then_some(handle)
    };
    let health = client
        .session_mut()
        .actor_vitals()
        .ok_or("Rat fight initial server vitals missing")?
        .health;
    let mut target_state = RatObservation {
        target_selected: false,
        last_position: target.position,
        inventory_before,
        corpse: None,
        health,
        received: 0,
        recovered: 0,
        hp_frames: Vec::new(),
    };
    let mut facts = Vec::new();
    let mut events = Vec::new();
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    let engage = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if engage.disposition != AttackIntentDisposition::Ok {
        return Err(format!("Rat initial attack refused: {engage:?}").into());
    }
    let first_hit_deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    while !facts
        .iter()
        .any(|fact| matches!(fact, AnalyserFact::Impact(AnalyserImpact::Damage { .. })))
    {
        if tokio::time::Instant::now() >= first_hit_deadline {
            return Err("N07c initial attack never produced its first committed swing".into());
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
    // Deliberately stop auto-attacking after provoking the Rat. The pause
    // allows a real incoming hit before the player resumes the same fight.
    let pause = client.session_mut().attack_target(None).await?;
    if pause.disposition != AttackIntentDisposition::Ok {
        return Err(format!("Rat hold-fire command refused: {pause:?}").into());
    }
    // Match the production Stop control's settlement barrier. Its Accepted
    // reply can precede the combat-state delta that clears the selected Rat.
    while target_state.received == 0
        || client
            .session_mut()
            .combat_state()
            .is_none_or(|state| state.target.is_some())
    {
        if tokio::time::Instant::now() >= first_hit_deadline {
            return Err("N07c hold-fire did not clear the target and observe a live hit".into());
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
    let attack = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if attack.disposition != AttackIntentDisposition::Ok {
        return Err(format!("Rat resume attack refused: {attack:?}").into());
    }
    evidence(&format!(
        "N07C_RAT_TARGET entity={:?} provoke_command={} hold_command={} finish_command={}",
        target.entity, engage.command_id, pause.command_id, attack.command_id
    ));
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
        let corpse_visible = client
            .session_mut()
            .world_map_snapshot()
            .is_some_and(|map| new_corpse(&map, target_state.last_position).is_some());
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
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("Rat settlement has no native map")?;
    let handle = new_corpse(&map, target_state.last_position)
        .ok_or("Rat settlement has no new corpse at the target's last position")?;
    evidence(&format!("N07C_CORPSE_USE handle={handle}"));
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("Rat corpse USE refused: {used:?}").into());
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    let corpse = loop {
        if let Some(view) = client
            .open_container()
            .filter(|view| view.container_handle == Some(handle))
        {
            break view.clone();
        }
        if tokio::time::Instant::now() >= until {
            return Err("Rat corpse container delta missing".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    target_state.corpse = Some(corpse.clone());
    let entries = &corpse.entries;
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
    use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
    let spell = client_spell_journey::spell_index(native_spell_book()?, "exura infir")?;
    let recovery = client.cast_spell(spell, SpellTarget::None, false).await?;
    if recovery.status != CommandStatus::Accepted
        || recovery.disposition != SpellCastDisposition::Cast
    {
        return Err(format!("N07c native healing refused on first attempt: {recovery:?}").into());
    }
    let recovered = recovery
        .actor_vitals_delta
        .as_ref()
        .ok_or("N07c native healing has no committed vitals")?;
    let recovered_at = recovered.server_sequence;
    collect(
        client,
        selected,
        &mut facts,
        &mut events,
        target.entity,
        &mut target_state,
        aggressors,
    )?;
    record_player_hp(
        &mut target_state,
        recovered_at,
        recovered.new_revision,
        recovered.value.health,
    );
    let recovery_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        collect(
            client,
            selected,
            &mut facts,
            &mut events,
            target.entity,
            &mut target_state,
            aggressors,
        )?;
        if target_state.recovered > 0
            && facts
                .iter()
                .any(|fact| matches!(fact, AnalyserFact::Impact(AnalyserImpact::Healing(_))))
        {
            break;
        }
        if tokio::time::Instant::now() >= recovery_deadline {
            return Err("N07c native healing lacks positive live HP and analyser events".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    check_committed_player_hp(
        client,
        &target_state.hp_frames,
        (recovery.command_id, recovered_at),
    )?;
    check_committed_swings(
        client.join_snapshot().game_session_id.as_bytes(),
        [engage.command_id, attack.command_id],
        target.entity,
        &facts,
    )?;
    let received: Vec<_> = facts
        .iter()
        .filter_map(|fact| match fact {
            AnalyserFact::DamageInput { value, .. } => Some(value.get()),
            _ => None,
        })
        .collect();
    let healing: Vec<_> = facts
        .iter()
        .filter_map(|fact| match fact {
            AnalyserFact::Impact(AnalyserImpact::Healing(value)) => Some(value.get()),
            _ => None,
        })
        .collect();
    let incoming_hp: Vec<_> = target_state
        .hp_frames
        .iter()
        .filter_map(|&(_, _, before, after)| before.checked_sub(after).filter(|&delta| delta != 0))
        .collect();
    let recovered_hp: Vec<_> = target_state
        .hp_frames
        .iter()
        .filter_map(|&(_, _, before, after)| after.checked_sub(before).filter(|&delta| delta != 0))
        .collect();
    if received != incoming_hp || healing != recovered_hp || healing.is_empty() {
        return Err(format!(
            "N07c analyser combat amounts received={received:?} expected_received={incoming_hp:?} healing={healing:?} expected_healing={recovered_hp:?}"
        ).into());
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
    for item in entries {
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
    if reported_gold != actual_gold || !(1..=4).contains(&actual_gold) || actual_cheese > 1 {
        return Err(format!("Rat corpse totals gold={actual_gold} cheese={actual_cheese} analyser_gold={reported_gold}").into());
    }
    if actual != reported {
        return Err(format!(
            "Rat corpse mint differs from kill-time analyser loot actual={actual:?} reported={reported:?}"
        )
        .into());
    }
    evidence(&format!(
        "N07C_RAT_CORPSE target={:?} handle={handle} gold={actual_gold} cheese={actual_cheese}",
        target.entity
    ));
    Ok((facts, events, corpse, target_state.last_position))
}

fn check_committed_player_hp(
    client: &DevClientSession,
    frames: &[(u64, u64, u32, u32)],
    recovery: (u64, u64),
) -> TestResult {
    use super::harness_support::{
        DamageKey, DamageValue, ServerDamageEvidence, server_damage_oracle,
    };
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
    let own = *client
        .world_entities()
        .ok_or("N07c own entity view missing")?
        .own_identity();
    let session = hex(client.join_snapshot().game_session_id.as_bytes());
    let prefix = format!("session={session} entity={} generation=", hex(&own));
    let log = std::fs::read_to_string(required("NODE_BOOT_GAMEPLAY_LOG")?)?;
    let mut evidence_records = Vec::new();
    for line in log
        .lines()
        .filter(|line| line.contains("event=committed_player_hp "))
    {
        let Some((_, tail)) = line.split_once(&prefix) else {
            continue;
        };
        let mut fields = tail.split_ascii_whitespace();
        let generation = fields
            .next()
            .ok_or("N07c missing own generation")?
            .parse()?;
        let number = |text: Option<&str>, key| -> TestResult<u64> {
            Ok(text
                .and_then(|text| text.strip_prefix(key))
                .ok_or("N07c missing committed HP field")?
                .parse()?)
        };
        let command = number(fields.next(), "command_id=")?;
        let tick = number(fields.next(), "tick=")?;
        let sequence = number(fields.next(), "sequence=")?;
        let before = number(fields.next(), "hp_before=")?;
        let after = number(fields.next(), "hp_after=")?;
        evidence_records.push(ServerDamageEvidence {
            key: DamageKey {
                target: EntityRef {
                    identity: own,
                    generation,
                },
                command_id: if command == 0 { tick } else { command },
                server_sequence: sequence,
            },
            value: DamageValue::Hp { before, after },
        });
    }
    if evidence_records.len() != frames.len() {
        return Err(format!("N07c committed HP record count mismatch: frames={frames:?} evidence={evidence_records:?}").into());
    }
    for &(sequence, tick, before, after) in frames {
        let target = evidence_records
            .iter()
            .find(|record| record.key.server_sequence == sequence)
            .ok_or("N07c no server record for player HP sequence")?
            .key
            .target;
        let command_id = if sequence == recovery.1 {
            recovery.0
        } else {
            tick
        };
        server_damage_oracle(
            DamageKey {
                target,
                command_id,
                server_sequence: sequence,
            },
            DamageValue::Hp {
                before: u64::from(before),
                after: u64::from(after),
            },
            &evidence_records,
        )?;
        evidence(&format!(
            "N07C_HP_ORACLE session={session} entity={target:?} command_or_tick={command_id} sequence={sequence} before={before} after={after}"
        ));
    }
    if !frames
        .iter()
        .any(|&(sequence, _, before, after)| sequence == recovery.1 && after > before)
    {
        return Err("N07c no positive HP rise at the native cast result".into());
    }
    Ok(())
}

fn check_committed_swings(
    session: &[u8],
    commands: [u64; 2],
    target: EntityRef,
    facts: &[AnalyserFact],
) -> TestResult {
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
    let log = std::fs::read_to_string(required("NODE_BOOT_GAMEPLAY_LOG")?)?;
    let mut hp = 20u32;
    use harness_support::{DamageValue, ServerDamageEvidence, SwingKey};
    let mut committed = Vec::new();
    for command_id in commands {
        let prefix = format!(
            "session={} command_id={command_id} creature={} generation={} ordinal=",
            hex(session),
            hex(&target.identity),
            target.generation
        );
        let mut last_ordinal = None;
        for line in log
            .lines()
            .filter(|line| line.contains("event=committed_creature_swing "))
            .filter_map(|line| line.split_once(&prefix).map(|(_, tail)| tail))
        {
            let mut fields = line.split_ascii_whitespace();
            let ordinal: u64 = fields.next().ok_or("N07c missing swing ordinal")?.parse()?;
            let value = |text: Option<&str>, key: &str| -> TestResult<u32> {
                Ok(text
                    .and_then(|text| text.strip_prefix(key))
                    .ok_or("N07c missing swing HP")?
                    .parse()?)
            };
            let before = value(fields.next(), "hp_before=")?;
            let after = value(fields.next(), "hp_after=")?;
            if before != hp || after > before || last_ordinal.is_some_and(|last| ordinal <= last) {
                return Err(format!("N07c discontinuous committed creature swing: {line}").into());
            }
            last_ordinal = Some(ordinal);
            hp = after;
            if before > after {
                committed.push(ServerDamageEvidence {
                    key: SwingKey {
                        target,
                        command_id,
                        ordinal,
                    },
                    value: DamageValue::Hit(u64::from(before - after)),
                });
            }
            evidence(&format!("N07C_SWING_ORACLE {prefix}{line}"));
        }
    }
    let actual: Vec<_> = facts
        .iter()
        .filter_map(|fact| match fact {
            AnalyserFact::Impact(AnalyserImpact::Damage { value, .. }) => Some(value.get()),
            _ => None,
        })
        .collect();
    if hp != 0 || committed.len() != actual.len() {
        return Err(format!(
            "N07c committed swing oracle mismatch hp={hp} committed={committed:?} actual={actual:?}"
        )
        .into());
    }
    for (record, amount) in committed.iter().zip(actual) {
        harness_support::server_damage_oracle(
            record.key,
            DamageValue::Hit(u64::from(amount)),
            &committed,
        )?;
    }
    Ok(())
}

async fn collect_corpse_gold(
    client: &mut DevClientSession,
    inventory: &CharacterInventory,
    corpse: &OpenContainer,
    aggressors: &mut Vec<EntityRef>,
) -> TestResult<(CharacterInventory, OpenContainer, u64, u64)> {
    use oteryn_dev_client::{ItemMoveDestination, ItemMoveIntent};
    use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

    let mut coins = corpse
        .entries
        .iter()
        .filter(|entry| entry.appearance_id == 3031);
    let gold = coins.next().ok_or("Rat corpse gold stack missing")?;
    if coins.next().is_some() {
        return Err("Rat pickup requires exactly one corpse gold stack".into());
    }
    let mut expected_inventory = inventory.clone();
    let mut expected_corpse = corpse.clone();
    expected_corpse
        .entries
        .retain(|entry| entry.handle != gold.handle);
    let mut saw_inventory = false;
    let mut saw_corpse = false;
    let result = client
        .move_item(&ItemMoveIntent {
            source: gold.handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if result.status != CommandStatus::Accepted || result.outcome != ItemMoveOutcome::Moved {
        return Err(format!("Rat gold transfer refused: {result:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            track_aggressors(&event, aggressors)?;
            match &event {
                SessionEvent::Inventory(delta) => {
                    if saw_inventory || !gold_transfer_matches(inventory, &delta.value, gold) {
                        return Err("Rat pickup changed unrelated carried items".into());
                    }
                    saw_inventory = true;
                    expected_inventory = delta.value.clone();
                }
                SessionEvent::OpenContainer(delta) => {
                    if saw_corpse || delta.value != expected_corpse {
                        return Err("Rat pickup changed unrelated corpse contents".into());
                    }
                    saw_corpse = true;
                }
                SessionEvent::AnalyserFacts(_) | SessionEvent::AnalyserAttributedFacts(_) => {
                    return Err("Rat pickup repeated kill-time analyser credit".into());
                }
                _ => check_collateral(&event, &expected_inventory, Some(&expected_corpse))?,
            }
        }
        if saw_inventory && saw_corpse {
            evidence(&format!(
                "N07C_GOLD_PICKUP handle={} quantity={}",
                gold.handle, gold.count
            ));
            return Ok((
                expected_inventory,
                expected_corpse,
                result.command_id,
                result.result_server_sequence,
            ));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Rat pickup has no committed inventory and corpse deltas".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn gold_transfer_matches(
    before: &CharacterInventory,
    after: &CharacterInventory,
    gold: &oteryn_protocol_oteryn::item_view::ItemEntry,
) -> bool {
    let mut after = after.clone();
    after.entries.sort_by_key(|entry| entry.handle);
    let matches = |mut expected: CharacterInventory| {
        expected.entries.sort_by_key(|entry| entry.handle);
        expected == after
    };
    let mut new_stack = before.clone();
    new_stack.entries.push(gold.clone());
    if matches(new_stack) {
        return true;
    }
    before.entries.iter().enumerate().any(|(index, entry)| {
        entry.item_definition_ref == gold.item_definition_ref
            && entry.sub_type == gold.sub_type
            && (1..=gold.count.get()).any(|merged| {
                let Some(increased) = entry.count.checked_add(merged) else {
                    return false;
                };
                let mut expected = before.clone();
                expected.entries[index].count = increased;
                if let Some(remainder) = std::num::NonZeroU32::new(gold.count.get() - merged) {
                    let mut rest = gold.clone();
                    rest.count = remainder;
                    expected.entries.push(rest);
                }
                matches(expected)
            })
    })
}

fn carried_gold(inventory: &CharacterInventory) -> u64 {
    inventory
        .entries
        .iter()
        .filter(|entry| entry.appearance_id == 3031)
        .map(|entry| u64::from(entry.count.get()))
        .sum()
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
            &[1, 0, 0, 20],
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

fn n07c_maximum_capacity(level: i64, vocation: &str) -> Option<u32> {
    let level = u32::try_from(level).ok().filter(|level| *level > 0)?;
    let (gain, base) = match vocation {
        "none" => (2_000_u32, 56_000_u32),
        "sorcerer" | "druid" => (1_000, 59_000),
        "paladin" if level >= 8 => (2_000, 51_000),
        "knight" | "monk" if level >= 8 => (2_500, 47_000),
        "paladin" | "knight" | "monk" => (1_000, 59_000),
        _ => return None,
    };
    gain.checked_mul(level)?.checked_add(base)
}

async fn n07c_committed_maximum_capacity(
    database: &mut sqlx::PgConnection,
    character: &[u8],
) -> TestResult<u32> {
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, COALESCE(b.vocation,'none')
         FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(database)
    .await?;
    n07c_maximum_capacity(level, &vocation).ok_or_else(|| {
        format!("N07c invalid capacity oracle level={level} vocation={vocation}").into()
    })
}

// Weights in centi-ounces from the item records in imports/canary/items-xml/items.xml.
fn n07c_item_weight(id: u32) -> TestResult<i64> {
    match id {
        266 | 268 => Ok(270),
        2854 | 3003 => Ok(1_800),
        3031 | 3035 => Ok(10),
        3272 | 21348 | 21350 => Ok(1_500),
        3350 => Ok(3_100),
        3355 => Ok(2_200),
        3357 => Ok(12_000),
        3412 => Ok(4_000),
        3446 => Ok(80),
        3447 => Ok(70),
        3457 => Ok(3_500),
        3552 => Ok(900),
        3559 => Ok(1_800),
        3561 => Ok(2_400),
        3577 => Ok(1_300),
        3578 => Ok(520),
        3582 => Ok(2_000),
        3585 => Ok(150),
        21351 => Ok(210),
        21400 => Ok(1_400),
        34017 => Ok(500),
        35562 | 50166 => Ok(1_700),
        _ => Err(format!("N07c missing exact weight for item {id}").into()),
    }
}

fn n07c_definition_weight(key: &str) -> TestResult<i64> {
    n07c_item_weight(
        key.strip_prefix("oteryn:item.tibia.i")
            .ok_or_else(|| format!("N07c unexpected carried definition {key}"))?
            .parse()?,
    )
}

// Domain 9 publishes definition references, not durable instance UUIDs. Compare
// exact UUID custody across relog and separately compare every visible slot to it.
type CustodyItem = (i16, String, String, String, String, i64);

async fn read_custody(
    database: &mut sqlx::PgConnection,
    character: &[u8],
) -> TestResult<Vec<CustodyItem>> {
    Ok(sqlx::query_as(
        "WITH bag AS (
             SELECT item_instance_id, world_id FROM game_item_container_slots
             WHERE character_id=encode($1,'hex')::uuid
         ), custody AS (
             SELECT 9::smallint AS slot, 0::numeric AS ordinal, item_instance_id, world_id FROM bag
             UNION ALL
             SELECT slot, 0::numeric, item_instance_id, world_id
               FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT 0::smallint, e.placement_ordinal, e.item_instance_id, e.world_id
               FROM game_item_container_entries e JOIN bag b
                 ON b.item_instance_id=e.parent_item_instance_id AND b.world_id=e.world_id
         )
         SELECT c.slot, c.ordinal::text, i.item_instance_id::text, i.definition_production_key,
                i.definition_revision_ref, i.quantity::bigint
           FROM custody c JOIN game_item_instances i USING (item_instance_id, world_id)
          WHERE i.lifecycle=1
          ORDER BY c.slot, c.ordinal DESC, i.item_instance_id",
    )
    .bind(character)
    .fetch_all(database)
    .await?)
}

fn assert_custody(
    custody: &[CustodyItem],
    inventory: &CharacterInventory,
    index: &oteryn_gameplay_content::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    use oteryn_protocol_oteryn::item_view::durable_slot;

    let mut visible = Vec::new();
    for item in &inventory.entries {
        visible.push((0, item.item_definition_ref, i64::from(item.count.get())));
    }
    if let Some(item) = inventory.main_backpack {
        visible.push((9, item.item_definition_ref, i64::from(item.count.get())));
    }
    for entry in &inventory.equipment {
        let slot = durable_slot(entry.slot).ok_or("N07c unknown equipment slot")?;
        visible.push((
            i16::from(slot),
            entry.item.item_definition_ref,
            i64::from(entry.item.count.get()),
        ));
    }
    visible.sort_by_key(|entry| entry.0);
    let stored = custody
        .iter()
        .map(|(slot, _, id, key, revision, count)| {
            let reference = index
                .definition_ref("Item", key, revision)
                .ok_or_else(|| format!("N07c unknown committed item {id} {key} {revision}"))?;
            Ok((*slot, reference, *count))
        })
        .collect::<TestResult<Vec<_>>>()?;
    if visible != stored {
        return Err(format!(
            "N07c inventory custody mismatch: wire={visible:?} PostgreSQL={custody:?}"
        )
        .into());
    }
    Ok(())
}

struct RatCapacity {
    maximum: u32,
    initial_weight: i64,
}

impl RatCapacity {
    async fn read(database: &mut sqlx::PgConnection, character: &[u8]) -> TestResult<Self> {
        let maximum = n07c_committed_maximum_capacity(database, character).await?;
        let items: Vec<(String, i64)> = sqlx::query_as(
            "WITH RECURSIVE carried(item_instance_id) AS (
                 (SELECT item_instance_id FROM game_item_container_slots
                   WHERE character_id=encode($1,'hex')::uuid
                  UNION
                  SELECT item_instance_id FROM game_character_equipment_slots
                   WHERE character_id=encode($1,'hex')::uuid)
                 UNION
                 SELECT e.item_instance_id FROM carried
                   JOIN (SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries
                         UNION ALL
                         SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries) e
                     ON e.parent_item_instance_id=carried.item_instance_id
             ), pouch_contents AS (
                 SELECT n.item_instance_id FROM game_item_character_inbox_locations l
                   JOIN game_item_instances p ON p.item_instance_id=l.item_instance_id
                   JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id
                  WHERE l.character_id=encode($1,'hex')::uuid
                    AND p.definition_production_key='oteryn:item.tibia.i23721'
             )
             SELECT i.definition_production_key, i.quantity::bigint
               FROM (SELECT item_instance_id FROM carried UNION ALL
                     SELECT item_instance_id FROM pouch_contents) custody
               JOIN game_item_instances i USING (item_instance_id)
              WHERE i.lifecycle=1",
        )
        .bind(character)
        .fetch_all(database)
        .await?;
        let mut initial_weight = 0;
        for (key, count) in items {
            initial_weight += n07c_definition_weight(&key)? * count;
        }
        Ok(Self {
            maximum,
            initial_weight,
        })
    }

    fn check(&self, client: &mut DevClientSession, pickup: Option<(u64, u64, u64)>) -> TestResult {
        use harness_support::{CapacityAssertions, CapacityChange};
        use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;

        let carried = u64::try_from(self.initial_weight)?;
        let baseline = InventoryCapacity::from_carried(u64::from(self.maximum), carried)
            .ok_or("N07c capacity baseline out of range")?;
        let mut assertions =
            CapacityAssertions::new(client.selected_capabilities(), baseline, carried, 1)?;
        let mut change = pickup
            .map(|(command, sequence, gold)| {
                let weight = i64::try_from(gold)? * n07c_item_weight(3031)?;
                CapacityChange::from_accepted_result(
                    CommandStatus::Accepted,
                    command,
                    sequence,
                    weight,
                )
            })
            .transpose()?;
        let frames = client.session_mut().capacity_frames();
        if frames.len() != 1 + usize::from(pickup.is_some()) {
            return Err(format!("N07c unexpected capacity frames: {frames:?}").into());
        }
        for frame in frames {
            assertions.observe_capacity(frame.value, frame.server_sequence, &mut change)?;
        }
        if change.is_some() {
            return Err("N07c pickup capacity change was never published".into());
        }
        Ok(())
    }
}

async fn await_capacity(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while client.session_mut().capacity_frames().is_empty() {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("N07c initial capacity frame missing".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(100)))
            .await?;
    }
    Ok(())
}

fn without_defence(
    before: &CharacterInventory,
    worn: &oteryn_protocol_oteryn::item_view::EquippedItem,
) -> CharacterInventory {
    let mut next = before.clone();
    next.equipment.retain(|entry| entry.slot != worn.slot);
    next.entries.push(worn.item);
    next.entries.sort_by_key(|entry| entry.handle);
    next
}

async fn stow_defence(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::{ItemMoveDestination, ItemMoveIntent};
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};
    let initial = client
        .inventory()
        .ok_or("N07c initial equipment missing")?
        .clone();
    for worn in initial.equipment.iter().filter(|entry| {
        matches!(
            entry.slot,
            EquipmentSlot::Head | EquipmentSlot::Armor | EquipmentSlot::Legs | EquipmentSlot::Feet
        ) || entry.item.appearance_id == 3412
    }) {
        let before = client.inventory().ok_or("N07c current equipment missing")?;
        let expected = without_defence(before, worn);
        let result = client
            .move_item(&ItemMoveIntent {
                source: worn.item.handle,
                destination: ItemMoveDestination::MainBackpack,
            })
            .await?;
        if result.status != CommandStatus::Accepted || result.outcome != ItemMoveOutcome::Moved {
            return Err(format!("N07c defensive gear stow refused: {result:?}").into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let mut observed = None;
            for event in client.take_events() {
                match event {
                    SessionEvent::Inventory(delta) => {
                        let mut inventory = delta.value;
                        inventory.entries.sort_by_key(|entry| entry.handle);
                        if observed.is_some()
                            || delta.server_sequence <= result.result_server_sequence
                            || inventory != expected
                        {
                            return Err("N07c defensive gear stow changed unrelated custody".into());
                        }
                        observed = Some(delta.server_sequence);
                    }
                    SessionEvent::ContainerViews(delta) if !delta.value.views.is_empty() => {
                        return Err("N07c defensive gear stow changed nested custody".into());
                    }
                    SessionEvent::OpenContainer(_)
                    | SessionEvent::AnalyserFacts(_)
                    | SessionEvent::AnalyserAttributedFacts(_) => {
                        return Err("N07c unexpected event through defensive gear stow".into());
                    }
                    _ => {}
                }
            }
            if let Some(sequence) = observed {
                evidence(&format!(
                    "N07C_STOW_DEFENCE command_id={} result_sequence={} inventory_sequence={sequence} slot={:?} handle={}",
                    result.command_id, result.result_server_sequence, worn.slot, worn.item.handle
                ));
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("N07c defensive gear stow lacks its inventory delta".into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    }
    Ok(())
}

#[test]
fn defence_stow_preserves_item_identity_and_unrelated_custody() {
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, EquippedItem, ItemEntry};
    let item = ItemEntry {
        appearance_id: 3357,
        handle: 3.try_into().unwrap(),
        item_definition_ref: 4.try_into().unwrap(),
        count: 1.try_into().unwrap(),
        sub_type: 0,
    };
    let armour = EquippedItem {
        slot: EquipmentSlot::Armor,
        item,
    };
    let sword = EquippedItem {
        slot: EquipmentSlot::LeftHand,
        item: ItemEntry {
            handle: 5.try_into().unwrap(),
            appearance_id: 3272,
            ..item
        },
    };
    let before = CharacterInventory {
        equipment: vec![armour.clone(), sword.clone()],
        ..Default::default()
    };
    let after = without_defence(&before, &armour);
    assert_eq!(after.equipment, [sword]);
    assert_eq!(after.entries, [item]);
    assert_eq!(before.equipment.len(), 2);
}

async fn enable_chase(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode};

    let mut modes = client
        .session_mut()
        .combat_state()
        .ok_or("Rat fight modes missing")?
        .modes;
    modes.chase = ChaseMode::Chase;
    modes.fight_mode = oteryn_protocol_oteryn::attack::FightMode::Offensive;
    let reply = client.session_mut().set_fight_modes(&modes).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("Rat chase mode refused: {reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.modes != modes)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("Rat chase confirmation missing".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok(())
}

async fn connect_replay_world(clients: &SeamClients<'_>, tag: u8) -> TestResult<DevClientSession> {
    // Exclude unrelated features that initiate queries or activity transitions
    // in the shipped play loop. Retain the ordinary world admission offer for
    // combat, inventory, movement and presentation.
    let capabilities: Vec<_> = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES
        .iter()
        .copied()
        .filter(|cap| !matches!(cap, 99 | 182 | 382 | 450 | 451 | 474 | 500))
        .collect();
    connect_character_with_capabilities(clients, tag, 1, &capabilities).await
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let generation = load_world_generation(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let world = &generation.bundle;
    let mut database = <sqlx::PgConnection as sqlx::Connection>::connect(clients.url).await?;
    let mut client = connect_replay_world(clients, 0x35).await?;
    let capacity = RatCapacity::read(&mut database, &clients.characters[1]).await?;
    await_capacity(&mut client).await?;
    capacity.check(&mut client, None)?;
    if !client.selected_capabilities().contains(&10) {
        return Err("analyser capability 10 not selected".into());
    }
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_WORLD_MAP_VIEW_V1)
    {
        return Err("Rat corpse proof requires the native map capability".into());
    }
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1)
    {
        return Err("Rat corpse proof requires the native container tree capability".into());
    }
    stow_defence(&mut client).await?;
    enable_chase(&mut client).await?;
    let mut aggressors = Vec::new();
    let approach_start = client.last_server_sequence();
    move_to_encounter_tile(&mut client, world, &metadata.spawns, &mut aggressors).await?;
    let approach = client.world_spatial().actor_position;
    let approach_frame = client
        .session_mut()
        .raw_world_entity_deltas()
        .iter()
        .rev()
        .find(|frame| frame.server_sequence > approach_start)
        .cloned()
        .ok_or("N07c approach has no live entity frame")?;
    let approach_capabilities = client
        .selected_capabilities()
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    verdict::Harness::global().progress("rat-attack");
    let attribution_selected = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1);
    let before_xp = experience(&mut client).await?;
    let exact = place_rat(&mut client).await?;
    for event in client.take_events() {
        if matches!(
            event,
            SessionEvent::AnalyserFacts(_) | SessionEvent::AnalyserAttributedFacts(_)
        ) {
            return Err("unexpected analyser event before the Rat attack".into());
        }
        track_aggressors(&event, &mut aggressors)?;
    }
    let combat_session = client.join_snapshot().game_session_id;
    let sequence_before = client.last_server_sequence();
    let inventory_before = client
        .inventory()
        .cloned()
        .ok_or("Rat fight inventory missing")?;
    let (facts, events, corpse, corpse_position) = fight(
        &mut client,
        attribution_selected,
        exact,
        &mut aggressors,
        &inventory_before,
    )
    .await?;
    let sequence_after = client.last_server_sequence();
    if sequence_after <= sequence_before {
        return Err("Rat combat did not advance the admitting session's sequence".into());
    }
    let kills = facts
        .iter()
        .filter(|fact| matches!(fact, AnalyserFact::Kill { race: Some(race) } if race.get() == 615))
        .count();
    let (mut xp_grants, mut loot_grants) = (0, 0);
    let (mut raw, mut gained, mut gold, mut items, mut damage) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for fact in &facts {
        match fact {
            AnalyserFact::Impact(AnalyserImpact::Damage { value, .. }) => {
                damage += u64::from(value.get());
            }
            AnalyserFact::Experience { raw: r, gained: g } => {
                xp_grants += 1;
                raw += r;
                gained += g;
            }
            AnalyserFact::KillLoot {
                corpse_items,
                gold: g,
                ..
            } => {
                loot_grants += 1;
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
        || xp_grants != 1
        || loot_grants != usize::from(items > 0)
        || damage != 20
        || raw != 5
        || gained != 10
        || gold == 0
        || items == 0
        || facts
            .iter()
            .filter(|fact| matches!(fact, AnalyserFact::KillLoot { .. }))
            .count()
            != 1
        || facts.iter().any(|fact| {
            matches!(fact, AnalyserFact::Dropped(_))
                || matches!(fact, AnalyserFact::Kill { race } | AnalyserFact::KillLoot { race, .. }
                    if race.is_none_or(|race| race.get() != 615))
        })
    {
        return Err(format!(
            "incomplete Rat analyser settlement kills={kills} damage={damage} raw_xp={raw} gained_xp={gained} gold={gold}"
        ).into());
    }
    let expected_xp = before_xp.checked_add(10).ok_or("Rat experience overflow")?;
    let after_xp = experience(&mut client).await?;
    if after_xp != expected_xp {
        return Err(format!(
            "Rat experience before={before_xp} expected={expected_xp} actual={after_xp}"
        )
        .into());
    }
    drain_rat_tail(&mut client, &mut aggressors, &inventory_before, &corpse)?;
    let expected_carried_gold = carried_gold(&inventory_before)
        .checked_add(gold)
        .ok_or("Rat carried gold overflow")?;
    let (inventory_before, corpse, pickup_command, pickup_sequence) =
        collect_corpse_gold(&mut client, &inventory_before, &corpse, &mut aggressors).await?;
    if carried_gold(&inventory_before) != expected_carried_gold {
        return Err("Rat committed backpack gold differs from the corpse mint".into());
    }
    drain_rat_tail(&mut client, &mut aggressors, &inventory_before, &corpse)?;
    verify_no_aggressor(&client, &aggressors)?;
    let saved_position = client.world_spatial().actor_position;
    let combat_expiry = tokio::time::Instant::now() + Duration::from_secs(60);
    verdict::Harness::global().bounded_wait(combat_expiry, "pve-logout-lock");
    tokio::time::timeout_at(combat_expiry, async {
        loop {
            verify_no_aggressor(&client, &aggressors)?;
            if client.world_spatial().actor_position != saved_position {
                return Err("Rat logout checkpoint moved after settlement".into());
            }
            if client
                .session_mut()
                .combat_state()
                .is_some_and(|state| !state.in_fight)
            {
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            client.service_liveness(Duration::from_millis(200)).await?;
            drain_rat_tail(&mut client, &mut aggressors, &inventory_before, &corpse)?;
        }
    })
    .await
    .map_err(|_| "Rat combat did not release the observed PvE logout lock")??;
    verify_no_aggressor(&client, &aggressors)?;
    let custody = read_custody(&mut database, &clients.characters[1]).await?;
    assert_custody(&custody, &inventory_before, &generation.item_index)?;
    // The native analyser opens with a catalogue lookup for the observed loot.
    use oteryn_protocol_oteryn::analyser_catalogue as catalogue;
    let item_ids: Vec<_> = facts
        .iter()
        .filter_map(|fact| match fact {
            AnalyserFact::KillLoot { corpse_items, .. } => Some(corpse_items),
            _ => None,
        })
        .flatten()
        .map(|item| item.item_type.get())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let reply = client
        .session_mut()
        .gated_command(
            10,
            catalogue::COMMAND_TYPE_ANALYSER_ITEM_QUERY,
            &catalogue::encode_request(&item_ids)?,
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || catalogue::decode_reply(&reply.payload)?
            .into_iter()
            .map(|row| row.item_type)
            .collect::<Vec<_>>()
            != item_ids
    {
        return Err("Rat analyser catalogue did not resolve the captured loot identities".into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    capacity.check(&mut client, Some((pickup_command, pickup_sequence, gold)))?;
    drain_rat_tail(&mut client, &mut aggressors, &inventory_before, &corpse)?;
    if client.inventory() != Some(&inventory_before) {
        return Err("Rat observation changed the player's carried inventory".into());
    }
    drop(client);

    let mut fresh = connect_replay_world(clients, 0x36).await?;
    let recovery_session = uuid_text(fresh.join_snapshot().game_session_id.as_bytes());
    let recovery = fresh
        .session_mut()
        .admission_snapshot(oteryn_protocol_oteryn::actor_spell::STATE_DOMAIN_ACTOR_VITALS)
        .ok_or("N07c recovered admission lacks a live vitals snapshot")?
        .clone();
    let recovered_health = fresh
        .session_mut()
        .actor_vitals()
        .ok_or("N07c recovered vitals are missing")?
        .health;
    let relog_capacity = RatCapacity::read(&mut database, &clients.characters[1]).await?;
    await_capacity(&mut fresh).await?;
    relog_capacity.check(&mut fresh, None)?;
    let durable_xp = experience(&mut fresh).await?;
    let relog_custody = read_custody(&mut database, &clients.characters[1]).await?;
    if relog_custody != custody {
        return Err(format!("N07c PostgreSQL custody changed across relog: before={custody:?} after={relog_custody:?}").into());
    }
    assert_custody(
        &relog_custody,
        fresh.inventory().ok_or("N07c fresh inventory missing")?,
        &generation.item_index,
    )?;

    if fresh.join_snapshot().game_session_id == combat_session
        || fresh.world_spatial().actor_position != saved_position
        || durable_xp != expected_xp
        || fresh.inventory().map(carried_gold) != Some(expected_carried_gold)
    {
        return Err(format!(
            "Rat relog state mismatch expected_xp={expected_xp} actual_xp={durable_xp}"
        )
        .into());
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    relog_capacity.check(&mut fresh, None)?;
    for event in fresh.take_events() {
        if matches!(
            event,
            SessionEvent::AnalyserFacts(_)
                | SessionEvent::AnalyserAttributedFacts(_)
                | SessionEvent::Inventory(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_)
        ) {
            return Err(format!("N07c unexpected relog/logout event: {event:?}").into());
        }
    }
    drop(fresh);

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
        "capture_kind=raw-analyser-v1\nsession={session_hex}\nsequence_before={sequence_before}\nsequence_after={sequence_after}\nattribution_selected={attribution_selected}\ncoverage=totals-and-raw-payloads;flash-not-exercised\nevent_count={}\nkills={kills}\nraw_xp={raw}\ngained_xp={gained}\ngold={gold}\nloot_items={items}\nfacts={}\n",
        events.len(),
        lines.join("|")
    );
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
    expected.push_str(&format!(
        "approach_sequence={}\napproach_position={},{},{}\napproach_capabilities={approach_capabilities}\napproach_payload={}\nrecovery_session={recovery_session}\nrecovery_health={recovered_health}\nrecovery_payload={}\n",
        approach_frame.server_sequence, approach.x, approach.y, approach.floor,
        hex(&approach_frame.payload), hex(&recovery.payload),
    ));
    expected.push_str(&format!(
        "corpse_position={},{},{}\n",
        corpse_position.x, corpse_position.y, corpse_position.floor
    ));
    for (index, event) in events.iter().enumerate() {
        expected.push_str(&format!("event_{index}={event}\n"));
    }
    Ok(expected)
}

async fn record_journey(clients: &SeamClients<'_>) -> TestResult<String> {
    use sha2::{Digest, Sha256};
    let (result, transcript) =
        oteryn_dev_client::native_session::test_support::capture(journey(clients)).await;
    let mut expected = result?;
    let transcript = transcript
        .filter(|bytes| !bytes.is_empty())
        .ok_or("N07c wire capture missing or exceeded its bound")?;
    let digest: String = Sha256::digest(&transcript)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    expected.push_str(&format!("wire_sha256={digest}\n"));
    expected.push_str(&format!(
        "character={}\n",
        clients.characters[1]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    ));
    capture("n07c-wire.bin", &transcript)?;
    capture("n07c-expected.txt", expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(
        Duration::from_secs(900),
        verdict::observe(record_journey(clients)),
    )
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
