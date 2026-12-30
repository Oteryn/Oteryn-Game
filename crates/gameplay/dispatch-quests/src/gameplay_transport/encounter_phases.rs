//! One phase registry on the existing encounter, native death queue and quest writer.

pub mod grave_danger;
pub(crate) mod health_limits;
pub mod open_rooms;
pub mod sequence;
pub mod stage;
pub mod timed;

use crate::foundation::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::RoomFight;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::crackler_vortex::CracklerRoom;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::grave_danger::Grave;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::opposed_forces::OpposedForces;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::room_deaths::RoomDeaths;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::timed::TimedFight;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::waves::WaveFight;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::{
    ActivePhase, Fight, PHASES, cradle, eject_room, opposed_forces, placement, rebirth, ward_waves,
};
use oteryn_gameplay_encounters::bosses::phase_controller::arbaziloth::ArbazilothEncounter;
use oteryn_gameplay_encounters::bosses::phase_controller::court_warlock::CourtWarlock;
use oteryn_gameplay_encounters::bosses::phase_controller::cults::CultsEncounter;
use oteryn_gameplay_encounters::bosses::phase_controller::interactions::{
    Action, InteractionEncounter, Rules,
};
use oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::KingZelosEncounter;
use oteryn_gameplay_encounters::bosses::phase_controller::secret_library::LibraryEncounter;
use oteryn_gameplay_encounters::bosses::phase_controller::{arbaziloth, cults, king_zelos};
use oteryn_gameplay_quests::quest::podzilla;
use oteryn_gameplay_quests::quest::world_callbacks::{Encounter, EncounterPhase};
use oteryn_gameplay_world::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_world::map::view::MapFacts;

/// So many lost items wait for a database that does not answer; later ones never exist.
pub const MAX_LOST_ITEMS: usize = 256;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zelos {
    #[serde(rename = "exit")]
    pub _exit: serde::de::IgnoredAny,
    #[serde(rename = "resurrection_ms")]
    pub _resurrection_ms: serde::de::IgnoredAny,
    #[serde(rename = "magnor")]
    pub _magnor: serde::de::IgnoredAny,
    #[serde(rename = "nargol")]
    pub _nargol: serde::de::IgnoredAny,
    #[serde(rename = "rewar")]
    pub _rewar: serde::de::IgnoredAny,
    #[serde(rename = "red")]
    pub _red: serde::de::IgnoredAny,
    #[serde(rename = "king")]
    pub _king: serde::de::IgnoredAny,
    #[serde(rename = "shard")]
    pub _shard: serde::de::IgnoredAny,
    #[serde(rename = "mass")]
    pub _mass: serde::de::IgnoredAny,
    #[serde(rename = "blood")]
    pub _blood: serde::de::IgnoredAny,
    #[serde(rename = "fetter")]
    pub _fetter: serde::de::IgnoredAny,
    #[serde(rename = "soldier")]
    pub _soldier: serde::de::IgnoredAny,
    #[serde(rename = "nargol_post")]
    pub _nargol_post: serde::de::IgnoredAny,
    #[serde(rename = "red_post")]
    pub _red_post: serde::de::IgnoredAny,
    #[serde(rename = "rewar_post")]
    pub _rewar_post: serde::de::IgnoredAny,
    #[serde(rename = "king_post")]
    pub _king_post: serde::de::IgnoredAny,
    #[serde(rename = "legacy_exit")]
    pub _legacy_exit: serde::de::IgnoredAny,
    #[serde(rename = "gate")]
    pub _gate: serde::de::IgnoredAny,
    #[serde(rename = "arrival")]
    pub _arrival: serde::de::IgnoredAny,
    #[serde(rename = "attempt_us")]
    pub _attempt_us: serde::de::IgnoredAny,
    #[serde(rename = "ritual_ms")]
    pub _ritual_ms: serde::de::IgnoredAny,
    #[serde(rename = "blood_ms")]
    pub _blood_ms: serde::de::IgnoredAny,
    #[serde(rename = "soldier_ms")]
    pub _soldier_ms: serde::de::IgnoredAny,
    #[serde(rename = "fetters_ms")]
    pub _fetters_ms: serde::de::IgnoredAny,
    #[serde(rename = "release_ms")]
    pub _release_ms: serde::de::IgnoredAny,
    #[serde(rename = "damage")]
    pub _damage: serde::de::IgnoredAny,
    #[serde(rename = "shielded_rewar")]
    pub _shielded_rewar: serde::de::IgnoredAny,
    #[serde(rename = "fetter_spots")]
    pub _fetter_spots: serde::de::IgnoredAny,
    #[serde(rename = "rewar_post_radius")]
    pub _rewar_post_radius: serde::de::IgnoredAny,
    #[serde(rename = "king_post_radius")]
    pub _king_post_radius: serde::de::IgnoredAny,
    #[serde(rename = "death_at_radius")]
    pub _death_at_radius: serde::de::IgnoredAny,
    pub shard_radius: u32,
    #[serde(rename = "blood_cap")]
    pub _blood_cap: serde::de::IgnoredAny,
    #[serde(rename = "blood_radius")]
    pub _blood_radius: serde::de::IgnoredAny,
    #[serde(rename = "fetter_count")]
    pub _fetter_count: serde::de::IgnoredAny,
    #[serde(rename = "soldier_cap")]
    pub _soldier_cap: serde::de::IgnoredAny,
    #[serde(rename = "soldier_radius")]
    pub _soldier_radius: serde::de::IgnoredAny,
    #[serde(rename = "late_damage_percent")]
    pub _late_damage_percent: serde::de::IgnoredAny,
    #[serde(rename = "unleashed_hex")]
    pub _unleashed_hex: serde::de::IgnoredAny,
    #[serde(rename = "hex_interval_ms")]
    pub _hex_interval_ms: serde::de::IgnoredAny,
    #[serde(rename = "hex_chance")]
    pub _hex_chance: serde::de::IgnoredAny,
    #[serde(rename = "hex_duration_ms")]
    pub _hex_duration_ms: serde::de::IgnoredAny,
    #[serde(rename = "hex_range")]
    pub _hex_range: serde::de::IgnoredAny,
    #[serde(rename = "hex_percent")]
    pub _hex_percent: serde::de::IgnoredAny,
    #[serde(rename = "hex_spawn_radius")]
    pub _hex_spawn_radius: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static ZELOS: std::sync::LazyLock<Zelos> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/bosses/king-zelos.json"
    ))
    .expect("invalid embedded encounters/bosses/king-zelos.json")
});

#[cfg(test)]
#[test]
fn loads_zelos() {
    assert!(ZELOS.shard_radius > 0);
}

#[allow(
    clippy::too_many_arguments,
    reason = "the existing atomic admission binds its clock in the same owner turn"
)]
pub fn bind(
    runtime: &mut ChannelRuntimeV1,
    encounter: &Encounter,
    source: &str,
    key: u64,
    actors: &[ExactActorRef],
    players: &[(ExactActorRef, GameSessionId)],
    credits: Vec<oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::EncounterCredit>,
    sequence_participants: Option<Vec<oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::Participant>>,
    cells: crate::content::NativeEntryMovementCells,
    now_us: u64,
) -> Result<ActivePhase, CarrierError> {
    if encounter.phase == Some(EncounterPhase::Cradle) {
        return Ok(ActivePhase {
            key,
            fight: Fight::Cradle(Box::new(cradle::MonsterFight::bind(
                runtime, players, actors, &cells, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if let Some(EncounterPhase::BossRoom(plan)) = &encounter.phase {
        let mut fight = RoomFight::bind(runtime, encounter, plan, (actors, players), now_us)?;
        source.clone_into(&mut fight.source);
        return Ok(ActivePhase {
            key,
            fight: Fight::BossRoom(Box::new(fight)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if let Some(EncounterPhase::GraveDanger(plan)) = &encounter.phase {
        return Ok(ActivePhase {
            key,
            fight: Fight::GraveDanger(Box::new(Grave::bind(
                runtime, actors, players, plan, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if let Some(EncounterPhase::CracklerVortex(plan)) = &encounter.phase {
        return Ok(ActivePhase {
            key,
            fight: Fight::CracklerVortex(Box::new(CracklerRoom::bind(
                runtime, actors, players, plan, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if let Some(EncounterPhase::Rebirth(plan)) = &encounter.phase {
        return Ok(ActivePhase {
            key,
            fight: Fight::Rebirth(Box::new(rebirth::Rebirth::bind(
                runtime, actors, players, plan, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if let Some(EncounterPhase::WaveSequence(sequence)) = &encounter.phase {
        return Ok(ActivePhase {
            key,
            fight: Fight::Waves(Box::new(WaveFight::bind(
                runtime, sequence, actors, players, &cells, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if matches!(encounter.phase, Some(EncounterPhase::TimedInteraction(_))) {
        let fight = TimedFight::bind(runtime, encounter, players, actors, now_us / 1_000, &cells)?;
        return Ok(ActivePhase {
            key,
            fight: Fight::Timed(Box::new(fight)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            library_deadline: None,
            fire: None,
            arbaziloth_deadline: None,
        });
    }
    if let Some(sequence) = &encounter.sequence {
        let fight = oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::sequence::Fight::bind(
            runtime,
            sequence,
            actors,
            sequence_participants.ok_or(CarrierError::PlanConflict)?,
            now_us,
        )?;
        return Ok(ActivePhase {
            key,
            fight: Fight::Sequence(Box::new(fight)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            library_deadline: None,
            fire: None,
            arbaziloth_deadline: None,
        });
    }
    if let Some(EncounterPhase::WardWaves(config)) = &encounter.phase {
        let [boss] = actors else {
            return Err(CarrierError::PlanConflict);
        };
        return Ok(ActivePhase {
            key,
            fight: Fight::WardWaves(Box::new(ward_waves::FightState::bind(
                runtime, *boss, config, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            library_deadline: None,
            fire: None,
            arbaziloth_deadline: None,
        });
    }
    if matches!(encounter.phase, Some(EncounterPhase::RoomDeaths { .. })) {
        return Ok(ActivePhase {
            key,
            fight: Fight::RoomDeaths(Box::new(RoomDeaths::bind(
                runtime, source, encounter, actors, players, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if let Some(forms) = encounter
        .group_lease
        .as_ref()
        .map(|group| &group.boss_forms)
        && let Some(first) = forms.first()
    {
        for form in forms {
            runtime.companion_policy(form)?;
        }
        let actor = actors
            .iter()
            .copied()
            .find(|&actor| runtime.matches_live_creature_identity(actor, first.as_bytes()))
            .ok_or(CarrierError::CreatureTargetMismatch)?;
        return Ok(ActivePhase {
            key,
            fight: Fight::BossForms {
                actor: Some(actor),
                next: 1,
            },
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if encounter.phase == Some(EncounterPhase::Arbaziloth) {
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err(CarrierError::PlanConflict);
        };
        if index
            .map()
            .facts
            .movement_item_facts(PHASES.arbaziloth_fire)
            .is_none_or(|fire| fire.pickupable)
        {
            return Err(CarrierError::PlanConflict);
        }

        let find_actor = |key: &str| {
            actors
                .iter()
                .copied()
                .find(|actor| runtime.matches_live_creature_identity(*actor, key.as_bytes()))
                .ok_or(CarrierError::CreatureTargetMismatch)
        };
        let boss = find_actor(arbaziloth::BOSS)?;
        let forgemaster = find_actor(arbaziloth::FORGEMASTER)?;
        let fight = ArbazilothEncounter::bind(runtime, players, boss, forgemaster)?;
        return Ok(ActivePhase {
            key,
            fight: Fight::Arbaziloth(Box::new(fight)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            library_deadline: None,
            arbaziloth_deadline: Some(
                now_us
                    .checked_add(PHASES.arbaziloth_minutes * 60 * 1_000_000)
                    .ok_or(CarrierError::CapacityArithmeticOverflow)?,
            ),
        });
    }
    if encounter.phase == Some(EncounterPhase::KingZelos) {
        let fight = KingZelosEncounter::bind(runtime, players, actors, now_us / 1_000)?;
        return Ok(ActivePhase {
            key,
            fight: Fight::KingZelos(Box::new(fight)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if encounter.phase == Some(EncounterPhase::CourtWarlock) {
        let local =
            |p: oteryn_gameplay_quests::quest::world_callbacks::Position| MovementLocalPosition {
                x: i32::from(p.x),
                y: i32::from(p.y),
                floor: -i16::from(p.floor),
            };
        let low = local(encounter.room_min);
        let high = local(encounter.room_max);
        let stale: Vec<_> = runtime
            .positioned_melee_census()?
            .into_iter()
            .filter(|(actor, at, session)| {
                let at = at.position();
                session.is_none()
                    && runtime.contains_live_creature(*actor)
                    && at.floor == low.floor
                    && (low.x..=high.x).contains(&at.x)
                    && (low.y..=high.y).contains(&at.y)
            })
            .map(|(actor, _, _)| actor)
            .collect();
        for actor in stale {
            runtime.remove_encounter_actor(actor)?;
        }
        let center = encounter
            .players
            .first()
            .ok_or(CarrierError::PlanConflict)?
            .to;
        return Ok(ActivePhase {
            key,
            fight: Fight::CourtWarlock(Box::new(CourtWarlock::bind(
                runtime,
                players,
                now_us,
                local(encounter.room_min),
                local(encounter.room_max),
                local(center),
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if encounter.phase == Some(EncounterPhase::SecretLibrary) {
        return Ok(ActivePhase {
            key,
            fight: Fight::SecretLibrary(Box::new(LibraryEncounter::bind(
                runtime, players, actors, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: Some(now_us.saturating_add(PHASES.library_minutes * 60 * 1_000_000)),
        });
    }
    if let Some(config) = &encounter.skirmish {
        return Ok(ActivePhase {
            key,
            fight: Fight::OpposedForces(Box::new(OpposedForces::bind(
                runtime, actors, config, now_us,
            )?)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            library_deadline: None,
            fire: None,
            arbaziloth_deadline: None,
        });
    }
    if let Some(phase) = encounter
        .phase
        .clone()
        .filter(|phase| podzilla::room(phase).is_some())
    {
        let (mut prerequisites, mut protected) = (Vec::new(), Vec::new());
        for (&actor, definition) in actors.iter().zip(&encounter.monsters) {
            if phase == EncounterPhase::PodzillaRootkraken
                && matches!(
                    definition.creature.as_str(),
                    podzilla::ROOTKRAKEN_ACTOR | podzilla::MARROW
                )
            {
                protected.push(actor);
            } else {
                prerequisites.push(actor);
            }
        }
        if actors.len() != encounter.monsters.len()
            || (phase == EncounterPhase::PodzillaRootkraken && protected.len() != 2)
        {
            return Err(CarrierError::PlanConflict);
        }
        let rules = Rules {
            cuts: if phase == EncounterPhase::PodzillaRoots {
                PODZILLA.cuts
            } else {
                0
            },
            barriers: match phase {
                EncounterPhase::PodzillaCoinToss => PODZILLA.coin_barriers,
                EncounterPhase::PodzillaRootkraken => PODZILLA.root_barriers,
                _ => 0,
            },
            window_us: PODZILLA.window_us,
            cut_interval_us: PODZILLA.cut_interval_us,
            duration_us: if phase == EncounterPhase::PodzillaRootkraken {
                PODZILLA.root_duration_us
            } else {
                PODZILLA.duration_us
            },
            charge_required: phase == EncounterPhase::PodzillaRootkraken,
        };
        let fight =
            InteractionEncounter::bind(runtime, players, prerequisites, protected, rules, now_us)?;
        return Ok(ActivePhase {
            key,
            fight: Fight::Interactions(Box::new(fight)),
            room: encounter.clone(),
            participants: players.to_vec(),
            credits,
            frozen: None,
            cells,
            fire: None,
            arbaziloth_deadline: None,
            library_deadline: None,
        });
    }
    if encounter.phase != Some(EncounterPhase::Cults) || actors.len() != 10 {
        return Err(CarrierError::PlanConflict);
    }
    let plan = cults::plan();
    let mut pillars = [actors[0]; 5];
    let mut stops = [actors[0]; 5];
    for i in 0..5 {
        pillars[i] = *actors
            .iter()
            .find(|a| {
                runtime.matches_live_creature_identity(**a, plan.roles[i].creature.as_bytes())
            })
            .ok_or(CarrierError::CreatureTargetMismatch)?;
        let key = format!("{}_stop", plan.roles[i + 5].creature);
        stops[i] = *actors
            .iter()
            .find(|a| runtime.matches_live_creature_identity(**a, key.as_bytes()))
            .ok_or(CarrierError::CreatureTargetMismatch)?;
    }
    // The captured source uses these offsets from Essence, in the current map frame.
    let death = runtime.read_actor_position(pillars[1])?.position();
    let centre = MovementLocalPosition {
        x: death.x,
        y: death.y.checked_add(5).ok_or(CarrierError::PlanConflict)?,
        floor: death.floor,
    };
    let pillars_offsets = [(-5, -1), (0, -5), (5, -1), (3, 5), (-3, 5)];
    let stops_offsets = [(-4, -1), (0, -4), (4, -1), (3, 4), (-3, 4)];
    for (group, offsets) in [(&pillars, pillars_offsets), (&stops, stops_offsets)] {
        for (actor, (dx, dy)) in group.iter().zip(offsets) {
            let at = runtime.read_actor_position(*actor)?.position();
            if at.floor != centre.floor
                || at.x.checked_sub(centre.x) != Some(dx)
                || at.y.checked_sub(centre.y) != Some(dy)
            {
                return Err(CarrierError::PlanConflict);
            }
        }
    }
    if !(i32::from(encounter.room_min.x)..=i32::from(encounter.room_max.x)).contains(&centre.x)
        || !(i32::from(encounter.room_min.y)..=i32::from(encounter.room_max.y)).contains(&centre.y)
    {
        return Err(CarrierError::PlanConflict);
    }
    if !placement(&cells, runtime, centre) {
        return Err(CarrierError::PlanConflict);
    }
    Ok(ActivePhase {
        key,
        fight: Fight::Cults(Box::new(CultsEncounter::bind(
            runtime, players, pillars, stops, centre,
        )?)),
        room: encounter.clone(),
        participants: players.to_vec(),
        credits,
        frozen: None,
        cells,
        fire: None,
        arbaziloth_deadline: None,
        library_deadline: None,
    })
}

pub fn tick_linked_waves(
    runtime: &mut ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
) {
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return;
    };
    if cells.scope().world_id != runtime.content_pin().world_id()
        || cells.scope().generation_digest != runtime.content_pin().server_artifact_digest()
    {
        return;
    }
    let map = index.map();
    if let Err(error) = runtime.tick_linked_waves(|at| {
        let (Ok(x), Ok(y), Some(floor)) = (
            u16::try_from(at.x),
            u16::try_from(at.y),
            i8::try_from(at.floor).ok().and_then(i8::checked_neg),
        ) else {
            return false;
        };
        map.overlay.base().tile(x, y, floor).is_some()
            && !map
                .facts
                .house_tile(crate::map::overlay::TilePos { x, y, floor })
    }) {
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
            "linked_encounter_wave_deferred reason={error:?}"
        ));
    }
}

pub fn tick(
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    now_us: u64,
) -> Vec<(GameSessionId, &'static str)> {
    states.encounter_phases.shared_deaths.tick(now_us);
    tick_phases(runtime, states, now_us, true)
}

/// Dispatch source life-drain through the existing player-vitals and lethal owner.
pub fn dispatch_shard_explosions(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    now: crate::foundation::owner_timer::SemanticTimeMicros,
) {
    let Ok(mut registry) = states.encounter_phases.active.lock() else {
        return;
    };
    let explosions: Vec<_> = registry
        .iter_mut()
        .filter_map(|phase| {
            let Fight::KingZelos(fight) = &mut phase.fight else {
                return None;
            };
            let explosions = fight.take_shard_explosions();
            (!explosions.is_empty()).then(|| (explosions, phase.participants.clone()))
        })
        .collect();
    drop(registry);
    crate::gameplay_transport::encounter_phases::grave_danger::dispatch_hits(runtime, states, now);
    for (explosions, participants) in explosions {
        for (shard, center) in explosions {
            let occurrence = format!(
                "magnor-shard:{:x?}:{}",
                shard.placement_identity(),
                shard.actor_local_generation()
            );
            for &(actor, session) in &participants {
                if runtime.read_actor_position(actor).is_ok_and(|p| {
                    let p = p.position();
                    p.floor == center.floor
                        && p.x.abs_diff(center.x) <= ZELOS.shard_radius
                        && p.y.abs_diff(center.y) <= ZELOS.shard_radius
                }) && !states.is_dead(actor)
                    && !states.has_pending_spell_commit(actor, session)
                    && runtime.assert_actor_spell_unreserved(actor).is_ok()
                {
                    let _ = states.apply_typed_attack_damage_from(
                        runtime,
                        actor,
                        session,
                        PHASES.shard_damage,
                        crate::player_lethal::PlayerHitKind::LifeDrain,
                        &occurrence,
                        now,
                        oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
                    );
                }
            }
        }
    }
}

pub fn tick_due_fire(runtime: &mut ChannelRuntimeV1, states: &ChannelSpellStates, now_us: u64) {
    tick_phases(runtime, states, now_us, false);
}

pub fn tick_phases(
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    now_us: u64,
    periodic: bool,
) -> Vec<(GameSessionId, &'static str)> {
    let mut feedback = Vec::new();
    let Ok(mut active) = states.encounter_phases.active.lock() else {
        return feedback;
    };
    if active
        .iter()
        .any(|phase| matches!(phase.fight, Fight::BossRoom(_)))
    {
        let births = states.native_callbacks.take_script_births();
        for phase in active.iter_mut() {
            let Fight::BossRoom(fight) = &mut phase.fight else {
                continue;
            };
            for birth in &births {
                let inside = |at| {
                    oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, at)
                };
                fight.adopt(runtime, inside, birth.replaced, &birth.born);
            }
        }
    }
    active.retain_mut(|phase| {
        if !periodic
            && phase
                .pending_fire_due_us(runtime)
                .is_none_or(|due| due > now_us)
        {
            return true;
        }
        match phase.retire_abandoned_arbaziloth(runtime, states, now_us) {
            Ok(true) => return false,
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "arbaziloth_retirement_deferred key={} reason={error:?}",
                    phase.key
                ));
                return true;
            }
            Ok(false) => {}
        }
        if phase.fight.awaits_kill_record(states) {
            return true;
        }
        if !phase.fight.is_current(runtime) {
            return !phase.clear_terrain();
        }
        let now_ms = now_us / 1_000;
        if let Err(error) = phase.tick_fire(runtime, now_ms) {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "encounter_phase_fire_deferred key={} reason={error:?}",
                phase.key
            ));
        }
        if !periodic {
            return true;
        }
        if let Fight::Interactions(fight) = &phase.fight {
            return match tick_interaction_room(runtime, phase, fight, now_us) {
                Ok(retired) => !retired,
                Err(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                        "quest_room_retirement_deferred key={} reason={error:?}",
                        phase.key
                    ));
                    true
                }
            };
        }
        if let Fight::OpposedForces(fight) = &mut phase.fight {
            let players = runtime.positioned_melee_player_rows().map(|census| {
                census
                    .into_iter()
                    .filter(|(_, at, session)| {
                        session.is_some()
                            && oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, at.position())
                    })
                    .collect::<Vec<_>>()
            });
            let result = players.and_then(|players| {
                if let Some(exit) = fight.exit(now_us) {
                    eject_room(runtime, &phase.cells, players, exit)?;
                    fight.retire(runtime)?;
                    return Ok(false);
                }
                if players.is_empty() {
                    fight.retire(runtime)?;
                    return Ok(false);
                }
                fight.advance(runtime, &phase.cells, now_us)?;
                Ok(true)
            });
            return result.unwrap_or(true);
        }
        let advance = match &mut phase.fight {
            Fight::Cradle(fight) => match fight.tick(
                runtime,
                states,
                &phase.cells,
                &phase.room,
                phase.key,
                now_us,
            ) {
                Ok(keep) => return keep,
                Err(error) => Err(error),
            },
            Fight::Timed(_) => match phase.tick_timed(runtime, states, now_ms, &mut feedback) {
                Ok(keep) => return keep,
                Err(error) => Err(error),
            },
            Fight::BossRoom(fight) => {
                let result = oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::stage::drive(states, &phase.room, &phase.cells, |stage| {
                    fight.advance(runtime, stage, now_us, &mut feedback)
                });
                let calls = fight.take_calls(phase.key);
                if !calls.is_empty() {
                    states.encounter_phases.queue_door_calls(calls, now_us);
                }
                let lost = fight.take_lost_items();
                if !lost.is_empty()
                    && let Ok(mut waiting) = states.encounter_phases.lost_items.lock()
                    && waiting.len() < MAX_LOST_ITEMS
                {
                    waiting.extend(lost);
                }
                let cues = std::mem::take(&mut fight.cues);
                crate::gameplay_transport::encounter_phases::stage::publish(&phase.cells, runtime, phase.key, cues);
                match result {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::GraveDanger(fight) => {
                let result = oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::stage::drive(states, &phase.room, &phase.cells, |stage| {
                    fight.advance(runtime, stage, now_us, &mut feedback)
                });
                let cues = std::mem::take(&mut fight.cues);
                crate::gameplay_transport::encounter_phases::stage::publish(&phase.cells, runtime, phase.key, cues);
                match result {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::CracklerVortex(fight) => {
                let result = oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::stage::drive(states, &phase.room, &phase.cells, |stage| {
                    fight.advance(runtime, stage, now_us, &mut feedback)
                });
                let cues = std::mem::take(&mut fight.cues);
                crate::gameplay_transport::encounter_phases::stage::publish(&phase.cells, runtime, phase.key, cues);
                match result {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::Rebirth(fight) => {
                match fight.advance(runtime, &phase.room, &phase.cells, now_us) {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::KingZelos(fight) => {
                let occupied = phase.participants.iter().any(|&(actor, session)| {
                    !states.is_dead(actor)
                        && runtime.player_control_facts(actor, session).is_ok()
                        && runtime.read_actor_position(actor).is_ok_and(|at| {
                            oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, at.position())
                        })
                });
                if occupied && !fight.exit_due(now_ms) {
                    let draw = health_limits::draw(runtime, phase.key, now_us);
                    fight.advance_hex(runtime, now_ms, draw, |runtime, at| {
                        placement(&phase.cells, runtime, at)
                    });
                    if let Err(error) = fight.advance(runtime, now_ms, |runtime, at| {
                        placement(&phase.cells, runtime, at)
                    }) {
                        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                            "encounter_phase_deferred key={} reason={error:?}",
                            phase.key
                        ));
                    }
                    return true;
                }
                let players = runtime.positioned_melee_player_rows().map(|census| {
                    census
                        .into_iter()
                        .filter(|(_, at, session)| {
                            session.is_some()
                                && oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, at.position())
                        })
                        .collect::<Vec<_>>()
                });
                match players
                    .and_then(|players| {
                        eject_room(runtime, &phase.cells, players, king_zelos::EXIT)
                    })
                    .and_then(|()| fight.retire(runtime))
                {
                    Ok(()) => return false,
                    Err(error) => Err(error),
                }
            }
            Fight::Arbaziloth(fight) => fight
                .advance(runtime, now_ms, |runtime, at| {
                    placement(&phase.cells, runtime, at)
                })
                .map(|_| ()),
            Fight::CourtWarlock(fight) => {
                match tick_court_warlock(runtime, fight, &phase.cells, now_us) {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::OpposedForces(_) => return true,
            Fight::WardWaves(fight) => {
                match fight.advance(runtime, &phase.room, states, &phase.cells, now_us) {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::Interactions(_) => Ok(()),
            Fight::Cults(fight) => {
                fight.advance(runtime, |runtime, at| placement(&phase.cells, runtime, at))
            }
            Fight::Sequence(fight) => {
                match fight.tick(runtime, &phase.room, &phase.cells, now_us) {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::SecretLibrary(fight) => {let result=tick_library(
                runtime,
                fight,
                &phase.cells,
                &phase.room,
                phase.key,
                now_us,
                phase
                    .library_deadline
                    .is_some_and(|deadline| now_us >= deadline),
            );
            for message in fight.take_announcements(){
                feedback.extend(phase.participants.iter().map(|&(_,session)|(session,message)));
            }
            match result {
                Ok(keep) => return keep,
                Err(error) => Err(error),
            }},
            Fight::Waves(fight) => {
                match fight.advance(runtime, states, &phase.cells, &phase.room, now_us) {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::RoomDeaths(fight) => {
                let mut tick = || {
                    let players: Vec<_> = runtime
                        .positioned_melee_player_rows()?
                        .into_iter()
                        .filter(|(_, at, session)| {
                            session.is_some()
                                && oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, at.position())
                        })
                        .collect();
                    if !players.is_empty() && !fight.exit_due(now_us) {
                        fight.spawn_due(runtime, now_us, |runtime, at| {
                            placement(&phase.cells, runtime, at)
                        })?;
                        return Ok(true);
                    }
                    eject_room(runtime, &phase.cells, players, fight.exit)?;
                    fight.retire(runtime)?;
                    Ok(false)
                };
                match tick() {
                    Ok(keep) => return keep,
                    Err(error) => Err(error),
                }
            }
            Fight::BossForms { .. } => Ok(()),
        };
        if let Err(error) = advance {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "encounter_phase_deferred key={} reason={error:?}",
                phase.key
            ));
            return true;
        }
        phase
            .fight
            .victors(runtime, &phase.participants)
            .is_ok_and(|victors| victors.is_none())
    });
    feedback
}

pub fn tick_court_warlock(
    runtime: &mut ChannelRuntimeV1,
    fight: &mut CourtWarlock,
    cells: &crate::content::NativeEntryMovementCells,
    now_us: u64,
) -> Result<bool, CarrierError> {
    let players: Vec<_> = runtime
        .positioned_melee_player_rows()?
        .into_iter()
        .filter(|(_, at, session)| session.is_some() && fight.in_room(at.position()))
        .collect();
    if !players.is_empty() && !fight.exit_due(now_us) {
        fight.advance(runtime, now_us, |runtime, at| placement(cells, runtime, at))?;
        return Ok(true);
    }

    let exit = oteryn_gameplay_quests::quest::world_callbacks::court_warlock::EXIT;
    eject_room(runtime, cells, players, opposed_forces::local(exit))?;
    fight.retire(runtime)?;
    Ok(false)
}

pub fn apply_wave_curses(runtime: &ChannelRuntimeV1, states: &mut ChannelSpellStates, now: u64) {
    health_limits::sync(runtime, states);
    let mut applications = Vec::new();
    if let Ok(mut active) = states.encounter_phases.active.lock() {
        for phase in active.iter_mut() {
            if let Fight::WardWaves(fight) = &mut phase.fight
                && let Some(curse) = fight.take_curse()
            {
                applications.extend(
                    phase
                        .participants
                        .iter()
                        .filter(|(actor, _)| {
                            runtime.read_actor_position(*actor).is_ok_and(|p| {
                                oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, p.position())
                            })
                        })
                        .map(|&(actor, session)| (curse, actor, session)),
                );
            }
        }
    }
    for (curse, actor, session) in applications {
        curse.apply(runtime, states, actor, session, now);
    }
}

pub fn tick_library(
    runtime: &mut ChannelRuntimeV1,
    fight: &mut LibraryEncounter,
    cells: &crate::content::NativeEntryMovementCells,
    room: &Encounter,
    key: u64,
    now_us: u64,
    expired: bool,
) -> Result<bool, CarrierError> {
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::overlay::TilePos;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err(CarrierError::PlanConflict);
    };
    let map = index.map();
    let census = runtime.positioned_melee_player_rows()?;
    let room_players: Vec<_> = census
        .iter()
        .filter(|(_, at, session)| {
            session.is_some() && oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(room, at.position())
        })
        .collect();
    let done = room_players.is_empty() || fight.exit_due(runtime, now_us, expired)?;
    let standing: Vec<_> = room_players
        .iter()
        .map(|(actor, at, _)| (*actor, at.position()))
        .collect();
    let returning = fight.returning_visitors(&standing, now_us);
    if done || returning.is_some() {
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let mut proofs = Vec::new();
        for &&(actor, at, session) in &room_players {
            let destination = match &returning {
                _ if done => fight.exit_position(),
                Some((visitors, center)) if visitors.contains(&actor) => *center,
                _ => continue,
            };
            proofs.push(
                crate::map::floor::prepare_quest_encounter_ejection(
                    runtime,
                    cells,
                    actor,
                    session.ok_or(CarrierError::PlanConflict)?,
                    at,
                    destination,
                    &closed,
                )
                .map_err(|_| CarrierError::PlanConflict)?,
            );
        }
        if !proofs.is_empty() {
            runtime.commit_quest_relocation(proofs, || true)?;
        }
        if let Some((visitors, _)) = &returning {
            fight.visitors_returned(visitors);
        }
        if done {
            if !map.facts.project_encounter_portal(key, None) {
                return Err(CarrierError::PlanConflict);
            }
            fight.retire(runtime)?;
            return Ok(false);
        }
    }

    use oteryn_simulation_determinism::DecisionOccurrenceId;
    use oteryn_simulation_determinism::GameplayDecisionRoot;
    use oteryn_simulation_determinism::deterministic_decision_u64;
    let mut occurrence = [0; 16];
    occurrence[..8].copy_from_slice(&key.to_be_bytes());
    occurrence[8..].copy_from_slice(&now_us.to_be_bytes());
    let occurrence = DecisionOccurrenceId::from_bytes(occurrence);
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let mut counter = 0;
    let draw = |upper| {
        let value = deterministic_decision_u64(&root, occurrence, "oberon.challenge", counter);
        counter += 1;
        value.map_or(upper, |value| (value % u64::from(upper)) as u32)
    };
    let tile = |p: MovementLocalPosition| -> Result<TilePos, CarrierError> {
        Ok(TilePos {
            x: u16::try_from(p.x).map_err(|_| CarrierError::PlanConflict)?,
            y: u16::try_from(p.y).map_err(|_| CarrierError::PlanConflict)?,
            floor: i8::try_from(-p.floor).map_err(|_| CarrierError::PlanConflict)?,
        })
    };
    if let Some(at) = fight.take_ward(runtime) {
        // CONST_ME_HOLYAREA
        map.facts
            .emit_movement_effect(tile(at)?, PHASES.ward_effect);
    }
    fight.advance(runtime, now_us, draw, |runtime, at| {
        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(room, at) && placement(cells, runtime, at)
    })?;
    if let Some((speaker, text)) = fight.take_speech()
        && let Some(line) =
            crate::map::facts::MovementSpeech::capture_monster(runtime, speaker, 36, text)
    {
        map.facts.emit_movement_speech(line);
    }
    if fight.owns_portal() {
        // The first free chamber with room to stand; with none, the portal leads nowhere.
        let endpoints = match fight.portal(now_us) {
            Some((from, until, chambers)) => chambers
                .into_iter()
                .find(|to| placement(cells, runtime, *to))
                .map(|to| Ok::<_, CarrierError>((tile(from)?, tile(to)?, PHASES.portal, until)))
                .transpose()?,
            None => None,
        };
        if !map.facts.project_encounter_portal(key, endpoints) {
            return Err(CarrierError::PlanConflict);
        }
    }
    Ok(true)
}

#[derive(serde::Deserialize)]
pub enum RoomAction {
    Cut,
    Charge,
    Barrier(u8),
    Generator,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodzillaActions {
    pub cuts: u8,
    pub coin_barriers: u8,
    pub root_barriers: u8,
    pub window_us: u64,
    pub cut_interval_us: u64,
    pub root_duration_us: u64,
    pub duration_us: u64,
    pub actions: Vec<(String, EncounterPhase, RoomAction)>,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static PODZILLA: std::sync::LazyLock<PodzillaActions> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/podzilla-actions.json"
    ))
    .expect("invalid embedded quests/podzilla-actions.json")
});

#[cfg(test)]
#[test]
fn loads_podzilla() {
    assert!(!PODZILLA.actions.is_empty() && PODZILLA.cut_interval_us <= PODZILLA.window_us);
}

pub fn room_action(key: &str) -> Option<(EncounterPhase, Action)> {
    let (_, phase, action) = PODZILLA
        .actions
        .iter()
        .find(|(callback, _, _)| callback == key)?;
    Some((
        phase.clone(),
        match action {
            RoomAction::Cut => Action::Cut,
            RoomAction::Charge => Action::Charge,
            RoomAction::Barrier(index) => Action::Barrier(*index),
            RoomAction::Generator => Action::Generator,
        },
    ))
}

pub fn tick_interaction_room(
    runtime: &mut ChannelRuntimeV1,
    phase: &ActivePhase,
    fight: &InteractionEncounter,
    now: u64,
) -> Result<bool, CarrierError> {
    let mut players = phase
        .participants
        .iter()
        .filter_map(|&(actor, session)| {
            runtime.player_control_facts(actor, session).ok()?;
            let at = runtime.read_actor_position(actor).ok()?;
            oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, at.position())
                .then_some((actor, session, at))
        })
        .peekable();
    if players.peek().is_some() && !fight.finished(runtime, now) {
        return Ok(false);
    }
    let (_, exit) = phase
        .room
        .phase
        .as_ref()
        .and_then(podzilla::room)
        .ok_or(CarrierError::PlanConflict)?;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        phase.cells.index()
    else {
        return Err(CarrierError::PlanConflict);
    };
    let closed = crate::map::floor::BundleDoors(&index.map().facts);
    let destination = MovementLocalPosition {
        x: i32::from(exit.x),
        y: i32::from(exit.y),
        floor: -i16::from(exit.floor),
    };
    let proofs = players
        .map(|(actor, session, at)| {
            crate::map::floor::prepare_quest_encounter_ejection(
                runtime,
                &phase.cells,
                actor,
                session,
                at,
                destination,
                &closed,
            )
            .map_err(|_| CarrierError::PlanConflict)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !proofs.is_empty() {
        runtime.commit_quest_relocation(proofs, || true)?;
    }
    fight.retire(runtime)?;
    Ok(true)
}
