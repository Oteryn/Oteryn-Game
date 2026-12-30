//! Projects the shared World owner through the existing home-spawn owner.
use super::*;
use crate::durability::DurabilityError;
use crate::foundation::{
    CharacterId, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use oteryn_gameplay_durability::durability::world_event::changes::counters::{
    self, SpectatorQualification, WorldChangeInputs, ordered_use::Projection,
};
use oteryn_gameplay_durability::durability::world_event::creature_cycle::RECHECK;
use oteryn_gameplay_entities::carrier::WorldSpawnProjection;
use oteryn_gameplay_world_change::counter::ordered_use::{State, mummy};
use oteryn_gameplay_world_change::counter::{PERSONAL_PHASE_GATES, PersonalPhaseGate};
use oteryn_gameplay_world_change::daily::DailyWorldChanges;

mod escort;
mod phase_notices;
use crate::gameplay_transport::ChannelMessages;

pub(in crate::node) fn project(
    runtime: &mut ChannelRuntimeV1,
    day: &DailyWorldChanges,
    ordered: State,
) -> Result<(), crate::foundation::CarrierError> {
    runtime.install_world_event_leech(day.lightbearer_reward_until_ms)?;
    use oteryn_gameplay_dispatch::gameplay_transport::world_change_reward::RewardSpawns;
    let rewards = RewardSpawns::new(runtime, ordered, day)?;
    if !day.world_counters {
        runtime.project_world_spawn_cohorts(|base, at, _| rewards.point(base, at))?;
        return Ok(());
    }
    let bindings = counters::bindings()
        .map_err(|_| crate::foundation::CarrierError::InvalidSpawnDefinition)?;
    let mut profiles = std::collections::BTreeMap::new();
    for rule in bindings.spawn_rules.iter().filter(|rule| {
        day.counter_enabled(rule.kind)
            && oteryn_gameplay_world_change::owner::counter_admitted(rule.kind)
    }) {
        for key in rule.stages.iter().flatten() {
            let policy = runtime.companion_policy(key)?;
            profiles.insert(
                key.as_str(),
                (policy.maximum_health, policy.blocked_by_nearby_players),
            );
        }
    }
    use oteryn_gameplay_world::terrain_tools;
    use oteryn_gameplay_world_change::{counter::CounterKind, phase};
    let thornfire = CounterKind::Thornfire.index();
    let voice = CounterKind::TheirMastersVoice.index();
    let draw = |ordinal: u8| {
        let mut hash = Sha256::new();
        hash.update(b"oteryn.world_change.voice.wave.v1\0");
        hash.update(runtime.binding().runtime_scope().world_id().as_bytes());
        hash.update(day.counter_generations[voice].to_be_bytes());
        hash.update([ordinal]);
        let bytes: [u8; 32] = hash.finalize().into();
        u64::from_be_bytes(bytes[..8].try_into().unwrap_or([0; 8]))
    };
    let servants = terrain_tools::voice_servants(draw);
    let mage = terrain_tools::voice_mage(draw(255));
    for key in RAID_PROJECTION.voice {
        if oteryn_gameplay_world_change::owner::counter_admitted(CounterKind::TheirMastersVoice) {
            let policy = runtime.companion_policy(key)?;
            profiles.insert(
                key,
                (policy.maximum_health, policy.blocked_by_nearby_players),
            );
        }
    }
    let mummy = mummy::bindings().ok_or(crate::foundation::CarrierError::InvalidSpawnDefinition)?;
    let mummy_generation = day
        .reset_epoch
        .checked_add(1)
        .ok_or(crate::foundation::CarrierError::InvalidSpawnDefinition)?;
    for (home, key) in mummy.homes() {
        if mummy
            .death(home, key)
            .is_some_and(|member| mummy::active_spawn(ordered, member))
            && !profiles.contains_key(key)
        {
            let policy = runtime.companion_policy(key)?;
            profiles.insert(key, (policy.maximum_health, false));
        }
    }
    runtime.project_world_spawn_cohorts(|base, at, cohort| {
        if let Some(reward) = rewards.point(base, at) {
            return Some(reward);
        }
        if cohort.is_some_and(|(key, _)| key == mummy::KEY) {
            let member = mummy.death((at.x, at.y, at.floor), base)?;
            let creature = profiles
                .get(base)
                .filter(|_| mummy::active_spawn(ordered, member))
                .map(|&(health, blocked)| (base.to_owned(), health, blocked));
            return Some(WorldSpawnProjection {
                change_key: mummy::KEY.to_owned(),
                generation: mummy_generation,
                creature,
            });
        }

        if let Some((key, _)) = cohort.filter(|(key, _)| key.starts_with("their_masters_voice.")) {
            let home = (at.x, at.y, at.floor);
            let target = if key == "their_masters_voice.mage" {
                (day.their_masters_voice
                    && day.counter_stages[voice] == RAID_PROJECTION.mage_stage
                    && home == mage.1)
                    .then_some(mage.0)
            } else {
                terrain_tools::voice_servant_ordinal(home).and_then(|ordinal| {
                    (day.their_masters_voice
                        && day.counter_stages[voice] == RAID_PROJECTION.servant_stage
                        && day.counter_progress[voice][2] & (1 << ordinal) == 0)
                        .then_some(servants[usize::from(ordinal)].0)
                })
            };
            return Some(WorldSpawnProjection {
                change_key: if key == "their_masters_voice.mage" {
                    key.to_owned()
                } else {
                    format!(
                        "their_masters_voice.wave.{}",
                        day.counter_progress[voice][1]
                    )
                },
                generation: day.counter_generations[voice],
                creature: target.and_then(|key| {
                    profiles
                        .get(key)
                        .map(|&(health, blocked)| (key.to_owned(), health, blocked))
                }),
            });
        }

        if base == phase::OVERSEER
            && let Some((key, _)) = cohort
            && let Some(bit) = phase::home_credit(key, base).and_then(phase::home_bit)
            && day.counter_progress[thornfire][0] & bit != 0
        {
            return Some(WorldSpawnProjection {
                change_key: key.to_owned(),
                generation: day.counter_generations[thornfire],
                creature: None,
            });
        }

        let rule = bindings.spawn_rule(base, (at.x, at.y, at.floor))?;
        if !day.counter_enabled(rule.kind)
            || !oteryn_gameplay_world_change::owner::counter_admitted(rule.kind)
        {
            return None;
        }
        let target = rule
            .stages
            .get(usize::from(day.counter_stages[rule.kind.index()]))?
            .as_deref();
        let creature = target.and_then(|key| {
            profiles
                .get(key)
                .map(|&(health, blocked)| (key.to_owned(), health, blocked))
        });
        Some(WorldSpawnProjection {
            change_key: rule.kind.key().to_owned(),
            generation: day.counter_generations[rule.kind.index()],
            creature,
        })
    })?;
    runtime.install_world_change_cycles(
        day.reset_epoch,
        day.counter_cycles()
            .map(|(key, generation)| (key.to_owned(), generation))
            .collect(),
    )?;
    Ok(())
}

struct Spectator {
    actor: ExactActorRef,
    position: MovementPositionSnapshot,
    session: GameSessionId,
    character: CharacterId,
}

fn spectators(
    runtime: &ChannelRuntimeV1,
    gate: PersonalPhaseGate,
) -> Result<Vec<Spectator>, DurabilityError> {
    let unavailable = |_| DurabilityError::Unavailable;
    let mut spectators = Vec::new();
    for (actor, position, session) in runtime.positioned_melee_census().map_err(unavailable)? {
        let at = position.position();
        if let Some(session) = session
            && gate.contains((at.x, at.y, at.floor))
        {
            let (current, lease) = runtime.present_player_lease(actor).map_err(unavailable)?;
            if current != session {
                return Err(DurabilityError::Unavailable);
            }
            spectators.push(Spectator {
                actor,
                position,
                session,
                character: lease.character_id(),
            });
        }
    }
    Ok(spectators)
}

fn eject(
    messages: &ChannelMessages,
    runtime: &mut ChannelRuntimeV1,
    gate: PersonalPhaseGate,
    qualified: &SpectatorQualification,
    cells: &crate::content::NativeEntryMovementCells,
    map: &crate::map::boot::BundleMap,
) -> Result<(), DurabilityError> {
    let closed = crate::map::floor::BundleDoors(map.facts.doors());
    let (x, y, floor) = gate.exit;
    let exit = MovementLocalPosition { x, y, floor };
    let mut moves = Vec::new();
    let mut refused = Vec::new();
    // Read current positions and sessions after the database read. A new arrival
    // whose credit was not observed retries before the gated spawn can publish.
    for spectator in spectators(runtime, gate)? {
        match qualified.get(&(gate.kind, *spectator.character.as_bytes())) {
            Some(true) => continue,
            Some(false) => refused.push(spectator.session),
            None => return Err(DurabilityError::Unavailable),
        }
        moves.push(
            crate::map::floor::prepare_quest_encounter_ejection(
                runtime,
                cells,
                spectator.actor,
                spectator.session,
                spectator.position,
                exit,
                &closed,
            )
            .map_err(|_| DurabilityError::Unavailable)?,
        );
    }
    if !moves.is_empty() {
        runtime
            .commit_quest_relocation(moves, || true)
            .map_err(|_| DurabilityError::Unavailable)?;
        phase_notices::refuse(messages, gate, refused);
    }
    Ok(())
}

/// The last projection of this Channel and the rows it was made from.
#[derive(Default)]
pub(super) struct Shown {
    inputs: Option<WorldChangeInputs>,
    last_day: Option<DailyWorldChanges>,
    /// When it was projected, and what. `None` while the World has no counters.
    projected: Option<(std::time::Instant, Option<(DailyWorldChanges, Projection)>)>,
}

/// One tick. Rows that did not change are shown again from memory; every other case, a
/// spectator in an open gate and every tenth second take the pass.
pub(super) async fn observe(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
    shown: &mut Shown,
    messages: &ChannelMessages,
) -> Result<(), DurabilityError> {
    if !super::watch::reads_first() {
        let projection = project_from_database(scheduler, generation, messages).await?;
        shown.notice(messages, projection.as_ref());
        return Ok(());
    }
    let scope = crate::foundation::RuntimeScopeRefV1::channel(scheduler.world, scheduler.channel);
    // Read before the pass, so a write between the two reads as a change on the next tick.
    // A failed read proves nothing and takes the pass.
    let inputs = scheduler
        .root
        .observe_world_change_inputs(
            scheduler.character,
            scheduler.node,
            scope,
            generation,
            scheduler.reset_epoch,
        )
        .await
        .ok();
    if inputs.is_some()
        && inputs == shown.inputs
        && let Some((at, projection)) = &shown.projected
        && at.elapsed() < RECHECK
        && show_again(scheduler, generation, *at, projection.as_ref())?
    {
        return Ok(());
    }
    shown.projected = None;
    let started = std::time::Instant::now();
    let projection = project_from_database(scheduler, generation, messages).await?;
    shown.notice(messages, projection.as_ref());
    shown.inputs = inputs;
    shown.projected = Some((started, projection));
    Ok(())
}

/// Show the held projection again. False when an open gate has a spectator, whose
/// qualification only the database knows. A busy Channel is no fault: the projection is held
/// and shown on a later tick.
fn show_again(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
    at: std::time::Instant,
    projection: Option<&(DailyWorldChanges, Projection)>,
) -> Result<bool, DurabilityError> {
    let Some((day, ordered_use)) = projection else {
        return Ok(true);
    };
    let Ok(mut runtime) = scheduler.runtime.try_lock() else {
        return Ok(true);
    };
    if runtime.binding().scope_generation() != generation || runtime.owner_fence().is_err() {
        return Err(DurabilityError::Unavailable);
    }
    if scheduler.map.is_some() {
        for gate in PERSONAL_PHASE_GATES {
            if open(day, gate) && !spectators(&runtime, gate)?.is_empty() {
                return Ok(false);
            }
        }
    }
    // The objects of the ordered use return by the clock.
    let passed = u64::try_from(at.elapsed().as_millis()).unwrap_or(0);
    let ordered_use = Projection {
        now_ms: ordered_use.now_ms.saturating_add(passed),
        ..*ordered_use
    };
    show(
        &mut runtime,
        scheduler.map,
        scheduler.npc_talk,
        scheduler.movement_cells,
        day,
        ordered_use,
    )?;
    Ok(true)
}

fn open(day: &DailyWorldChanges, gate: PersonalPhaseGate) -> bool {
    day.world_counters
        && day.counter_stages[gate.kind.index()] == gate.stage
        && oteryn_gameplay_world_change::owner::counter_admitted(gate.kind)
}

/// What one projection puts into the Channel and its map, without the ejections.
fn show(
    runtime: &mut ChannelRuntimeV1,
    map: Option<&crate::map::boot::BundleMap>,
    npc_talk: Option<&crate::gameplay_transport::NpcTalkBook>,
    cells: &crate::content::NativeEntryMovementCells,
    day: &DailyWorldChanges,
    ordered_use: Projection,
) -> Result<(), DurabilityError> {
    if let Some(map) = map
        && !map.facts.project_mummy_objects(
            map.overlay.base(),
            ordered_use.state,
            ordered_use.now_ms,
        )
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    project(runtime, day, ordered_use.state).map_err(|_| DurabilityError::Unavailable)?;
    if let Some(map) = map {
        project_map(map, day)?;
        if let Some(book) = npc_talk {
            escort::project(
                runtime,
                day,
                |key| book.display_name(key).is_some(),
                |position| {
                    cells.index().lookup(
                        cells.scope(),
                        crate::content::LogicalCell {
                            x: position.x,
                            y: position.y,
                            z: i32::from(position.floor),
                        },
                    ) == Ok(crate::content::CollisionClass::Walkable)
                },
            )
            .map_err(|_| DurabilityError::Unavailable)?;
        }
    }
    Ok(())
}

/// The pass. Returns what it projected, or `None` when the World has no counters.
async fn project_from_database(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
    messages: &ChannelMessages,
) -> Result<Option<(DailyWorldChanges, Projection)>, DurabilityError> {
    let scope = crate::foundation::RuntimeScopeRefV1::channel(scheduler.world, scheduler.channel);
    // Database fences surround the projection. No DB await holds the runtime mutex.
    let mut context = (
        scheduler.runtime,
        scheduler.map,
        generation,
        scheduler.npc_talk,
        scheduler.movement_cells,
        None,
        messages,
    );
    let projected = scheduler
        .root
        .project_world_change_counters(
            scheduler.character,
            scheduler.node,
            scope,
            generation,
            scheduler.reset_epoch,
            &mut context,
            |context, gate| {
                if !oteryn_gameplay_world_change::owner::counter_admitted(gate.kind)
                    || context.1.is_none()
                {
                    return Ok(Vec::new());
                }
                let runtime = context
                    .0
                    .try_lock()
                    .map_err(|_| DurabilityError::Unavailable)?;
                if runtime.binding().scope_generation() != context.2 {
                    return Err(DurabilityError::Unavailable);
                }
                Ok(spectators(&runtime, gate)?
                    .into_iter()
                    .map(|player| player.character)
                    .collect())
            },
            |context, day, qualified, ordered_use| {
                let mut runtime = context
                    .0
                    .try_lock()
                    .map_err(|_| DurabilityError::Unavailable)?;
                if runtime.binding().scope_generation() != context.2
                    || runtime.owner_fence().is_err()
                {
                    return Err(DurabilityError::Unavailable);
                }
                if let Some(map) = context.1 {
                    for gate in PERSONAL_PHASE_GATES {
                        if open(day, gate) {
                            eject(context.6, &mut runtime, gate, qualified, context.4, map)?;
                        }
                    }
                }
                show(
                    &mut runtime,
                    context.1,
                    context.3,
                    context.4,
                    day,
                    ordered_use,
                )?;
                context.5 = Some((*day, ordered_use));
                Ok(())
            },
        )
        .await?;
    // A pass whose COMMIT failed returned above: nothing of it is held.
    Ok(context.5.filter(|_| projected))
}

pub(in crate::node) fn project_map_parts(
    facts: &crate::map::facts::BundleFacts,
    base: &crate::map::WorldBase,
    day: &DailyWorldChanges,
) -> Result<(), crate::durability::DurabilityError> {
    use crate::map::view::MapFacts;
    use oteryn_gameplay_quests::quest::{
        deepling_boss_access, fire_feathered_native as serpent, lightbearer,
        shared_world_progress as shared,
    };
    use oteryn_gameplay_world_change::{counter::CounterKind as K, owner::counter_admitted};
    let refused = || crate::durability::DurabilityError::InvalidStoredState;
    let install = |position: oteryn_gameplay_quests::quest::world_callbacks::Position,
                   appearance: u16,
                   active: bool| {
        let pos = crate::map::overlay::TilePos {
            x: position.x,
            y: position.y,
            floor: position.floor,
        };
        if base.tile(pos.x, pos.y, pos.floor).is_none() {
            return Ok(());
        }
        let z = u8::try_from(-i16::from(pos.floor)).map_err(|_| refused())?;
        let key = oteryn_gameplay_items::event_planting::world_change_item_key(
            appearance, pos.x, pos.y, z,
        )
        .ok_or_else(refused)?;
        if active {
            if !facts.create_world_change_callback_item(pos, appearance) {
                return Err(refused());
            }
        } else if facts.movement_item(key).is_some()
            && !facts.remove_world_change_callback_item(key, facts.object_revision(key))
        {
            return Err(refused());
        }
        Ok(())
    };
    for callback in lightbearer::callbacks().map_err(|_| refused())? {
        let active = match lightbearer::action(&callback.key) {
            Some(lightbearer::Action::Basin(_)) => day.lightbearer_active,
            Some(lightbearer::Action::Visit) => {
                day.lightbearer_active || day.lightbearer_reward_until_ms > 0
            }
            _ => continue,
        };
        install(
            callback.selector.position.ok_or_else(refused)?,
            callback.selector.appearance.ok_or_else(refused)?,
            active,
        )?;
    }
    if !day.world_counters {
        return Ok(());
    }
    // World decisions cover every Channel, including regional bundles. Only
    // project physical sources on tiles this Channel actually loaded; a loaded
    // source still has to satisfy its exact appearance/revision checks.
    let (x, y, floor) = RAID_PROJECTION.tower;
    if counter_admitted(K::MagesTower)
        && base.tile(x, y, floor).is_some()
        && !facts.project_mage_tower_entry(
            base,
            day.counter_stages[K::MagesTower.index()] == RAID_PROJECTION.tower_stage,
        )
    {
        return Err(refused());
    }
    if counter_admitted(K::Nimmersatt) {
        use oteryn_gameplay_quests::quest::nimmersatt;
        let stage = day.counter_stages[K::Nimmersatt.index()];
        for callback in nimmersatt::callbacks().map_err(|_| refused())? {
            let active = match callback.key.as_str() {
                nimmersatt::SNOW | nimmersatt::WALL => stage == RAID_PROJECTION.snow_stage,
                nimmersatt::CLAIM => stage == RAID_PROJECTION.claim_stage,
                _ => continue,
            };
            install(
                callback.selector.position.ok_or_else(refused)?,
                callback.selector.appearance.ok_or_else(refused)?,
                active,
            )?;
        }
    }
    for callback in shared::callbacks() {
        let hive = callback.quest == shared::HIVE_QUEST;
        let kind = if hive { K::HiveBorn } else { K::Deeplings };
        if !counter_admitted(kind) {
            continue;
        }
        let position = callback.selector.position.ok_or_else(refused)?;
        let appearance = callback.selector.appearance.ok_or_else(refused)?;
        let active = if hive {
            true
        } else {
            let binding = shared::binding(&callback.key).ok_or_else(refused)?;
            let bit = shared::BINDINGS
                .iter()
                .filter(|binding| !matches!(binding.action, shared::SharedAction::HiveTask(_)))
                .position(|source| source.key == binding.key)
                .ok_or_else(refused)?;
            let stage = day.counter_stages[kind.index()];
            let eligible = match binding.action {
                shared::SharedAction::HeartDestroyed | shared::SharedAction::SoulNetDestroyed => {
                    stage == RAID_PROJECTION.destruction_stage
                }
                shared::SharedAction::CoralPathCompleted
                | shared::SharedAction::StairPathCompleted => stage == RAID_PROJECTION.path_stage,
                _ => false,
            };
            eligible && day.shared_used_sources_mask & (1 << bit) == 0
        };
        install(position, appearance, active)?;
    }
    if counter_admitted(K::Deeplings) {
        for binding in deepling_boss_access::BINDINGS {
            install(
                binding.position,
                binding.appearance,
                day.counter_stages[K::Deeplings.index()] == RAID_PROJECTION.deepling_boss_stage,
            )?;
        }
    }
    if counter_admitted(K::FireFeathered) {
        for callback in serpent::callbacks() {
            install(
                callback.selector.position.ok_or_else(refused)?,
                callback.selector.appearance.ok_or_else(refused)?,
                day.counter_stages[K::FireFeathered.index()] == RAID_PROJECTION.serpent_stage,
            )?;
        }
    }
    Ok(())
}
fn project_map(
    map: &crate::map::boot::BundleMap,
    day: &DailyWorldChanges,
) -> Result<(), crate::durability::DurabilityError> {
    project_map_parts(&map.facts, map.overlay.base(), day)
}

/// The existing Channel spawn owner projects the same world phase in each Channel.
pub(super) async fn observe_seasonal(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
    previous: &mut Vec<crate::durability::world_event::changes::seasonal::Snapshot>,
) {
    let Ok(snapshots) = scheduler.root.seasonal_bosses(scheduler.world).await else {
        return;
    };
    if snapshots == *previous {
        return;
    }
    let Ok(mut runtime) = scheduler.runtime.try_lock() else {
        return;
    };
    if runtime.binding().scope_generation() != generation || runtime.owner_fence().is_err() {
        return;
    }
    for snapshot in &snapshots {
        let season = snapshot.season;
        let mut projections = Vec::new();
        for site in &season.sites {
            let (creature, key) = if let Some(phase) = snapshot.phase
                && season.phases[phase].bosses.contains(&site.boss)
            {
                let creature = snapshot
                    .available
                    .contains(&site.boss)
                    .then_some(site.boss.as_str());
                (creature, format!("{}@{phase}", season.key))
            } else {
                (Some(site.base.as_str()), season.key.clone())
            };
            let profile = creature.and_then(|key| {
                runtime.companion_policy(key).ok().map(|policy| {
                    (
                        key.to_owned(),
                        policy.maximum_health,
                        policy.blocked_by_nearby_players,
                    )
                })
            });
            if creature.is_some() && profile.is_none() {
                continue;
            }
            projections.push((
                site,
                WorldSpawnProjection {
                    change_key: key,
                    generation: snapshot.year,
                    creature: profile,
                },
            ));
        }
        if let Err(error) = runtime.project_world_spawn_cohorts(|base, cell, existing| {
            let (_, projection) = projections.iter().find(|(site, _)| {
                site.base == base && site.home == [cell.x, cell.y, i32::from(cell.floor)]
            })?;
            let ours = |key: &str| {
                key == season.key
                    || key
                        .split_once('@')
                        .is_some_and(|(prefix, _)| prefix == season.key)
            };
            if existing.is_some_and(|(key, _)| !ours(key))
                || (projection.change_key == season.key && existing.is_none())
            {
                return None;
            }
            Some(projection.clone())
        }) {
            eprintln!("event=seasonal_world_change_projection state=retry error={error}");
            return;
        }
    }
    *previous = snapshots;
}

#[cfg(test)]
mod tests {
    //! A persisted World epoch also projects into Channels serving a regional bundle.
    #[test]
    fn node_boot_world_projection_replays_on_a_regional_bundle()
    -> Result<(), Box<dyn std::error::Error>> {
        let (bytes, pins) = crate::map::boot::tests::bundle();
        let map_revision = crate::map::overlay::map_revision(&crate::map::load(&bytes, &pins)?);
        let world = crate::foundation::WorldId::decode(&[
            1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
        ])?;
        let channel = crate::foundation::ChannelId::decode(&[
            1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2,
        ])?;
        let booted = crate::map::boot::check(
            bytes,
            crate::map::boot::BootPins {
                map_revision,
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 3,
                    y: 0,
                    floor: -7,
                },
            },
        )?
        .boot(world, channel, crate::map::boot::tests::items)?;
        let mut day =
            oteryn_gameplay_world_change::daily::roll_calendar(world.as_bytes(), 0, 6, 13);
        day.world_counters = true;
        for stage in 0..=4 {
            day.counter_stages
                [oteryn_gameplay_world_change::counter::CounterKind::MagesTower.index()] = stage;
            for _ in 0..2 {
                super::project_map_parts(booted.facts(), booted.base(), &day)?;
            }
        }
        Ok(())
    }

    #[test]
    fn node_boot_world_projection_rejects_a_malformed_loaded_mage_entry()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_world_bundle::{bundle, sector};
        let (bytes, mut pins) = crate::map::boot::tests::bundle();
        let mut manifest = bundle::read(&bytes)?.manifest;
        manifest.world = bundle::Extent {
            min_x: 33143,
            max_x: 33144,
            min_y: 31527,
            max_y: 31528,
            floors: vec![-2],
        };
        let bytes = oteryn_world_bundle::writer::write(
            &manifest,
            &[bundle::Sector {
                floor: -2,
                sx: 33143 / 32,
                sy: 31527 / 32,
                tiles: vec![sector::Tile {
                    x: 33143,
                    y: 31527,
                    flags: 0,
                    house: 0,
                    zones: vec![],
                    // A loaded tower tile without its required 10840 entry is corrupt.
                    items: vec![sector::Item {
                        palette: 0,
                        depth: 0,
                        attrs: Default::default(),
                    }],
                }],
            }],
            &Default::default(),
        )?;
        pins.digest = bundle::read(&bytes)?.digest;
        let map_revision = crate::map::overlay::map_revision(&crate::map::load(&bytes, &pins)?);
        let world = crate::foundation::WorldId::decode(&[
            1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
        ])?;
        let channel = crate::foundation::ChannelId::decode(&[
            1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2,
        ])?;
        let booted = crate::map::boot::check(
            bytes,
            crate::map::boot::BootPins {
                map_revision,
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 33143,
                    y: 31527,
                    floor: -2,
                },
            },
        )?
        .boot(world, channel, crate::map::boot::tests::items)?;
        let mut day =
            oteryn_gameplay_world_change::daily::roll_calendar(world.as_bytes(), 0, 6, 13);
        day.world_counters = true;
        assert!(super::project_map_parts(booted.facts(), booted.base(), &day,).is_err());
        Ok(())
    }
}
