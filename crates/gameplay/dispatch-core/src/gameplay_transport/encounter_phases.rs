//! Core part of `gameplay_transport::encounter_phases`, moved unchanged from `oteryn-gameplay-dispatch`.

// Crystal 201189f8 boss_lever.lua uses the configured fallback for Arbaziloth.
// config.lua.dist sets bossDefaultTimeToDefeat to 20 minutes.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhaseRules {
    pub arbaziloth_fire: u16,
    pub arbaziloth_exit: (i32, i32, i16),
    pub arena_x: [u16; 2],
    pub arena_y: [u16; 2],
    pub arena_floor: i8,
    pub shard_damage: u32,
    pub ward_effect: u16,
    pub portal: u16,
    pub arbaziloth_minutes: u64,
    pub library_minutes: u64,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static PHASES: std::sync::LazyLock<PhaseRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/bosses/phase-rules.json"
    ))
    .expect("invalid embedded encounters/bosses/phase-rules.json")
});

#[cfg(test)]
#[test]
fn loads_phases() {
    assert!(PHASES.arena_x[0] <= PHASES.arena_x[1] && PHASES.arena_y[0] <= PHASES.arena_y[1]);
}

pub mod boss_room;
pub mod crackler_vortex;
pub mod cradle;
pub mod grave_danger;
pub mod open_rooms;
pub mod opposed_forces;
pub mod paid_uses;
pub mod rebirth;
pub mod room_deaths;
pub mod sequence;
pub mod shared_deaths;
pub mod stage;
pub mod timed;
pub mod ward_waves;
pub mod waves;

use super::actor_spell::ChannelSpellStates;
use super::grizzly_kills;
use super::kill_reward::PendingKillSettlement;
use crate::foundation::CarrierError;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
/// How long a call to an open door waits for the player's own turn.
pub const DOOR_CALL_US: u64 = 60_000_000;

pub use boss_room::ChargeSource;
pub use boss_room::DoorCall;
pub use boss_room::KillCharge;
pub use boss_room::LostItem;
use boss_room::RoomFight;
use crackler_vortex::CracklerRoom;
use grave_danger::Grave;
use opposed_forces::OpposedForces;
use oteryn_gameplay_encounters::bosses::phase_controller::arbaziloth::ArbazilothEncounter;
use oteryn_gameplay_encounters::bosses::phase_controller::court_warlock::CourtWarlock;
use oteryn_gameplay_encounters::bosses::phase_controller::cults::CultsEncounter;
use oteryn_gameplay_encounters::bosses::phase_controller::interactions::Action;
use oteryn_gameplay_encounters::bosses::phase_controller::interactions::InteractionEncounter;
use oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::KingZelosEncounter;
use oteryn_gameplay_encounters::bosses::phase_controller::secret_library::LibraryEncounter;
use oteryn_gameplay_quests::quest::world_callbacks::Encounter;
use oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase;
use oteryn_gameplay_world::map::boot::BundleCollisionIndexExt;
pub use paid_uses::PaidEffect;
pub use paid_uses::PaidUse;
use room_deaths::RoomDeaths;
use std::collections::BTreeMap;
use std::sync::Mutex;
use timed::TimedFight;
pub use ward_waves::is_curse;
use waves::WaveFight;

const MAX_ENCOUNTERS: usize = 64;

#[derive(Debug)]
pub struct ActivePhase {
    pub key: u64,
    pub fight: Fight,
    pub room: Encounter,
    pub participants: Vec<(ExactActorRef, GameSessionId)>,
    pub credits: Vec<grizzly_kills::EncounterCredit>,
    pub frozen: Option<(ExactActorRef, Vec<super::quest_kills::Recipient>)>,
    pub cells: crate::content::NativeEntryMovementCells,
    pub fire: Option<crate::map::overlay::TilePos>,
    pub arbaziloth_deadline: Option<u64>,
    pub library_deadline: Option<u64>,
}

#[derive(Debug)]
pub enum Fight {
    Arbaziloth(Box<ArbazilothEncounter>),
    BossRoom(Box<RoomFight>),
    CourtWarlock(Box<CourtWarlock>),
    CracklerVortex(Box<CracklerRoom>),
    GraveDanger(Box<Grave>),
    Cradle(Box<cradle::MonsterFight>),
    Cults(Box<CultsEncounter>),
    Rebirth(Box<rebirth::Rebirth>),
    KingZelos(Box<KingZelosEncounter>),
    SecretLibrary(Box<LibraryEncounter>),
    Waves(Box<WaveFight>),
    Timed(Box<TimedFight>),
    OpposedForces(Box<OpposedForces>),
    WardWaves(Box<ward_waves::FightState>),
    Sequence(Box<sequence::Fight>),
    RoomDeaths(Box<RoomDeaths>),
    BossForms {
        actor: Option<ExactActorRef>,
        next: usize,
    },
    Interactions(Box<InteractionEncounter>),
}

impl Fight {
    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        match self {
            Self::Arbaziloth(fight) => fight.is_current(runtime),
            Self::BossRoom(fight) => fight.is_current(runtime),
            Self::CourtWarlock(fight) => fight.is_current(runtime),
            Self::Cradle(fight) => fight.is_current(runtime),
            Self::Cults(fight) => fight.is_current(runtime),
            Self::Rebirth(fight) => fight.is_current(runtime),
            Self::CracklerVortex(fight) => fight.is_current(runtime),
            Self::GraveDanger(fight) => fight.is_current(runtime),
            Self::KingZelos(fight) => fight.is_current(runtime),
            Self::SecretLibrary(fight) => fight.is_current(runtime),
            Self::Waves(fight) => fight.is_current(runtime),
            Self::Timed(fight) => fight.is_current(runtime),
            Self::OpposedForces(fight) => fight.is_current(runtime),
            Self::WardWaves(_) => true,
            Self::Sequence(fight) => fight.is_current(runtime),
            Self::RoomDeaths(fight) => fight.is_current(runtime),
            Self::BossForms { actor, .. } => {
                actor.is_some_and(|actor| runtime.contains_live_creature(actor))
            }
            Self::Interactions(fight) => fight.is_current(runtime),
        }
    }

    /// Whether a reflected hit killed the current boss form and a later pass still has to
    /// record that kill, which spawns the next form.
    pub fn awaits_kill_record(&self, states: &ChannelSpellStates) -> bool {
        matches!(self, Self::BossForms { actor: Some(form), .. }
            if states
                .equipment_reflection_kills
                .iter()
                .any(|(target, _, _)| target == form))
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        match self {
            Self::Arbaziloth(fight) => fight.contains_terminal(actor),
            Self::BossRoom(fight) => fight.contains(actor),
            Self::CourtWarlock(fight) => fight.contains(actor),
            Self::Cradle(fight) => fight.contains(actor),
            Self::CracklerVortex(fight) => fight.contains(actor),
            Self::GraveDanger(fight) => fight.contains(actor),
            Self::Cults(fight) => fight.contains(actor),
            Self::Rebirth(fight) => fight.contains(actor),
            Self::KingZelos(fight) => fight.contains(actor),
            Self::SecretLibrary(fight) => fight.contains(actor),
            Self::Waves(fight) => fight.contains(actor),
            Self::Timed(fight) => fight.contains(actor),
            Self::OpposedForces(fight) => fight.contains(actor),
            Self::WardWaves(fight) => actor == fight.boss,
            Self::Sequence(_) => false,
            Self::RoomDeaths(fight) => fight.contains(actor),
            Self::BossForms { actor: current, .. } => *current == Some(actor),
            Self::Interactions(fight) => fight.contains(actor),
        }
    }

    fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        match self {
            Self::Arbaziloth(fight) => fight.contains_terminal(actor),
            Self::BossRoom(fight) => fight.is_terminal(actor),
            Self::CourtWarlock(fight) => fight.contains_terminal(actor),
            Self::Cradle(fight) => fight.contains_terminal(actor),
            Self::Cults(fight) => fight.contains_terminal(actor),
            Self::Rebirth(fight) => fight.is_boss(actor),
            Self::CracklerVortex(fight) => fight.contains(actor),
            Self::GraveDanger(fight) => fight.is_boss(actor),
            Self::KingZelos(fight) => fight.contains_terminal(actor),
            Self::SecretLibrary(fight) => fight.contains_terminal(actor),
            Self::Waves(fight) => fight.contains_terminal(actor),
            Self::Timed(fight) => fight.contains(actor),
            Self::OpposedForces(fight) => fight.contains_terminal(actor),
            Self::WardWaves(fight) => actor == fight.boss,
            Self::Sequence(fight) => fight.terminal(actor),
            Self::RoomDeaths(fight) => fight.is_terminal(actor),
            Self::BossForms { .. } => false,
            Self::Interactions(_) => false,
        }
    }

    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        now_us: u64,
    ) -> Result<bool, CarrierError> {
        match self {
            Self::Arbaziloth(fight) => fight.projected_death(runtime, actor),
            Self::BossRoom(fight) => {
                let (death, at) = runtime.borrow_combat_death().projected_death(actor)?;
                Ok(fight.record_death(actor, at, now_us, death))
            }
            Self::CourtWarlock(fight) => fight.projected_death(runtime, actor),
            Self::Cradle(fight) => fight.projected_death(runtime, actor),
            Self::Cults(fight) => fight.projected_death(runtime, actor),
            Self::Rebirth(fight) => Ok(fight.projected_death(actor)),
            // Cracklers are counted by the credit capture of the same lethal turn.
            Self::CracklerVortex(_) => Ok(false),
            Self::GraveDanger(fight) => Ok(fight.projected_death(actor, now_us)),
            Self::KingZelos(fight) => fight.projected_death(runtime, actor, now_us / 1_000),
            Self::SecretLibrary(fight) => fight.projected_death(runtime, actor),
            Self::Waves(fight) => Ok(fight.projected_death(actor)),
            Self::Timed(fight) => fight.projected_death(runtime, actor),
            Self::OpposedForces(fight) => {
                if !fight.is_current(runtime) {
                    return Err(CarrierError::ContentPinWorldMismatch);
                }
                fight.projected_death(actor);
                Ok(fight.won())
            }
            Self::WardWaves(fight) => Ok(fight.projected_death(actor)),
            Self::Sequence(_) => Ok(false),
            Self::RoomDeaths(fight) => fight.projected_death(runtime, actor, now_us),
            Self::BossForms { .. } => Ok(false),
            Self::Interactions(fight) => fight.projected_death(runtime, actor, now_us),
        }
    }

    pub fn victors<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
        participants: &'a [(ExactActorRef, GameSessionId)],
    ) -> Result<Option<&'a [(ExactActorRef, GameSessionId)]>, CarrierError> {
        match self {
            Self::Arbaziloth(fight) => fight.victors(runtime),
            Self::BossRoom(fight) => fight.victors(runtime),
            Self::CourtWarlock(fight) => fight.victors(runtime),
            Self::Cradle(fight) => fight.victors(runtime),
            Self::Cults(fight) => fight.victors(runtime),
            Self::Rebirth(fight) => fight.victors(runtime),
            Self::CracklerVortex(_) => Ok(None),
            Self::GraveDanger(fight) => fight.victors(runtime),
            Self::KingZelos(fight) => fight.victors(runtime),
            Self::SecretLibrary(fight) => fight.victors(runtime),
            Self::Waves(fight) => Ok(fight.victors()),
            Self::Timed(fight) => fight.victors(runtime),
            Self::OpposedForces(fight) => {
                if !fight.is_current(runtime) {
                    return Err(CarrierError::ContentPinWorldMismatch);
                }
                Ok(fight.victors(participants))
            }
            Self::WardWaves(fight) => Ok(fight.won().then_some(&[])),
            Self::Sequence(_) => Ok(None),
            Self::RoomDeaths(fight) => Ok(fight.victors()),
            Self::BossForms { .. } => Ok(None),
            Self::Interactions(_) => Ok(None),
        }
    }
}

#[derive(Default, Debug)]
pub struct Registry {
    pub active: Mutex<Vec<ActivePhase>>,
    pub shared_deaths: shared_deaths::SharedDeaths,
    /// Items that a fight takes, until their durable answer is known.
    pub paid_uses: paid_uses::PaidUses,
    /// Boss cooldowns owed for a kill, until each player's own turn writes them.
    kill_charges: Mutex<BTreeMap<GameSessionId, Vec<KillCharge>>>,
    /// Players on the doors of open rooms, until each one's own turn answers. By session, so
    /// a turn does not look at the calls of the others.
    door_calls: Mutex<BTreeMap<GameSessionId, Vec<boss_room::OpenCall>>>,
    /// Real items that hurt creatures lost, until the Channel's own task saves them.
    pub lost_items: Mutex<Vec<LostItem>>,
    /// The deaths that may start the fight of an open room.
    pub omens: open_rooms::Omens,
}

impl Registry {
    pub(super) fn next_fire_due_us(&self, runtime: &ChannelRuntimeV1) -> Option<u64> {
        self.active
            .lock()
            .ok()?
            .iter()
            .filter_map(|phase| phase.pending_fire_due_us(runtime))
            .min()
    }

    pub fn zelos_gate_destination(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        tile: MovementLocalPosition,
        now_ms: u64,
    ) -> Option<MovementLocalPosition> {
        self.active
            .lock()
            .ok()?
            .iter()
            .find_map(|phase| {
                let Fight::KingZelos(fight) = &phase.fight else {
                    return None;
                };
                fight.gate_destination(runtime, actor, session, tile, now_ms)
            })
            .flatten()
    }

    pub fn zelos_active(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.active.lock().map_or(true, |phases| {
            phases.iter().any(|phase| {
                matches!(phase.fight, Fight::KingZelos(_)) && phase.fight.is_current(runtime)
            })
        })
    }

    pub fn zelos_participants(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
    ) -> Option<Vec<(ExactActorRef, GameSessionId)>> {
        self.active.lock().ok()?.iter().find_map(|phase| {
            let Fight::KingZelos(fight) = &phase.fight else {
                return None;
            };
            fight.contains_terminal(target).then(|| {
                fight
                    .victors(runtime)
                    .ok()
                    .flatten()
                    .map_or_else(Vec::new, <[_]>::to_vec)
            })
        })
    }

    pub fn blocks_channel_switch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        self.active.lock().map_or(true, |phases| {
            phases.iter().any(|phase| {
                !matches!(phase.fight, Fight::BossForms { .. })
                    && phase.participants.contains(&(actor, session))
                    && super::quest_callbacks::room_contains(&phase.room, position)
                    && phase.fight.is_current(runtime)
                    && phase
                        .fight
                        .victors(runtime, &phase.participants)
                        .is_ok_and(|victors| victors.is_none())
            })
        })
    }

    pub fn reserve<'a>(
        &'a self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        key: u64,
        room: &Encounter,
        now_us: u64,
    ) -> Result<std::sync::MutexGuard<'a, Vec<ActivePhase>>, CarrierError> {
        let mut active = self.active.lock().map_err(|_| CarrierError::PlanConflict)?;
        active.retain_mut(|phase| {
            match phase.retire_abandoned_arbaziloth(runtime, states, now_us) {
                Ok(true) => return false,
                Err(_) => return true,
                Ok(false) => {}
            }
            if !phase.fight.is_current(runtime) {
                return !phase.clear_terrain();
            }
            if matches!(
                phase.fight,
                Fight::BossRoom(_)
                    | Fight::CourtWarlock(_)
                    | Fight::Cradle(_)
                    | Fight::KingZelos(_)
                    | Fight::Rebirth(_)
                    | Fight::CracklerVortex(_)
                    | Fight::GraveDanger(_)
                    | Fight::RoomDeaths(_)
                    | Fight::SecretLibrary(_)
                    | Fight::WardWaves(_)
                    | Fight::Sequence(_)
                    | Fight::Timed(_)
                    | Fight::OpposedForces(_)
            ) {
                return true;
            }
            match phase.fight.victors(runtime, &phase.participants) {
                Ok(Some(_)) => {
                    // Credit was captured in the lethal turn. Release the lever
                    // only after exact terminal decorations retire; tick retries failures.
                    let Fight::Cults(fight) = &mut phase.fight else {
                        return !phase.clear_fire();
                    };
                    fight
                        .advance(runtime, |runtime, at| placement(&phase.cells, runtime, at))
                        .is_err()
                }
                Ok(None) => phase
                    .frozen
                    .as_ref()
                    .is_none_or(|(actor, _)| runtime.retains_corpse_projection(*actor)),
                Err(_) => false,
            }
        });
        if active.len() >= MAX_ENCOUNTERS
            || active.iter().any(|p| {
                p.key == key
                    || ((p.room.sequence.is_some() || room.sequence.is_some())
                        && p.room.room_min.floor == room.room_min.floor
                        && p.room.room_min.x <= room.room_max.x
                        && room.room_min.x <= p.room.room_max.x
                        && p.room.room_min.y <= room.room_max.y
                        && room.room_min.y <= p.room.room_max.y)
            })
        {
            return Err(CarrierError::PlanConflict);
        }
        active
            .try_reserve(1)
            .map_err(|_| CarrierError::AllocationFailed)?;
        Ok(active)
    }

    pub fn has_passive_actor(&self, actor: ExactActorRef) -> bool {
        self.active.lock().is_ok_and(|active| {
            active.iter().any(
                |phase| matches!(&phase.fight, Fight::OpposedForces(fight) if fight.passive(actor)),
            )
        })
    }

    /// Whether the boss forms of the lever `key` still have a live or a due form.
    pub fn boss_forms_run(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        key: u64,
    ) -> bool {
        self.active.lock().is_ok_and(|active| {
            active.iter().any(|phase| {
                phase.key == key
                    && matches!(phase.fight, Fight::BossForms { .. })
                    && (phase.fight.is_current(runtime) || phase.fight.awaits_kill_record(states))
            })
        })
    }

    pub fn reserve_boss_forms<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
        key: u64,
    ) -> Result<std::sync::MutexGuard<'a, Vec<ActivePhase>>, CarrierError> {
        let mut active = self.active.lock().map_err(|_| CarrierError::PlanConflict)?;
        if active.len() >= MAX_ENCOUNTERS
            || active
                .iter()
                .any(|phase| phase.key == key && phase.fight.is_current(runtime))
        {
            return Err(CarrierError::PlanConflict);
        }
        active
            .try_reserve(1)
            .map_err(|_| CarrierError::AllocationFailed)?;
        Ok(active)
    }

    pub fn note_projected_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        now_us: u64,
    ) -> Option<ExactActorRef> {
        let mut active = self.active.lock().ok()?;
        let mut linked = None;
        for phase in active.iter_mut().filter(|p| p.fight.contains(actor)) {
            if let Fight::BossForms {
                actor: current,
                next,
            } = &mut phase.fight
            {
                let Ok((_, at)) = runtime.borrow_combat_death().projected_death(actor) else {
                    continue;
                };
                *current = None;
                if !super::quest_callbacks::room_contains(&phase.room, at)
                    || !placement(&phase.cells, runtime, at)
                {
                    continue;
                }
                let Some(form) = phase
                    .room
                    .group_lease
                    .as_ref()
                    .and_then(|group| group.boss_forms.get(*next))
                else {
                    continue;
                };
                if let Ok(policy) = runtime.companion_policy(form)
                    && let Ok(spawned) = runtime.commit_quest_creature_spawn(&[(
                        form.as_str(),
                        policy.maximum_health,
                        at,
                    )])
                {
                    *current = spawned.first().copied();
                    *next += 1;
                }
                continue;
            }
            if phase.fight.projected_death(runtime, actor, now_us).is_err() {
                continue;
            }
            match &mut phase.fight {
                Fight::Cults(fight) => {
                    let _ =
                        fight.advance(runtime, |runtime, at| placement(&phase.cells, runtime, at));
                }
                Fight::RoomDeaths(fight) if !fight.is_terminal(actor) => {
                    match fight.apply_linked_death(runtime, now_us) {
                        Ok(target) => linked = target,
                        Err(error) => super::operator_event(&format!(
                            "encounter_linked_death_refused reason={error:?}"
                        )),
                    }
                }
                Fight::Rebirth(fight) if !fight.is_boss(actor) => {
                    let _ = fight.advance(runtime, &phase.room, &phase.cells, now_us);
                }
                _ => {}
            }
        }
        // Keep terminal admission credit until the same lethal turn captures it.
        // The next reservation releases a completed lever key independently of
        // corpse lifetime, after this synchronous death publication finishes.
        linked
    }

    pub fn room_source(
        &self,
        runtime: &ChannelRuntimeV1,
        death: crate::foundation::CreatureDeathOccurrenceKey,
    ) -> Option<String> {
        self.active.lock().ok()?.iter().find_map(|phase| {
            if let Fight::SecretLibrary(fight) = &phase.fight {
                return fight.victory_source(runtime, death).map(str::to_owned);
            }
            let (victory, source) = match &phase.fight {
                Fight::RoomDeaths(fight) => (fight.victory(), &fight.source),
                Fight::BossRoom(fight) => (fight.victory, &fight.source),
                _ => return None,
            };
            (victory == Some(death) && phase.fight.is_current(runtime)).then(|| source.clone())
        })
    }

    pub fn retire_empty_cradle(&self, runtime: &mut ChannelRuntimeV1, states: &ChannelSpellStates) {
        let Ok(mut active) = self.active.lock() else {
            return;
        };
        active.retain_mut(|phase| {
            let Fight::Cradle(fight) = &mut phase.fight else {
                return true;
            };
            if !fight.is_current(runtime) {
                return !phase.clear_terrain();
            }
            if runtime.positioned_melee_player_rows().is_ok_and(|actors| {
                !actors.iter().any(|(actor, at, session)| {
                    session.is_some()
                        && !states.is_dead(*actor)
                        && super::quest_callbacks::room_contains(&phase.room, at.position())
                })
            }) {
                return cradle::facts(&phase.cells)
                    .and_then(|map| fight.clear(runtime, map, phase.key))
                    .is_err();
            }
            true
        });
    }

    pub fn creature_step(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &crate::map::facts::BundleFacts,
        actor: ExactActorRef,
        at: MovementLocalPosition,
        now: u64,
    ) {
        let Ok(mut active) = self.active.lock() else {
            return;
        };
        for phase in active.iter_mut() {
            if let Fight::Cradle(fight) = &mut phase.fight {
                fight.step(runtime, map, phase.key, actor, at, now);
            }
        }
    }

    pub fn cradle_reward_participant(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        actor: &super::kill_reward::FrozenBossParticipant,
    ) -> bool {
        let Ok(active) = self.active.lock() else {
            return false;
        };
        let Some(phase) = active
            .iter()
            .find(|p| matches!(&p.fight, Fight::Cradle(fight) if fight.contains_terminal(target)))
        else {
            return runtime.encounter_damage_rule(target).is_none();
        };
        phase
            .fight
            .victors(runtime, &phase.participants)
            .ok()
            .flatten()
            .is_some_and(|roster| {
                roster.iter().any(|&(member, session)| {
                    session == actor.session
                        && runtime
                            .bound_attacker_lease(member, session)
                            .is_ok_and(|lease| {
                                lease.character_id() == actor.character
                                    && lease.generation() == actor.lease_generation
                            })
                })
            })
    }

    pub fn has_terminal(&self, runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> bool {
        self.active.lock().is_ok_and(|active| {
            active.iter().any(|phase| {
                phase.fight.contains_terminal(actor)
                    && (matches!(phase.fight, Fight::Sequence(_))
                        || phase
                            .fight
                            .victors(runtime, &phase.participants)
                            .is_ok_and(|victors| victors.is_some()))
            })
        })
    }

    pub fn answer_oberon(
        &self,
        runtime: &mut ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
        words: &str,
    ) {
        if let Ok(mut active) = self.active.lock() {
            for phase in active.iter_mut() {
                if let Fight::SecretLibrary(fight) = &mut phase.fight
                    && fight.answer_oberon(runtime, player, session, words) == Ok(true)
                {
                    break;
                }
            }
        }
    }

    pub fn library_desk_waits(
        &self,
        runtime: &ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        self.active.lock().is_ok_and(|active| {
            active.iter().any(|phase| {
                matches!(&phase.fight, Fight::SecretLibrary(fight)
                    if fight.desk_waits(runtime, player, session, position))
            })
        })
    }

    pub fn use_library_desk(
        &self,
        applying: bool,
        runtime: &ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        self.active.lock().is_ok_and(|mut active| {
            active.iter_mut().any(|phase| {
                let Fight::SecretLibrary(fight) = &mut phase.fight else {
                    return false;
                };
                fight.use_desk(runtime, player, session, position, applying)
            })
        })
    }

    pub fn library_terminal_roster(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Option<Vec<(ExactActorRef, GameSessionId)>> {
        let active = self.active.lock().ok()?;
        active.iter().find_map(|phase| {
            let Fight::SecretLibrary(fight) = &phase.fight else {
                return None;
            };
            if !fight.contains_terminal(actor) {
                return None;
            }
            fight.victors(runtime).ok()?.map(<[_]>::to_vec)
        })
    }

    pub fn finish_sequence_death(
        &self,
        actor: ExactActorRef,
        death: crate::foundation::CreatureDeathOccurrenceKey,
        settled: bool,
    ) {
        if let Ok(mut active) = self.active.lock() {
            for phase in active
                .iter_mut()
                .filter(|phase| phase.fight.contains_terminal(actor))
            {
                if let Fight::Sequence(fight) = &mut phase.fight {
                    fight.finish_death(death, settled);
                    if !settled {
                        phase.frozen = None;
                    }
                }
            }
        }
    }

    pub fn capture_terminal(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        entry: &mut PendingKillSettlement,
    ) {
        let Ok(mut active) = self.active.lock() else {
            return;
        };
        let target = entry.target;
        if let Some(phase) = active
            .iter_mut()
            .find(|p| p.fight.contains_terminal(target))
        {
            if let Fight::Sequence(fight) = &mut phase.fight {
                if let Some((defender, recipients)) = &phase.frozen {
                    if *defender == entry.target {
                        grizzly_kills::capture_sequence_native_credit(entry, recipients.clone());
                    }
                } else if let Some(recipients) = fight.capture(runtime, states, &phase.room, entry)
                {
                    phase.frozen = Some((entry.target, recipients.clone()));
                    grizzly_kills::capture_sequence_native_credit(entry, recipients);
                }
                return;
            }
            if matches!(phase.fight, Fight::WardWaves(_)) {
                let won = phase
                    .fight
                    .victors(runtime, &phase.participants)
                    .is_ok_and(|victors| victors.is_some());
                if let Some(frozen) = &mut entry.grizzly {
                    std::sync::Arc::make_mut(frozen).native.retain(|recipient| {
                        won && phase
                            .participants
                            .contains(&(recipient.actor, recipient.session))
                    });
                }
                return;
            }
            if let Fight::CracklerVortex(fight) = &mut phase.fight {
                // The source death rule credits the room; only one death keeps it.
                if let Some(transition) = fight.withheld_transition(target, &entry.creature)
                    && let Some(frozen) = &mut entry.grizzly
                {
                    std::sync::Arc::make_mut(frozen)
                        .native
                        .retain(|recipient| recipient.death.transition != transition);
                }
                return;
            }
            if let Fight::BossRoom(fight) = &mut phase.fight {
                // Quest credit stays with the native kill objectives of this creature.
                let [min, max] = [phase.room.room_min, phase.room.room_max];
                let present: Vec<_> = runtime
                    .positioned_melee_player_rows()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|(actor, at, _)| {
                        !states.is_dead(*actor) && boss_room::between(at.position(), min, max)
                    })
                    .filter_map(|(actor, _, session)| Some((actor, session?)))
                    .collect();
                // A phase settlement belongs only to the winning death. Keep the
                // creature's ordinary native objectives alongside the room credit.
                if !phase.credits.is_empty() && fight.victory == Some(entry.facts.death) {
                    let recipients = grizzly_kills::freeze_encounter_credit(
                        runtime,
                        states,
                        &entry.creature,
                        &phase.credits,
                        &entry.damage_shares,
                        None,
                    );
                    for recipient in recipients {
                        if present.contains(&(recipient.actor, recipient.session)) {
                            let frozen = std::sync::Arc::make_mut(
                                entry.grizzly.get_or_insert_with(Default::default),
                            );
                            if !frozen.native.contains(&recipient) {
                                frozen.native.push(recipient);
                            }
                        }
                    }
                }
                let owed = fight.kill_charges(target, &entry.damage_shares, &present);
                for charge in owed {
                    self.keep_kill_charge(charge);
                }
                return;
            }
            // Court Warlock uses the source room-player recipient rule already
            // captured by quest_batch3_c, including non-damaging participants.
            if matches!(
                phase.fight,
                Fight::CourtWarlock(_)
                    | Fight::KingZelos(_)
                    | Fight::GraveDanger(_)
                    | Fight::RoomDeaths(_)
                    | Fight::SecretLibrary(_)
            ) {
                return;
            }
            if phase
                .fight
                .victors(runtime, &phase.participants)
                .ok()
                .flatten()
                .is_none()
            {
                return;
            }
            if phase.frozen.is_none() && matches!(phase.fight, Fight::Timed(_)) {
                phase.credits.retain(|credit| {
                    runtime.read_actor_position(credit.actor).is_ok_and(|at| {
                        super::quest_callbacks::room_contains(&phase.room, at.position())
                    })
                });
            }
            let (_, recipients) = phase.frozen.get_or_insert_with(|| {
                (
                    entry.target,
                    if matches!(phase.fight, Fight::OpposedForces(_)) {
                        grizzly_kills::freeze_opposed_forces_credit(
                            runtime,
                            states,
                            &phase.room,
                            &phase.credits,
                            entry,
                        )
                    } else if matches!(phase.fight, Fight::Waves(_)) {
                        grizzly_kills::freeze_reward_room_credit(
                            runtime,
                            states,
                            entry,
                            &phase.credits,
                        )
                    } else {
                        grizzly_kills::freeze_encounter_credit(
                            runtime,
                            states,
                            &entry.creature,
                            &phase.credits,
                            &entry.damage_shares,
                            matches!(phase.fight, Fight::Arbaziloth(_))
                                .then_some(entry.facts.death),
                        )
                    },
                )
            });
            if !matches!(phase.fight, Fight::Waves(_)) || !recipients.is_empty() {
                grizzly_kills::replace_encounter_native_credit(entry, recipients.clone());
            }
        }
    }
}

pub fn placement(
    cells: &crate::content::NativeEntryMovementCells,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return false;
    };
    let (Ok(x), Ok(y), Ok(floor)) = (
        u16::try_from(at.x),
        u16::try_from(at.y),
        i8::try_from(at.floor),
    ) else {
        return false;
    };
    let Some(floor) = floor.checked_neg() else {
        return false;
    };
    let map = index.map();
    cells.scope().world_id == runtime.content_pin().world_id()
        && cells.scope().generation_digest == runtime.content_pin().server_artifact_digest()
        && cells.index().lookup(
            cells.scope(),
            crate::content::LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        ) == Ok(crate::content::CollisionClass::Walkable)
        && !map.facts.quest_callback_blocked(
            map.overlay.base(),
            crate::map::overlay::TilePos { x, y, floor },
            false,
        )
}

impl ActivePhase {
    pub fn retire_abandoned_arbaziloth(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        now_us: u64,
    ) -> Result<bool, CarrierError> {
        let (Fight::Arbaziloth(fight), Some(deadline)) = (&self.fight, self.arbaziloth_deadline)
        else {
            return Ok(false);
        };
        match fight.victors(runtime) {
            Ok(None) => {}
            // Let the normal registry cleanup release a won or stale phase.
            Ok(Some(_)) | Err(CarrierError::ContentPinWorldMismatch) => return Ok(false),
            Err(error) => return Err(error),
        }
        if !fight.is_current(runtime) {
            fight.retire(runtime)?;
            return self
                .clear_fire()
                .then_some(true)
                .ok_or(CarrierError::PlanConflict);
        }
        if now_us < deadline
            && self.participants.iter().any(|&(actor, session)| {
                !states.is_dead(actor)
                    // The session owner arbitrates resume against durable grace
                    // expiry before removing this exact slot. Until then, a retained
                    // loss mark may already have a committed reconnect behind it.
                    && runtime.player_control_facts(actor, session).is_ok()
                    && runtime.read_actor_position(actor).is_ok_and(|at| {
                        super::quest_callbacks::room_contains(&self.room, at.position())
                    })
            })
        {
            return Ok(false);
        }

        let players: Vec<_> = runtime
            .positioned_melee_player_rows()?
            .into_iter()
            .filter(|(_, at, session)| {
                session.is_some()
                    && super::quest_callbacks::room_contains(&self.room, at.position())
            })
            .collect();
        if !players.is_empty() {
            let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                self.cells.index()
            else {
                return Err(CarrierError::PlanConflict);
            };
            let closed = crate::map::floor::BundleDoors(&index.map().facts);
            // Crystal 201189f8 arbaziloth_lever.lua, exit.
            let exit = MovementLocalPosition {
                x: PHASES.arbaziloth_exit.0,
                y: PHASES.arbaziloth_exit.1,
                floor: PHASES.arbaziloth_exit.2,
            };
            let proofs = players
                .into_iter()
                .map(|(actor, expected, session)| {
                    crate::map::floor::prepare_quest_encounter_ejection(
                        runtime,
                        &self.cells,
                        actor,
                        session.ok_or(CarrierError::PlanConflict)?,
                        expected,
                        exit,
                        &closed,
                    )
                    .map_err(|_| CarrierError::PlanConflict)
                })
                .collect::<Result<Vec<_>, _>>()?;
            runtime.commit_quest_relocation(proofs, || true)?;
        }
        fight.retire(runtime)?;
        if !self.clear_fire() {
            return Err(CarrierError::PlanConflict);
        }
        Ok(true)
    }

    pub fn clear_terrain(&mut self) -> bool {
        if let Fight::Cradle(fight) = &mut self.fight {
            return cradle::facts(&self.cells)
                .and_then(|map| fight.clear_terrain(map, self.key))
                .is_ok();
        }
        self.clear_fire()
    }

    fn clear_fire(&mut self) -> bool {
        let Some(fire) = self.fire else { return true };
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            self.cells.index()
        else {
            return false;
        };
        if !index
            .map()
            .facts
            .project_arbaziloth_fire(self.key, fire, true)
        {
            return false;
        }
        self.fire = None;
        true
    }

    pub fn pending_fire_due_us(&self, runtime: &ChannelRuntimeV1) -> Option<u64> {
        let Fight::Arbaziloth(fight) = &self.fight else {
            return None;
        };
        if self.fire.is_some() {
            return None;
        }
        let shields = runtime.arbaziloth_shields(fight.normal_boss()?)?;
        shields.fire_due_ms().map(|due| due.saturating_mul(1_000))
    }

    pub fn tick_fire(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_ms: u64,
    ) -> Result<(), CarrierError> {
        use crate::map::overlay::TilePos;
        let Fight::Arbaziloth(fight) = &self.fight else {
            return Ok(());
        };
        let Some(boss) = fight.normal_boss() else {
            return Ok(());
        };
        let Some(due) = runtime
            .arbaziloth_shields(boss)
            .and_then(|shields| shields.fire_due_ms())
        else {
            return Ok(());
        };
        let position = runtime.read_actor_position(boss)?.position();
        if let Some(fire) = self.fire {
            let on_fire = position.x == i32::from(fire.x)
                && position.y == i32::from(fire.y)
                && position.floor == -i16::from(fire.floor);
            if on_fire
                && let Some(shields) = runtime.arbaziloth_shields_mut(boss)
                && self.clear_fire()
            {
                shields.step_on_fire();
            }
            return Ok(());
        }

        if now_ms < due {
            return Ok(());
        }

        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            self.cells.index()
        else {
            return Err(CarrierError::PlanConflict);
        };
        let map = index.map();
        // Crystal 201189f8 arbaziloth_fight.lua: bounded random search of walkable arena tiles.
        let candidates: Vec<_> = (PHASES.arena_x[0]..=PHASES.arena_x[1])
            .flat_map(|x| {
                (PHASES.arena_y[0]..=PHASES.arena_y[1]).map(move |y| TilePos {
                    x,
                    y,
                    floor: PHASES.arena_floor,
                })
            })
            .filter(|at| {
                let candidate = MovementLocalPosition {
                    x: i32::from(at.x),
                    y: i32::from(at.y),
                    floor: -i16::from(PHASES.arena_floor),
                };
                candidate != position
                    && placement(&self.cells, runtime, candidate)
                    && map.floors.teleport(*at).is_none()
            })
            .collect();
        let count = i64::try_from(candidates.len()).map_err(|_| CarrierError::PlanConflict)?;
        if count == 0 {
            return Err(CarrierError::PlanConflict);
        }
        use oteryn_simulation_determinism::{
            DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
        };
        let mut occurrence = [0; 16];
        occurrence[..8].copy_from_slice(&self.key.to_be_bytes());
        occurrence[8..].copy_from_slice(&now_ms.to_be_bytes());
        let draw = deterministic_decision_u64(
            &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
            DecisionOccurrenceId::from_bytes(occurrence),
            "arbaziloth.arena_fire",
            0,
        )
        .map_err(|_| CarrierError::PlanConflict)?;
        let selected = crate::spell::uniform_draw(draw, 0, count - 1);
        let fire = candidates[usize::try_from(selected).map_err(|_| CarrierError::PlanConflict)?];
        if !map.facts.project_arbaziloth_fire(self.key, fire, false) {
            return Err(CarrierError::PlanConflict);
        }
        self.fire = Some(fire);
        Ok(())
    }
}

pub fn eject(
    runtime: &mut ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    players: Vec<(
        ExactActorRef,
        crate::foundation::MovementPositionSnapshot,
        Option<GameSessionId>,
    )>,
    exit: oteryn_gameplay_quests::quest::world_callbacks::Position,
) -> Result<(), CarrierError> {
    if players.is_empty() {
        return Ok(());
    }
    eject_room(runtime, cells, players, opposed_forces::local(exit))
}

pub fn eject_room(
    runtime: &mut ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    players: Vec<(
        ExactActorRef,
        crate::foundation::MovementPositionSnapshot,
        Option<GameSessionId>,
    )>,
    destination: MovementLocalPosition,
) -> Result<(), CarrierError> {
    if players.is_empty() {
        return Ok(());
    }
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err(CarrierError::PlanConflict);
    };
    let closed = crate::map::floor::BundleDoors(&index.map().facts);
    let mut proofs = Vec::new();
    for (actor, expected, session) in players {
        let session = session.ok_or(CarrierError::PlanConflict)?;
        proofs.push(
            crate::map::floor::prepare_quest_encounter_ejection(
                runtime,
                cells,
                actor,
                session,
                expected,
                destination,
                &closed,
            )
            .map_err(|_| CarrierError::PlanConflict)?,
        );
    }
    runtime.commit_quest_relocation(proofs, || true)?;
    Ok(())
}

impl Registry {
    pub fn interact(
        &self,
        runtime: &mut ChannelRuntimeV1,
        player: (ExactActorRef, GameSessionId),
        interaction: (EncounterPhase, Action),
        now: u64,
        publish: bool,
    ) -> bool {
        let Ok(mut active) = self.active.lock() else {
            return false;
        };
        let Ok(at) = runtime.read_actor_position(player.0) else {
            return false;
        };
        active.iter_mut().any(|phase| {
            let Fight::Interactions(fight) = &mut phase.fight else {
                return false;
            };
            phase.room.phase.as_ref() == Some(&interaction.0)
                && super::quest_callbacks::room_contains(&phase.room, at.position())
                && fight.allows(runtime, player, interaction.1, now)
                && (!publish || fight.apply(runtime, player, interaction.1, now).is_ok())
        })
    }
}
