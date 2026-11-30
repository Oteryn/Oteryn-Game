//! Projects the shared World owner through the existing home-spawn owner.
use super::*;
use crate::durability::DurabilityError;
use crate::foundation::{
    CharacterId, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use oteryn_gameplay_durability::durability::world_event::changes::counters::{
    self, SpectatorQualification,
};
use oteryn_gameplay_entities::carrier::WorldSpawnProjection;
use oteryn_gameplay_world_change::counter::{PERSONAL_PHASE_GATES, PersonalPhaseGate};
use oteryn_gameplay_world_change::daily::DailyWorldChanges;

mod escort;

pub(in crate::node) fn project(
    runtime: &mut ChannelRuntimeV1,
    day: &DailyWorldChanges,
) -> Result<(), crate::foundation::CarrierError> {
    if !day.world_counters {
        return Ok(());
    }
    let bindings = counters::bindings()
        .map_err(|_| crate::foundation::CarrierError::InvalidSpawnDefinition)?;
    let mut profiles = std::collections::BTreeMap::new();
    for rule in bindings
        .spawn_rules
        .iter()
        .filter(|rule| oteryn_gameplay_world_change::owner::counter_admitted(rule.kind))
    {
        for key in rule.stages.iter().flatten() {
            let policy = runtime.companion_policy(key)?;
            profiles.insert(
                key.as_str(),
                (policy.maximum_health, policy.blocked_by_nearby_players),
            );
        }
    }
    use oteryn_gameplay_world::terrain_tools;
    use oteryn_gameplay_world_change::counter::CounterKind;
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
    for key in [
        "oteryn:creature.diamond_servant",
        "oteryn:creature.golden_servant",
        "oteryn:creature.iron_servant",
        "oteryn:creature.mad_mage",
    ] {
        if oteryn_gameplay_world_change::owner::counter_admitted(CounterKind::TheirMastersVoice) {
            let policy = runtime.companion_policy(key)?;
            profiles.insert(
                key,
                (policy.maximum_health, policy.blocked_by_nearby_players),
            );
        }
    }
    runtime.project_world_spawn_cohorts(|base, at, cohort| {
        if let Some((key, _)) = cohort.filter(|(key, _)| key.starts_with("their_masters_voice.")) {
            let home = (at.x, at.y, at.floor);
            let target = if key == "their_masters_voice.mage" {
                (day.their_masters_voice && day.counter_stages[voice] == 3 && home == mage.1)
                    .then_some(mage.0)
            } else {
                terrain_tools::voice_servant_ordinal(home).and_then(|ordinal| {
                    (day.their_masters_voice
                        && day.counter_stages[voice] == 2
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

        let rule = bindings.spawn_rules.iter().find(|rule| {
            let [x0, x1, y0, y1, z0, z1] = rule.area;
            rule.creature == base
                && (x0..=x1).contains(&at.x)
                && (y0..=y1).contains(&at.y)
                && (z0..=z1).contains(&i32::from(at.floor))
        })?;
        if !oteryn_gameplay_world_change::owner::counter_admitted(rule.kind) {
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
        counters::CounterKind::ALL
            .into_iter()
            .map(|kind| (kind.key().to_owned(), day.counter_generations[kind.index()]))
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
    // Read current positions and sessions after the database read. A new arrival
    // whose credit was not observed retries before the gated spawn can publish.
    for spectator in spectators(runtime, gate)? {
        match qualified.get(&(gate.kind, *spectator.character.as_bytes())) {
            Some(true) => continue,
            Some(false) => {}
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
    }
    Ok(())
}

pub(super) async fn observe(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
) {
    let scope = crate::foundation::RuntimeScopeRefV1::channel(scheduler.world, scheduler.channel);
    // Database fences are acquired before the brief synchronous runtime projection.
    // A busy Channel retries on the next supervision tick; no DB await holds its mutex.
    let mut context = (
        scheduler.runtime,
        scheduler.map,
        generation,
        scheduler.npc_talk,
        scheduler.movement_cells,
    );
