//! Source parties are the players standing on the exact staging tiles, not a social-party id.
use super::super::grizzly_kills::{KosheiVisitClaim, PreparedEncounter};
use super::{
    scheduler::{QuestScheduler, add_event_deadline},
    *,
};
use crate::content::{CollisionClass, LogicalCell};
use crate::map::{facts::QuestCallbackProjection, view::EntryFacts};
use oteryn_gameplay_encounters::bosses::boreth::native_death::BorethCarrierExt;
use oteryn_gameplay_entities::carrier::encounter_access::{
    EncounterDefenders, EncounterSpawnReservation, ReservedQuestEncounter,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY;
use oteryn_gameplay_quests::quest::world_callbacks::ActorRelativeSpawn;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossBegin;
use oteryn_gameplay_quests::quest::world_callbacks::{ClearedEncounterWave, EncounterDeployment};
use std::sync::Arc;

mod cannon_window;
pub(in crate::gameplay_transport) mod escape_sources;
mod fight_item;
mod mimar;
mod mimar_souls;
mod moonsnow;
mod occupied;
pub(super) mod thalassara_access;
mod timira_waves;

use oteryn_gameplay_quests::quest::world_callbacks::cradle::KEY as CRADLE_BATTLE_LEVER;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EncounterAccess<'a> {
    pirate_lower_deck: &'a str,
    boreth: &'a str,
    oberon: &'a str,
    killing_bosses: &'a str,
    library_stage: &'a str,
    monument_open: &'a str,
    library_access: &'a str,
    finale: &'a str,
    crackler_reply: &'a str,
    sanctum_reply: &'a str,
    maior: [i64; 2],
    phosphorus: [i64; 2],
    timira: [i64; 2],
    minimum_kills: i64,
    minimum_stage: i64,
    defeated: Vec<&'a str>,
    completed: i64,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
static ACCESS: std::sync::LazyLock<EncounterAccess<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/encounter-access.json"
    ))
    .expect("invalid embedded encounter-access")
});

#[test]
fn loads_encounter_access() {
    assert!(
        [ACCESS.maior, ACCESS.phosphorus, ACCESS.timira]
            .iter()
            .all(|[min, max]| min <= max)
            && !ACCESS.defeated.is_empty()
    );
}

pub(super) struct PreparedPhase {
    phase: Option<super::super::encounter_phases::ActivePhase>,
    actors: Vec<ExactActorRef>,
    roster: Option<EncounterDefenders>,
    moonsnow: Option<moonsnow::Attempt>,
    mimar: Option<mimar::Attempt>,
    maior: Option<super::maior::Attempt>,
    timira: Option<super::timira::Ending>,
    access: Option<thalassara_access::Access>,
    phosphorus: Option<super::phosphorus::Trial>,
}

type EncounterPlayer = (ExactActorRef, GameSessionId, MovementPositionSnapshot);
type EncounterCensus = [(
    ExactActorRef,
    MovementPositionSnapshot,
    Option<GameSessionId>,
)];

pub(super) struct ReservedEncounter {
    pub(super) slots: EncounterSpawnReservation,
    players: Vec<EncounterPlayer>,
}

impl ReservedEncounter {
    /// The owner and every relocated member of a reserved deployment.
    pub(super) fn participant_sessions(&self, owner: GameSessionId) -> Vec<GameSessionId> {
        let mut sessions = vec![owner];
        for (_, session, _) in &self.players {
            if !sessions.contains(session) {
                sessions.push(*session);
            }
        }
        sessions
    }
}

enum PaidEncounter<'a> {
    Reserve(&'a mut Option<ReservedEncounter>),
    Hold(&'a mut Option<ReservedSourceBoss>),
    Publish {
        players: &'a [EncounterPlayer],
        actors: Option<&'a [ExactActorRef]>,
        lever: &'a mut Option<crate::map::facts::SourceBossLeverProjection>,
    },
}

pub(super) fn koshei_defender(
    runtime: &ChannelRuntimeV1,
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    census: &EncounterCensus,
) -> Result<ExactActorRef, UseDisposition> {
    let [monster] = encounter.monsters.as_slice() else {
        return Err(UseDisposition::Rejected);
    };
    let mut defenders = census.iter().filter_map(|(actor, pos, session)| {
        (session.is_none()
            && room_contains(encounter, pos.position())
            && runtime.matches_live_creature_identity(*actor, monster.creature.as_bytes())
            && runtime.creature_spawn_cell(*actor) == Some(local(monster.position)))
        .then_some(*actor)
    });
    let defender = defenders.next().ok_or(UseDisposition::Occupied)?;
    if defenders.next().is_some() {
        return Err(UseDisposition::Occupied);
    }
    Ok(defender)
}

pub(super) struct ReservedSourceBoss {
    pub(super) native: ReservedQuestEncounter,
    pub(super) players: Vec<EncounterPlayer>,
}

pub(in crate::gameplay_transport) fn room_contains(
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    at: MovementLocalPosition,
) -> bool {
    encounter
        .areas()
        .any(|[min, max]| bounds_contain(min, max, at))
}

fn bounds_contain(
    min: oteryn_gameplay_quests::quest::world_callbacks::Position,
    max: oteryn_gameplay_quests::quest::world_callbacks::Position,
    at: MovementLocalPosition,
) -> bool {
    at.floor == -i16::from(min.floor)
        && (i32::from(min.x)..=i32::from(max.x)).contains(&at.x)
        && (i32::from(min.y)..=i32::from(max.y)).contains(&at.y)
}

tokio::task_local! {
    pub(super) static STEP_ORIGIN: Option<MovementLocalPosition>;
}

type EncounterScope = (
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
);

struct RoomReturn {
    exit: MovementLocalPosition,
    entrant: (ExactActorRef, GameSessionId),
    party: Vec<(ExactActorRef, GameSessionId, u64)>,
    lease_generation: u64,
    scope: EncounterScope,
}

struct EncounterVisit {
    abandonment_scope: Option<EncounterScope>,
    room: oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    participants: Vec<(ExactActorRef, GameSessionId)>,
    creatures: Vec<ExactActorRef>,
    native_claim: Option<Arc<KosheiVisitClaim>>,
    moonsnow: Option<moonsnow::Attempt>,
    mimar: Option<mimar::Attempt>,
    timira_wave: Option<timira_waves::Wave>,
    access: Option<thalassara_access::Access>,
    phosphorus: bool,
    lease: Option<RoomLease>,
    recovery: Option<VisitRecovery>,
    follow_up: Option<ClearedEncounterWave>,
    defeated: Vec<ExactActorRef>,
}

#[derive(Clone, Copy)]
struct RoomLease {
    source: u64,
    deadline: u64,
    scope: EncounterScope,
    content: [u8; 32],
}

/// What a cleared deployment visit did with its follow-up wave.
#[derive(Debug)]
enum FollowUpStart {
    /// No wave remains: none was pending or nobody is left to carry it.
    Done,
    /// A spawn tile or a member move is unavailable now; the wave stays pending.
    Waiting,
    Started(
        Vec<(ExactActorRef, GameSessionId, MovementPositionSnapshot)>,
        Vec<MovementPositionSnapshot>,
    ),
}

impl EncounterVisit {
    fn follow_up_due(&self) -> bool {
        self.follow_up.is_some()
            && !self.creatures.is_empty()
            && self.defeated.len() == self.creatures.len()
    }
}

/// Start the follow-up wave of a cleared visit. `member` returns `None` for a
/// participant that cannot be carried (dead) and its PZ lock otherwise.
fn start_follow_up_wave(
    runtime: &mut ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    doors: &dyn crate::map::floor::CellBlocker,
    tile_blocked: impl Fn(Position) -> bool,
    member: impl Fn(ExactActorRef, GameSessionId) -> Option<bool>,
    visit: &mut EncounterVisit,
) -> FollowUpStart {
    let Some(wave) = visit.follow_up.as_ref() else {
        return FollowUpStart::Done;
    };
    let Ok(census) = runtime.positioned_melee_census() else {
        return FollowUpStart::Waiting;
    };
    let mut players = Vec::new();
    let mut proofs = Vec::new();
    for &(actor, from, session) in &census {
        let Some(session) = session else { continue };
        if !room_contains(&visit.room, from.position()) {
            continue;
        }
        let Some(blocked) = member(actor, session) else {
            continue;
        };
        let Ok(proof) = crate::map::floor::prepare_quest_encounter_member(
            runtime,
            cells,
            actor,
            session,
            from,
            local(wave.destination),
            blocked,
            doors,
            true,
        ) else {
            return FollowUpStart::Waiting;
        };
        players.push((actor, session, from));
        proofs.push(proof);
    }
    if players.is_empty() {
        visit.follow_up = None;
        return FollowUpStart::Done;
    }
    let mut monsters = Vec::with_capacity(wave.monsters.len());
    for monster in &wave.monsters {
        let at = local(monster.position);
        if cells.index().lookup(
            cells.scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        ) != Ok(CollisionClass::Walkable)
            || tile_blocked(monster.position)
            || census
                .iter()
                .any(|(_, snapshot, _)| snapshot.position() == at)
        {
            return FollowUpStart::Waiting;
        }
        let Ok(policy) = runtime.companion_policy(&monster.creature) else {
            return FollowUpStart::Waiting;
        };
        monsters.push((monster.creature.as_str(), policy.maximum_health, at));
    }
    let Ok((snapshots, actors)) = runtime.commit_quest_encounter_with_phase(
        proofs,
        &monsters,
        |_, actors| Ok(actors.to_vec()),
        || true,
    ) else {
        return FollowUpStart::Waiting;
    };
    visit.room.room_min.floor = wave.destination.floor;
    visit.room.room_max.floor = wave.destination.floor;
    visit.participants = players
        .iter()
        .map(|(actor, session, _)| (*actor, *session))
        .collect();
    visit.creatures = actors;
    visit.follow_up = None;
    visit.defeated.clear();
    FollowUpStart::Started(players, snapshots)
}

struct VisitRecovery {
    source: String,
    quest: String,
    due_us: u64,
    defeated: bool,
    return_to: MovementLocalPosition,
}

/// How soon a visit that waits for an open cannon load looks again.
const OPEN_LOAD_US: u64 = 250_000;

struct ReturningVisit {
    visit: EncounterVisit,
    timer: RoomReturn,
}

#[derive(Default)]
pub(super) struct EncounterVisits {
    live: Vec<EncounterVisit>,
    returns: QuestScheduler<ReturningVisit>,
}

impl EncounterVisits {
    fn iter(&self) -> impl Iterator<Item = &EncounterVisit> {
        self.live
            .iter()
            .chain(self.returns.iter().map(|pending| &pending.visit))
    }

    pub(super) fn next_due_us(&self) -> Option<u64> {
        self.returns
            .next_due_us()
            .into_iter()
            .chain(
                self.returns
                    .iter()
                    .filter_map(|entry| entry.visit.mimar.as_ref()?.next_due_us()),
            )
            .chain(self.returns.iter().filter_map(|entry| {
                entry
                    .visit
                    .timira_wave
                    .as_ref()
                    .map(timira_waves::Wave::next_due)
            }))
            .chain(
                self.returns
                    .iter()
                    .filter_map(|entry| entry.visit.access.as_ref()?.next_due()),
            )
            .min()
    }

    pub(super) fn next_recovery_due_us(&self) -> Option<u64> {
        self.live
            .iter()
            .filter_map(|visit| visit.recovery.as_ref())
            .filter(|recovery| !recovery.defeated)
            .map(|recovery| recovery.due_us)
            .min()
    }

    fn expire_returns(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        owes_load: impl Fn(ExactActorRef) -> bool,
        mut eject: impl FnMut(&mut ChannelRuntimeV1, EncounterPlayer, MovementLocalPosition) -> bool,
    ) {
        let scope = runtime.encounter_owner_scope();
        self.returns.run_due(
            now,
            |pending| pending.timer.scope.0 != scope.0 || pending.timer.scope == scope,
            |deadline, pending| {
                // A taken Crystal still has to load its cannon, so the visit waits for it.
                if pending.timer.scope == scope
                    && let Some(attempt) = &mut pending.visit.mimar
                    && attempt.waits_for_loads(&owes_load)
                {
                    return Some(now.saturating_add(OPEN_LOAD_US));
                }
                (pending.timer.scope != scope || pending.expire(runtime, &mut eject))
                    .then_some(deadline)
            },
        );
    }
}

impl EncounterVisit {
    /// A group lease holds its room until the deadline, even after its defenders die.
    fn active_at(&self, runtime: &ChannelRuntimeV1, now: u64) -> bool {
        if let Some(lease) = self.lease {
            return now < lease.deadline
                && lease.scope == runtime.encounter_owner_scope()
                && lease.content == runtime.content_pin().server_artifact_digest();
        }
        self.active(runtime)
    }

    fn active(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.native_claim
            .as_ref()
            .is_none_or(|claim| claim.holds(runtime))
            && self
                .creatures
                .iter()
                .any(|actor| runtime.contains_live_creature(*actor))
    }

    fn contains_position(&self, at: MovementLocalPosition) -> bool {
        room_contains(&self.room, at)
            || (self.mimar.is_some() && mimar::upper_floor(at))
            || (self.phosphorus && super::phosphorus::admits_arena(at))
            || self
                .moonsnow
                .as_ref()
                .is_some_and(|attempt| attempt.contains_escape_corridor(at))
    }

    fn same_room(&self, encounter: &world_callbacks::Encounter) -> bool {
        self.room.room_min == encounter.room_min && self.room.room_max == encounter.room_max
    }

    fn remove_live_defenders(&mut self, runtime: &mut ChannelRuntimeV1) {
        self.creatures.retain(|actor| {
            runtime.contains_live_creature(*actor)
                && runtime.remove_encounter_actor(*actor).is_err()
        });
    }

    fn retain_after_departure(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> bool {
        let Some(scope) = self.abandonment_scope else {
            return true;
        };
        let current_scope = runtime.encounter_owner_scope();
        if scope.0 != current_scope.0 {
            return true;
        }
        // A living, positioned actor keeps the current visit during reconnect grace.
        if scope == current_scope
            && self.participants.iter().any(|(actor, _)| {
                !states.is_dead(*actor)
                    && runtime
                        .read_actor_position(*actor)
                        .is_ok_and(|at| self.contains_position(at.position()))
            })
        {
            return true;
        }
        self.remove_live_defenders(runtime);
        !self.creatures.is_empty()
    }
}

impl ReturningVisit {
    fn expire(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        eject: &mut impl FnMut(&mut ChannelRuntimeV1, EncounterPlayer, MovementLocalPosition) -> bool,
    ) -> bool {
        self.visit.remove_live_defenders(runtime);
        let Ok(census) = runtime.positioned_melee_census() else {
            return true;
        };
        let mut needs_retry = !self.visit.creatures.is_empty();
        let entrants = if self.timer.party.is_empty() {
            vec![(
                self.timer.entrant.0,
                self.timer.entrant.1,
                self.timer.lease_generation,
            )]
        } else {
            self.timer.party.clone()
        };
        for (actor, session, lease_generation) in entrants {
            if let Some((_, before, _)) = census.iter().find(|(who, before, occupant)| {
                *who == actor
                    && *occupant == Some(session)
                    && self.visit.contains_position(before.position())
            }) {
                match runtime.present_player_lease(actor) {
                    Ok((current, lease))
                        if current == session && lease.generation() == lease_generation =>
                    {
                        needs_retry |= !eject(runtime, (actor, session, *before), self.timer.exit);
                    }
                    Ok(_) => {}
                    Err(_) => needs_retry = true,
                }
            }
        }
        needs_retry
    }
}

impl PendingCallbacks {
    pub(super) fn permits_thalassara_gate(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        callback: &str,
    ) -> bool {
        callback != thalassara_access::PORTAL
            || self.encounters.lock().is_ok_and(|visits| {
                visits.returns.iter().any(|pending| {
                    pending.timer.scope == runtime.encounter_owner_scope()
                        && pending.visit.participants.contains(&(actor, session))
                        && pending
                            .visit
                            .access
                            .as_ref()
                            .is_some_and(thalassara_access::Access::opened)
                })
            })
    }

    fn boss_room_occupied(
        &self,
        runtime: &ChannelRuntimeV1,
        encounter: &world_callbacks::Encounter,
        census: &EncounterCensus,
        entrant: (ExactActorRef, GameSessionId, Option<MovementLocalPosition>),
    ) -> bool {
        let (actor, session, personal_entry) = entrant;
        census.iter().any(|(who, pos, occupant_session)| {
            occupant_session.is_some()
                && match encounter.spectator_bounds {
                    Some([min, max]) => bounds_contain(min, max, pos.position()),
                    None => room_contains(encounter, pos.position()),
                }
                && !(Some(pos.position()) == personal_entry
                    && *who == actor
                    && *occupant_session == Some(session))
        }) || self.encounters.lock().map_or(true, |visits| {
            let scope = runtime.encounter_owner_scope();
            visits.returns.iter().any(|pending| {
                pending.timer.scope == scope
                    && pending.visit.same_room(encounter)
                    && pending.visit.active(runtime)
            })
        })
    }

    /// Called after the fenced temple placement and the matching vitals refill.
    /// A defender already killed keeps its existing settlement.
    pub(in crate::gameplay_transport) fn retire_respawned_koshei_visit(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.retire_koshei_visit(runtime, actor, session, None);
    }

    pub(in crate::gameplay_transport) fn retire_koshei_visit(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        moved_to: Option<MovementLocalPosition>,
    ) {
        let visits = self
            .encounters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for visit in visits.iter() {
            if let Some(claim) = &visit.native_claim
                && visit.participants.contains(&(actor, session))
                && moved_to.is_none_or(|at| !room_contains(&visit.room, at))
                && visit.active(runtime)
            {
                claim.retire(runtime, actor, session);
            }
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn has_encounter_victory(
        &self,
        runtime: &ChannelRuntimeV1,
        callback: &Callback,
        source: &str,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        self.states
            .quest_callbacks
            .encounters
            .lock()
            .is_ok_and(|visits| {
                visits.iter().any(|visit| {
                    visit.recovery.as_ref().is_some_and(|recovery| {
                        recovery.source == source
                            && recovery.quest == callback.quest
                            && (recovery.defeated
                                || visit
                                    .creatures
                                    .iter()
                                    .any(|&creature| runtime.retains_corpse_projection(creature)))
                    }) && visit.participants.as_slice() == [(actor, session)]
                        && room_contains(&visit.room, position)
                })
            })
    }

    pub(super) fn drain_encounter_recovery(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
    ) {
        let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
            return;
        };
        let now = self.owner_now().get();
        let closed = crate::map::floor::BundleDoors(&map.facts);
        visits.live.retain_mut(|visit| {
            let (Some(recovery), &[(actor, session)]) =
                (&mut visit.recovery, visit.participants.as_slice())
            else {
                return true;
            };
            let current = runtime.read_actor_position(actor).ok().filter(|position| {
                room_contains(&visit.room, position.position())
                    && runtime.player_control_facts(actor, session).is_ok()
                    && !states.is_dead(actor)
            });
            if let Some(before) = current {
                // Keep the exact victorious visit for the treasure STEP.
                recovery.defeated |= visit
                    .creatures
                    .iter()
                    .any(|&creature| runtime.retains_corpse_projection(creature));
                if recovery.defeated
                    || now < recovery.due_us
                    || !visit
                        .creatures
                        .iter()
                        .any(|&creature| runtime.contains_live_creature(creature))
                {
                    return true;
                }
                if !states.spell_idle(runtime, actor, session) {
                    return true;
                }
                let Some(state) = states.get_mut(runtime, actor, session) else {
                    return true;
                };
                let Some(next) = state.after_base_health_recovery() else {
                    return true;
                };
                let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
                    runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    before,
                    recovery.return_to,
                    &closed,
                ) else {
                    return true;
                };
                let Ok(after) = runtime.commit_source_step(proof) else {
                    return true;
                };
                // Both owners stay locked from proof through publication.
                *state = next;
                self.project_encounter_movements(
                    runtime,
                    states,
                    map,
                    vec![(actor, session, before)],
                    vec![after],
                );
                self.states.chat.push_quest_feedback(
                    session,
                    "Time expired. You were returned from the encounter.",
                );
            }
            for &creature in &visit.creatures {
                if runtime.contains_live_creature(creature)
                    && runtime.remove_encounter_actor(creature).is_err()
                {
                    return true;
                }
            }
            false
        });
    }

    /// Settle a native death inside a deployment visit; a cleared visit starts its follow-up wave.
    pub(in crate::gameplay_transport) async fn settle_quest_encounter_death(
        &self,
        target: ExactActorRef,
        creature: &str,
        position: MovementLocalPosition,
    ) -> bool {
        let boreth = creature == ACCESS.boreth;
        if !boreth
            && !self
                .states
                .quest_callbacks
                .encounters
                .lock()
                .is_ok_and(|visits| {
                    visits
                        .live
                        .iter()
                        .any(|visit| visit.follow_up.is_some() && visit.creatures.contains(&target))
                })
        {
            return true;
        }
        let mut runtime = self.runtime.lock().await;
        if boreth {
            let Ok(mut ledger) = self.states.quest_callbacks.boreth_deaths.lock() else {
                return false;
            };
            return runtime.commit_boreth_death(&mut ledger, target).is_ok();
        }
        let mut states = self.states.spell_states.lock().await;
        let (Ok(mut visits), Some(map)) = (
            self.states.quest_callbacks.encounters.lock(),
            self.bundle_map(),
        ) else {
            return true;
        };
        let Some(visit) = visits.live.iter_mut().find(|visit| {
            visit.follow_up.is_some()
                && visit.creatures.contains(&target)
                && room_contains(&visit.room, position)
        }) else {
            return true;
        };
        if !visit.defeated.contains(&target) {
            visit.defeated.push(target);
        }
        if visit.defeated.len() != visit.creatures.len() {
            return true;
        }
        let doors = crate::map::floor::BundleDoors(&map.facts);
        let now = self.owner_now();
        let start = start_follow_up_wave(
            &mut runtime,
            self.movement_cells(),
            &doors,
            |at| {
                map.facts
                    .quest_callback_blocked(map.overlay.base(), tile(at), false)
            },
            |actor, session| {
                (!states.is_dead(actor))
                    .then(|| super::super::pvp_live::pz_blocked(&states, actor, session, now))
            },
            visit,
        );
        drop(visits);
        // The death settles whatever the wave does: a wave that cannot start yet
        // stays pending and is retried by the encounter deadline drain, so it
        // never holds the ordered kill-reward head.
        if let FollowUpStart::Started(players, snapshots) = start {
            self.project_encounter_movements(&mut runtime, &mut states, map, players, snapshots);
        }
        true
    }

    /// Retry the follow-up waves of cleared deployment visits whose spawn was blocked.
    pub(super) fn retry_follow_up_waves(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
    ) {
        let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
            return;
        };
        let doors = crate::map::floor::BundleDoors(&map.facts);
        let now = self.owner_now();
        let mut started = Vec::new();
        for visit in visits.live.iter_mut().filter(|visit| visit.follow_up_due()) {
            if let FollowUpStart::Started(players, snapshots) = start_follow_up_wave(
                runtime,
                self.movement_cells(),
                &doors,
                |at| {
                    map.facts
                        .quest_callback_blocked(map.overlay.base(), tile(at), false)
                },
                |actor, session| {
                    (!states.is_dead(actor))
                        .then(|| super::super::pvp_live::pz_blocked(states, actor, session, now))
                },
                visit,
            ) {
                started.push((players, snapshots));
            }
        }
        drop(visits);
        for (players, snapshots) in started {
            self.project_encounter_movements(runtime, states, map, players, snapshots);
        }
    }

    pub(super) fn spawn_relative_quest_creature(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        spawn: &ActorRelativeSpawn,
    ) {
        let Some(at) = runtime
            .read_actor_position(actor)
            .ok()
            .and_then(|p| native(p.position()))
        else {
            return;
        };
        let Some(position) = spawn.resolve(Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        }) else {
            return;
        };
        let at = local(position);
        if self.movement_cells.index().lookup(
            self.movement_cells.scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        ) != Ok(CollisionClass::Walkable)
            || map
                .facts
                .quest_callback_blocked(map.overlay.base(), tile(position), false)
            || runtime.positioned_melee_census().map_or(true, |census| {
                census
                    .iter()
                    .any(|(_, position, _)| position.position() == at)
            })
        {
            return;
        }
        if let Ok(policy) = runtime.companion_policy(&spawn.creature) {
            // An occupied or unavailable destination consumes the single attempt.
            let _ = runtime.commit_quest_creature_spawn(&[(
                &spawn.creature,
                policy.maximum_health,
                at,
            )]);
        }
    }

    pub(in crate::gameplay_transport) fn encounter_blocks_channel_switch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        if self.states.grizzly_boss.has_pending(session) {
            return true;
        }
        let callbacks = &self.states.quest_callbacks;
        if callbacks.encounters.lock().map_or(true, |visits| {
            visits.iter().any(|visit| {
                visit.participants.contains(&(actor, session))
                    && visit.contains_position(position)
                    && visit.active_at(runtime, self.owner_now().get())
            })
        }) {
            return true;
        }
        if callbacks.shared_trials.lock().map_or(true, |trials| {
            trials.blocks_switch((actor, session), position)
        }) {
            return true;
        }
        self.bundle_map().is_some_and(|map| {
            let now = self.owner_now().get();
            callbacks.timed.lock().map_or(true, |visits| {
                visits.iter().any(|visit| {
                    visit.contains_participant(runtime, map, actor, session, position, now)
                })
            })
        })
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one owner turn binds party, native carrier, map and exact lever revision"
    )]
    pub(super) fn execute_quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        preflight: bool,
        cause: QuestCause,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        projection: Option<&QuestCallbackProjection>,
    ) -> UseDisposition {
        let entered = self.enter_quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            expected_revision,
            after,
            preflight,
            cause,
            reservation,
            projection,
        );
        if entered == UseDisposition::Occupied
            && let Some(words) = occupied::words(callback, |creature| {
                let policy = runtime.companion_policy(creature).ok()?;
                Some(policy.display_name.to_string())
            })
        {
            self.states.chat.push_quest_feedback(session, &words);
        }
        entered
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one owner turn binds party, native carrier, map and exact lever revision"
    )]
    fn enter_quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        preflight: bool,
        cause: QuestCause,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        projection: Option<&QuestCallbackProjection>,
    ) -> UseDisposition {
        if callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|row| row.group_lease.is_some())
        {
            self.expire_regional_visits(runtime, states, map);
        }
        let admit = |runtime: &mut ChannelRuntimeV1| {
            self.quest_encounter(
                runtime,
                states,
                actor,
                session,
                map,
                callback,
                key,
                expected_revision,
                after,
                preflight,
                cause,
                reservation,
                projection,
                None,
                None,
            )
        };
        let Some(encounter) = callback
            .effects
            .encounter
            .as_ref()
            .filter(|row| row.group_lease.is_some())
        else {
            return admit(runtime);
        };
        let now = self.owner_now().get();
        let Ok(visits) = self.states.quest_callbacks.encounters.lock() else {
            return UseDisposition::Rejected;
        };
        if visits.iter().any(|visit| {
            visit.active_at(runtime, now)
                && (visit.lease.is_some_and(|lease| lease.source == key)
                    || encounter.overlaps_room(&visit.room))
        }) {
            return UseDisposition::Occupied;
        }
        drop(visits);
        let Some(native_gameplay) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return UseDisposition::Rejected;
        };
        if native_gameplay.install_companion_policies(runtime).is_err() {
            return UseDisposition::Rejected;
        }
        let Ok(census) = runtime.current_live_creature_census() else {
            return UseDisposition::Rejected;
        };
        let stale = census
            .into_iter()
            .filter(|&creature| {
                runtime
                    .read_actor_position(creature)
                    .is_ok_and(|at| room_contains(encounter, at.position()))
            })
            .collect::<Vec<_>>();
        match runtime.with_cleared_encounter_room(&stale, |runtime| {
            let disposition = admit(runtime);
            if disposition == UseDisposition::Committed && !preflight {
                Ok(disposition)
            } else {
                Err(disposition)
            }
        }) {
            Ok(Ok(disposition) | Err(disposition)) => disposition,
            Err(_) => UseDisposition::Rejected,
        }
    }

    pub(super) fn stage_source_boss(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        source: &super::court_warlock::SourceBossUse<'_>,
    ) -> Result<ReservedSourceBoss, UseDisposition> {
        let mut staged = None;
        let disposition = self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            source.map,
            source.callback,
            source.key,
            source.revision,
            source.after,
            false,
            source.cause,
            None,
            None,
            Some(PaidEncounter::Hold(&mut staged)),
            None,
        );
        staged.ok_or(disposition)
    }

    /// Reserve a source deployment's native spawns before its durable quest commit.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reserve_encounter_deployment(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        reservation: &mut personal_encounter::Reservation<'_>,
    ) -> Result<ReservedEncounter, UseDisposition> {
        let mut staged = None;
        let disposition = self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            revision,
            after,
            false,
            cause,
            Some(reservation),
            None,
            Some(PaidEncounter::Reserve(&mut staged)),
            None,
        );
        staged.ok_or(disposition)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn publish_reserved_encounter(
        &self,
        reserved: ReservedEncounter,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        lever: crate::map::facts::SourceBossLeverProjection,
        personal: Option<&mut personal_encounter::Reservation<'_>>,
    ) -> UseDisposition {
        let mut lever = Some(lever);
        reserved
            .slots
            .publish(runtime, |runtime, actors| {
                self.quest_encounter(
                    runtime,
                    states,
                    actor,
                    session,
                    map,
                    callback,
                    key,
                    revision,
                    after,
                    false,
                    cause,
                    personal,
                    None,
                    Some(PaidEncounter::Publish {
                        players: &reserved.players,
                        actors: Some(actors),
                        lever: &mut lever,
                    }),
                    Some(&reserved.players),
                )
            })
            .unwrap_or(UseDisposition::StaleState)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn publish_paid_boss_projection(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        source: &super::court_warlock::SourceBossUse<'_>,
        players: &[EncounterPlayer],
        lever: &mut Option<crate::map::facts::SourceBossLeverProjection>,
    ) -> UseDisposition {
        self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            source.map,
            source.callback,
            source.key,
            source.revision,
            source.after,
            false,
            source.cause,
            None,
            None,
            Some(PaidEncounter::Publish {
                players,
                actors: None,
                lever,
            }),
            Some(players),
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the spawn retains the exact world and Character proofs"
    )]
    pub(super) async fn deliver_coffin(
        &self,
        mut runtime_guard: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        mut states_guard: tokio::sync::MutexGuard<'_, ChannelSpellStates>,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected: u64,
        after: EntryFacts,
        cause: QuestCause,
        permit: &SpellLanePermit,
        fence: Option<CurrentCharacterGameplayFence>,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        kind: VampireCoffinKind,
    ) -> UseDisposition {
        let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
        let (Some(fence), QuestCause::Use(command), Some(reservation)) =
            (fence, cause, reservation)
        else {
            return UseDisposition::Rejected;
        };
        let content = runtime.content_pin().server_artifact_digest();
        let Some(coffin) = map.facts.reserve_source_boss_lever(key, expected, after) else {
            return UseDisposition::Rejected;
        };
        let mut staged = None;
        let disposition = self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            expected,
            after,
            false,
            cause,
            Some(reservation),
            None,
            Some(PaidEncounter::Reserve(&mut staged)),
            None,
        );
        let Some(reserved) = staged else {
            return disposition;
        };
        let [count] = reserved.slots.actors() else {
            return UseDisposition::Rejected;
        };
        let count = *count;
        drop(states_guard);
        drop(runtime_guard);
        #[cfg(test)]
        if let Ok(barrier) = super::PRE_SOURCE_BOSS_CHARGE.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let delivery = self
            .root
            .deliver_vampire_coffin(
                self.character,
                self.holder,
                permit,
                fence.item_fence(),
                command,
                content,
                kind,
                count,
                |previous| async move {
                    let runtime = self.runtime.lock().await;
                    runtime.contains_live_creature(previous)
                        || runtime.corpse_projection_pinned(previous)
                },
            )
            .await;
        #[cfg(test)]
        let delivery = if matches!(delivery, Ok(true))
            && self
                .states
                .quest_callbacks
                .lose_coffin_delivery_ack
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        } else {
            delivery
        };
        if matches!(delivery, Ok(true)) {
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            // The durable delivery row owns recovery even if the live publication conflicts.
            if let Ok(mut records) = self.states.quest_callbacks.records.lock()
                && records
                    .get(&session)
                    .is_some_and(|record| record.cause == cause && record.actor == actor)
            {
                records.remove(&session);
            }
            if !states.current_cooldown_transport(actor, session, fence.connection_generation.get())
                || !runtime
                    .bound_attacker_lease(actor, session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
            {
                reserved.slots.cancel(&mut runtime);
                return UseDisposition::StaleState;
            }
            self.publish_reserved_encounter(
                reserved,
                &mut runtime,
                &mut states,
                actor,
                session,
                map,
                callback,
                key,
                expected,
                after,
                cause,
                coffin,
                Some(reservation),
            )
        } else {
            reserved.slots.cancel(&mut *self.runtime.lock().await);
            // The payment is durable. A fresh use may recover it after an
            // abandoned delivery, including when its identity write committed.
            if matches!(
                delivery,
                Ok(false) | Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
            ) && let Ok(mut pending) = self.states.quest_callbacks.records.lock()
            {
                pending.remove(&session);
            }
            UseDisposition::Rejected
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn preflight_personal_quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        projection: Option<&QuestCallbackProjection>,
    ) -> UseDisposition {
        self.quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            expected_revision,
            after,
            true,
            cause,
            None,
            projection,
            None,
            None,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the runtime turn owns both the lever revision and ordered spawn attempts"
    )]
    fn open_tbi_technomancer_lever(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        encounter: &world_callbacks::Encounter,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
    ) -> UseDisposition {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return UseDisposition::Rejected;
        };
        if !states
            .get(runtime, actor, session)
            .is_some_and(|state| state.character_facts().level >= encounter.minimum_level)
            || native.install_companion_policies(runtime).is_err()
        {
            return UseDisposition::Rejected;
        }
        let Ok(census) = runtime.positioned_melee_census() else {
            return UseDisposition::Rejected;
        };
        if !map
            .facts
            .apply_quest_callback(key, expected_revision, after, &[], &[], false, None)
        {
            return UseDisposition::Rejected;
        }
        let mut occupied: Vec<_> = census.into_iter().map(|(_, at, _)| at.position()).collect();
        for monster in &encounter.monsters {
            let at = local(monster.position);
            if occupied.contains(&at)
                || self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) != Ok(CollisionClass::Walkable)
                || map.facts.quest_callback_blocked(
                    map.overlay.base(),
                    tile(monster.position),
                    false,
                )
            {
                continue;
            }
            // The source attempts each authored spawn even when another cell is occupied.
            if let Ok(policy) = runtime.companion_policy(&monster.creature)
                && runtime
                    .commit_quest_creature_spawn(&[(
                        monster.creature.as_str(),
                        policy.maximum_health,
                        at,
                    )])
                    .is_ok()
            {
                occupied.push(at);
            }
        }
        UseDisposition::Committed
    }

    /// A fight in a room that anybody may enter: whoever uses the object inside starts it,
    /// nobody is moved, and the fight's own rules bring its creatures.
    #[allow(clippy::too_many_arguments)]
    fn start_open_room(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        starter: (ExactActorRef, GameSessionId),
        map: &BundleMap,
        callback: &Callback,
        encounter: &world_callbacks::Encounter,
        (key, expected_revision, after): (u64, u64, EntryFacts),
        preflight: bool,
    ) -> UseDisposition {
        let (actor, session) = starter;
        let Some(world_callbacks::EncounterPhase::BossRoom(room)) = &encounter.phase else {
            return UseDisposition::Rejected;
        };
        if room.begins != BossBegin::Use {
            // Its fight starts another way; the object itself does nothing.
            return UseDisposition::NothingToUse;
        }
        if self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .is_none_or(|native| native.install_companion_policies(runtime).is_err())
        {
            return UseDisposition::Rejected;
        }
        let Ok(census) = runtime.positioned_melee_census() else {
            return UseDisposition::Rejected;
        };
        let inside = census.iter().any(|(who, at, occupant)| {
            *who == actor && *occupant == Some(session) && room_contains(encounter, at.position())
        });
        if !inside
            || states.is_dead(actor)
            || states
                .get(runtime, actor, session)
                .is_none_or(|state| state.character_facts().level < encounter.minimum_level)
        {
            return UseDisposition::Rejected;
        }
        let now = self.owner_now().get();
        let Ok(mut phases) = states
            .encounter_phases
            .reserve(runtime, states, key, encounter, now)
        else {
            if let Some(words) = &room.busy {
                self.states.chat.push_quest_feedback(session, words);
            }
            return UseDisposition::Occupied;
        };
        if preflight {
            return UseDisposition::Committed;
        }
        let Ok(phase) = super::super::encounter_phases::bind(
            runtime,
            encounter,
            &callback.key,
            key,
            &[],
            &[starter],
            Vec::new(),
            None,
            self.movement_cells().clone(),
            now,
        ) else {
            return UseDisposition::Rejected;
        };
        if !map
            .facts
            .apply_quest_callback(key, expected_revision, after, &[], &[], false, None)
        {
            return UseDisposition::Rejected;
        }
        phases.push(phase);
        UseDisposition::Committed
    }

    #[allow(clippy::too_many_arguments)]
    fn quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        preflight: bool,
        cause: QuestCause,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        projection: Option<&QuestCallbackProjection>,
        staged_source_boss: Option<PaidEncounter<'_>>,
        paid_players: Option<&[EncounterPlayer]>,
    ) -> UseDisposition {
        let Some(encounter) = &callback.effects.encounter else {
            return UseDisposition::Rejected;
        };
        if callback.key == world_callbacks::TBI_TECHNOMANCER_LEVER {
            return self.open_tbi_technomancer_lever(
                runtime,
                states,
                actor,
                session,
                map,
                encounter,
                key,
                expected_revision,
                after,
            );
        }
        if matches!(
            &encounter.phase,
            Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::BossRoom(room))
                if room.open
        ) {
            return self.start_open_room(
                runtime,
                states,
                (actor, session),
                map,
                callback,
                encounter,
                (key, expected_revision, after),
                preflight,
            );
        }
        let solo_timer = encounter.timing.filter(|timing| timing.eject_to.is_some());
        let deployment = callback.effects.encounter_deployment.as_ref();
        let in_place = matches!(deployment, Some(EncounterDeployment::InPlace { .. }));
        if staged_source_boss.is_some()
            && deployment.is_none()
            && (encounter.timing.is_some()
                || (encounter.phase.is_none()
                    && VampireCoffinKind::for_callback(&callback.key).is_none()))
        {
            return UseDisposition::Rejected;
        }
        if preflight && callback.has_personal_state() {
            if !callback.requires_world_admission {
                return UseDisposition::Rejected;
            }
            if encounter.timing.is_some() && solo_timer.is_none() {
                // A timed personal trial schedules only after its durable receipt.
                // Preflight checks the same guards without reserving a timer.
                let ready = oteryn_gameplay_quests::quest::world_callbacks::personal_trial::admitted(
                    callback,
                )
                    || oteryn_gameplay_quests::quest::world_callbacks::spike_mound::chances(
                        callback,
                    )
                    .is_some()
                    || (callback.starts_merchant_wave() && projection.is_some());
                let ready = ready
                    && encounter.players.is_empty()
                    && states.get(runtime, actor, session).is_some_and(|state| {
                        state.character_facts().level >= encounter.minimum_level
                    })
                    && self.personal_trial_ready(runtime, callback, key);
                return if ready {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                };
            }
        }
        if callback.has_personal_state() && !preflight && reservation.is_none() {
            return UseDisposition::Rejected;
        }
        let now = self.owner_now().get();
        let Ok(visits) = self.states.quest_callbacks.encounters.lock() else {
            return UseDisposition::Rejected;
        };
        if visits.iter().any(|visit| {
            visit.lease.is_some()
                && visit.active_at(runtime, now)
                && encounter.overlaps_room(&visit.room)
        }) {
            return UseDisposition::Occupied;
        }
        drop(visits);
        if encounter.timing.is_some() && solo_timer.is_none() {
            return self.schedule_timed_quest_encounter(
                runtime,
                states,
                actor,
                session,
                map,
                callback,
                key,
                expected_revision,
                after,
                projection,
            );
        }
        let recovery = if let Some(recovery) = callback.effects.encounter_recovery {
            let Some(native) = self
                .active_generation
                .and_then(|active| active.native_gameplay())
            else {
                return UseDisposition::Rejected;
            };
            if native.install_companion_policies(runtime).is_err()
                || self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: i32::from(recovery.return_to.x),
                        y: i32::from(recovery.return_to.y),
                        z: i32::from(local(recovery.return_to).floor),
                    },
                ) != Ok(CollisionClass::Walkable)
            {
                return UseDisposition::NotPossible;
            }
            Some(VisitRecovery {
                source: callback.key.clone(),
                quest: callback.quest.clone(),
                due_us: self
                    .owner_now()
                    .get()
                    .saturating_add(u64::from(recovery.timeout_ms) * 1_000),
                defeated: false,
                return_to: local(recovery.return_to),
            })
        } else {
            None
        };
        // A source visit timeout names its own exit; the generic return uses the STEP origin.
        let mut room_return = if let Some((delay, exit)) = encounter
            .visit_timeout
            .map(|timeout| {
                (
                    timeout.seconds.saturating_mul(1000),
                    Some(local(timeout.exit)),
                )
            })
            .or_else(|| {
                encounter.return_after_ms.map(|delay| {
                    (
                        delay,
                        encounter
                            .return_position
                            .map(local)
                            .or_else(|| STEP_ORIGIN.try_with(|position| *position).ok().flatten()),
                    )
                })
            }) {
            let Some(exit) = exit else {
                return UseDisposition::Rejected;
            };
            if room_contains(encounter, exit) {
                return UseDisposition::Rejected;
            }
            let Some(deadline) = add_event_deadline(self.owner_now().get(), delay) else {
                return UseDisposition::Exhausted;
            };
            let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                return UseDisposition::Rejected;
            };
            Some((
                deadline,
                RoomReturn {
                    exit,
                    entrant: (actor, session),
                    party: Vec::new(),
                    lease_generation: lease.generation(),
                    scope: runtime.encounter_owner_scope(),
                },
            ))
        } else {
            None
        };
        let cradle = callback.key == CRADLE_BATTLE_LEVER;
        let mimar_room = oteryn_gameplay_quests::quest::make_believe::mimar_encounter(callback);
        let maior_room = oteryn_gameplay_quests::quest::make_believe::maior_encounter(callback);
        let phosphorus_room =
            oteryn_gameplay_quests::quest::make_believe::phosphorus_encounter(callback);
        let timira_lever = world_callbacks::timira_group::native_lever(callback);
        if timira_lever
            && super::timira_bonus::holds_trial(
                &self.states.quest_callbacks.timira_bonus,
                runtime,
                states,
                self.owner_now().get(),
            )
        {
            return UseDisposition::Occupied;
        }
        let native_party_lever = mimar_room || maior_room || phosphorus_room || timira_lever;
        let timira_wave = timira_waves::Wave::for_callback(&callback.key, self.owner_now().get());
        let retire_abandoned_visit = cradle
            || native_party_lever
            || callback.key == moonsnow::ENTRY
            || callback.key == ACCESS.pirate_lower_deck
            || callback.key == super::pythius_portal::FIGHT
            || super::cook_quest::recycles_visit(&callback.key);
        if preflight && retire_abandoned_visit {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return UseDisposition::Rejected;
            };
            // The next entrant can arrive before the periodic encounter sweep.
            visits
                .live
                .retain_mut(|visit| visit.retain_after_departure(runtime, states));
        }
        if preflight && cradle {
            states.encounter_phases.retire_empty_cradle(runtime, states);
        }
        if solo_timer.is_some()
            && self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_none_or(|native| native.install_companion_policies(runtime).is_err())
        {
            return UseDisposition::Rejected;
        }
        let Ok(mut census) = runtime.positioned_melee_census() else {
            return UseDisposition::Rejected;
        };
        let group = encounter.group_lease.as_ref();
        let lease = group.map(|group| RoomLease {
            source: key,
            deadline: now.saturating_add(u64::from(group.duration_ms) * 1000),
            scope: runtime.encounter_owner_scope(),
            content: runtime.content_pin().server_artifact_digest(),
        });
        let has_phase = encounter.phase.is_some()
            || encounter.sequence.is_some()
            || group.is_some_and(|group| !group.boss_forms.is_empty());
        if cradle {
            census.retain(|(actor, at, session)| {
                session.is_none()
                    || !room_contains(encounter, at.position())
                    || !states.is_dead(*actor)
            });
        }
        if preflight
            && callback.key == oteryn_gameplay_quests::quest::threatened_dreams::KROAZUR_ENTRY
            && !census.iter().any(|(_, at, session)| {
                session.is_some() && room_contains(encounter, at.position())
            })
        {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return UseDisposition::Rejected;
            };
            let scope = runtime.encounter_owner_scope();
            // Crystal movement_kroazur_room.lua:53–64 clears the empty room
            // before the next admitted encounter, including after an early exit.
            let mut retired_defender = false;
            visits.returns.cancel_where(|pending| {
                pending.timer.scope == scope
                    && pending.visit.same_room(encounter)
                    && pending.visit.creatures.iter().copied().all(|creature| {
                        if !runtime.contains_live_creature(creature) {
                            return true;
                        }
                        let removed = runtime.remove_encounter_actor(creature).is_ok();
                        retired_defender |= removed;
                        removed
                    })
            });
            drop(visits);
            if retired_defender {
                let Ok(current) = runtime.positioned_melee_census() else {
                    return UseDisposition::Rejected;
                };
                census = current;
            }
        }
        let entry = if in_place {
            census
                .iter()
                .find(|(who, _, occupant)| *who == actor && *occupant == Some(session))
                .map(|(_, at, _)| at.position())
        } else {
            callback.personal_room_entry().map(local)
        };
        if group.is_none()
            && self.states.quest_callbacks.boss_room_occupied(
                runtime,
                encounter,
                &census,
                (actor, session, entry),
            )
        {
            return UseDisposition::Occupied;
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let mut players = Vec::new();
        let mut proofs = Vec::new();
        let mut members = Vec::new();
        if let Some(group) = group {
            members.extend(census.iter().filter_map(|&(who, position, session)| {
                let session = session?;
                let at = native(position.position())?;
                group
                    .contains(oteryn_gameplay_quests::quest::world_callbacks::Position {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                    })
                    .then_some((who, position, session, Some(group.arrival)))
            }));
        } else if let Some(deployment) = deployment {
            for &(who, expected, member_session) in &census {
                let Some(member_session) = member_session else {
                    continue;
                };
                let Some(at) = native(expected.position()) else {
                    continue;
                };
                let at = Position {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                };
                if in_place
                    && who == actor
                    && member_session == session
                    && room_contains(encounter, expected.position())
                {
                    members.push((who, expected, member_session, None));
                } else if let Some(to) = deployment.destination(at)
                    && paid_players
                        .is_none_or(|party| party.contains(&(who, member_session, expected)))
                {
                    members.push((who, expected, member_session, Some(to)));
                }
            }
            if members.len() > 16 {
                return UseDisposition::Exhausted;
            }
        } else {
            for member in &encounter.players {
                let mut occupants = census.iter().filter(|(who, pos, session)| {
                    pos.position() == local(member.from)
                        && paid_players.is_none_or(|party| {
                            session.is_some_and(|session| party.contains(&(*who, session, *pos)))
                        })
                });
                let Some(&(who, expected, Some(member_session))) = occupants.next() else {
                    // Crystal party levers collect whoever stands on their staging tiles.
                    if encounter.phase.is_some() || native_party_lever {
                        continue;
                    }
                    return UseDisposition::Rejected;
                };
                if occupants.next().is_some() {
                    return UseDisposition::Rejected;
                }
                members.push((who, expected, member_session, Some(member.to)));
            }
        }
        // boss_lever.lua:184 names the level that a member of the team misses.
        if matches!(
            &encounter.phase,
            Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::BossRoom(_))
        ) && members.iter().any(|&(who, _, member_session, _)| {
            states
                .get(runtime, who, member_session)
                .is_some_and(|state| state.character_facts().level < encounter.minimum_level)
        }) {
            let text = format!(
                "All players need to be level {} or higher.",
                encounter.minimum_level
            );
            for &(_, _, member_session, _) in &members {
                self.states.chat.push_quest_feedback(member_session, &text);
            }
            return UseDisposition::Rejected;
        }
        let mut participants = Vec::new();
        for (who, expected, member_session, destination) in members {
            if states.is_dead(who)
                || !states.spell_idle(runtime, who, member_session)
                || states
                    .get(runtime, who, member_session)
                    .is_none_or(|state| state.character_facts().level < encounter.minimum_level)
                || runtime.bound_attacker_lease(who, member_session).is_err()
                || !self.states.player_trades.physical(member_session, None)
                || (self.has_pending_quest_callback(member_session)
                    && !(who == actor
                        && member_session == session
                        && !self.states.grizzly_boss.has_pending(session)
                        && self
                            .states
                            .quest_callbacks
                            .soul_rewards
                            .lock()
                            .is_ok_and(|pending| !pending.contains_key(&session))
                        && self
                            .states
                            .quest_callbacks
                            .records
                            .lock()
                            .is_ok_and(|pending| {
                                pending.get(&session).is_some_and(|record| {
                                    pending_encounter_matches(
                                        record,
                                        actor,
                                        member_session,
                                        expected,
                                        &callback.key,
                                        key,
                                        expected_revision,
                                        cause,
                                    )
                                })
                            })
                        || (deployment.is_some()
                            && self
                                .states
                                .quest_callbacks
                                .records
                                .lock()
                                .is_ok_and(|pending| {
                                    pending.get(&session).is_some_and(|record| {
                                        record.actor == actor
                                            && record.cause == cause
                                            && record.callback == callback.key
                                            && record.participants.contains(&member_session)
                                    })
                                }))))
            {
                return UseDisposition::Rejected;
            }
            participants.push((who, member_session));
            let Some(destination) = destination else {
                continue;
            };
            if let Some((stage, _)) = encounter
                .phase
                .as_ref()
                .and_then(oteryn_gameplay_quests::quest::podzilla::room)
                && !self.states.quest_sessions.lock().is_ok_and(|sessions| {
                    sessions
                        .get(&member_session)
                        .and_then(|session| session.copy.as_ref())
                        .and_then(|copy| copy.read_tracks(self.quest_catalogue.as_deref()?))
                        .is_some_and(|tracks| {
                            tracks.get(oteryn_gameplay_quests::quest::podzilla::TRACK)
                                == Some(&stage)
                        })
                })
            {
                return UseDisposition::Rejected;
            }
            if encounter.phase
                == Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::KingZelos)
                && !self.zelos_eligible(member_session)
            {
                return UseDisposition::Rejected;
            }
            let blocked =
                super::super::pvp_live::pz_blocked(states, who, member_session, self.owner_now());
            // Court Warlock requires a clear centre before the party relocates.
            if encounter.phase
                == Some(
                    oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::CourtWarlock,
                )
                && crate::map::floor::prepare_quest_callback_teleport(
                    runtime,
                    &self.movement_cells,
                    who,
                    member_session,
                    expected,
                    local(destination),
                    blocked,
                    &closed,
                )
                .is_err()
            {
                return UseDisposition::NotPossible;
            }
            // Source phase parties can share an arrival tile. Cradle's census
            // already rejected living occupants, so its arrival can share a corpse's tile.
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_member(
                runtime,
                &self.movement_cells,
                who,
                member_session,
                expected,
                local(destination),
                blocked,
                &closed,
                encounter.phase.is_some() || cradle || deployment.is_some() || group.is_some(),
            ) else {
                return UseDisposition::NotPossible;
            };
            players.push((who, member_session, expected));
            proofs.push(proof);
        }
        if !participants.contains(&(actor, session)) {
            return UseDisposition::Rejected;
        }
        let phosphorus_difficulty = if phosphorus_room && let QuestCause::Use(command) = cause {
            let Ok(selections) = self.states.quest_callbacks.phosphorus_selections.lock() else {
                return UseDisposition::Rejected;
            };
            if let Some(selection) = selections.get(&command) {
                if selection.members.len() != players.len()
                    || !players.iter().zip(&selection.members).all(
                        |((actor, session, position), member)| {
                            member.session == *session.as_bytes()
                                && member.actor_placement == actor.placement_identity()
                                && member.movement_revision == position.revision()
                                && runtime.bound_attacker_lease(*actor, *session).is_ok_and(
                                    |lease| {
                                        lease.character_id().as_bytes() == &member.character
                                            && lease.generation() == member.lease_generation
                                    },
                                )
                        },
                    )
                {
                    return UseDisposition::StaleState;
                }
                Some((selection.context, selection.difficulty))
            } else {
                None
            }
        } else {
            None
        };
        let thalassara = oteryn_gameplay_quests::quest::make_believe::THALASSARA;
        if let Some((track, lower, upper)) = [
            (maior_room, thalassara, ACCESS.maior),
            (phosphorus_room, thalassara, ACCESS.phosphorus),
            (
                timira_lever,
                world_callbacks::timira_group::STORY,
                ACCESS.timira,
            ),
        ]
        .into_iter()
        .find_map(|(matches, track, [lower, upper])| matches.then_some((track, lower, upper)))
        {
            let Ok(sessions) = self.states.quest_sessions.lock() else {
                return UseDisposition::Rejected;
            };
            if !players.iter().all(|(_, session, _)| {
                sessions
                    .get(session)
                    .and_then(|session| session.copy.as_ref())
                    .and_then(|copy| copy.tracks().get(track))
                    .is_some_and(|stage| (lower..=upper).contains(stage))
            }) {
                return UseDisposition::Rejected;
            }
        }
        // The mainland spawn owns Koshei's lifecycle. An authored admission
        // may bind the live native defender from that exact source cell.
        let native_koshei = if callback.key == TOMB_ENTRY {
            let defender = match koshei_defender(runtime, encounter, &census) {
                Ok(defender) => defender,
                Err(disposition) => return disposition,
            };
            if self
                .states
                .quest_callbacks
                .encounters
                .lock()
                .map_or(true, |visits| {
                    visits.iter().any(|visit| {
                        visit.creatures.contains(&defender) && visit.active_at(runtime, now)
                    })
                })
            {
                return UseDisposition::Occupied;
            }
            Some(defender)
        } else {
            None
        };
        if encounter.phase
            == Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::SecretLibrary)
            && !self.states.quest_sessions.lock().is_ok_and(|sessions| {
                players.iter().all(|(_, session, _)| {
                    sessions
                        .get(session)
                        .and_then(|state| state.copy.as_ref())
                        .is_some_and(|copy| {
                            let tracks = copy.tracks();
                            if callback.key.ends_with(ACCESS.oberon) {
                                return tracks
                                    .get(ACCESS.killing_bosses)
                                    .is_some_and(|&value| value >= ACCESS.minimum_kills)
                                    || tracks
                                        .get(ACCESS.library_stage)
                                        .is_some_and(|&value| value >= ACCESS.minimum_stage);
                            }
                            let open = tracks.get(ACCESS.monument_open) == Some(&ACCESS.completed)
                                || tracks.get(ACCESS.library_access) == Some(&ACCESS.completed);
                            open && (!callback.key.ends_with(ACCESS.finale)
                                || ACCESS
                                    .defeated
                                    .iter()
                                    .all(|key| tracks.get(*key) == Some(&ACCESS.completed)))
                        })
                })
            })
        {
            return UseDisposition::Rejected;
        }
        if encounter.skirmish.is_some()
            && encounter.players.first().is_none_or(|first| {
                !players.iter().any(|(who, s, at)| {
                    *who == actor && *s == session && at.position() == local(first.from)
                })
            })
        {
            return UseDisposition::Rejected;
        }
        let sequence_participants = if let Some(sequence) = &encounter.sequence {
            if self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_none_or(|native| native.install_companion_policies(runtime).is_err())
            {
                return UseDisposition::Rejected;
            }
            let party: Vec<_> = players
                .iter()
                .map(|(actor, session, _)| (*actor, *session))
                .collect();
            let Ok(participants) =
                super::super::encounter_phases::sequence::admit(self, runtime, &party, sequence)
            else {
                return UseDisposition::Rejected;
            };
            let walkable = |position: Position| {
                self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: i32::from(position.x),
                        y: i32::from(position.y),
                        z: -i32::from(position.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
            };
            if !walkable(sequence.timeout_exit)
                || !walkable(sequence.victory_exit)
                || sequence
                    .waves
                    .iter()
                    .flat_map(|wave| &wave.monsters)
                    .any(|monster| {
                        !walkable(monster.position)
                            || runtime.companion_policy(&monster.creature).is_err()
                    })
            {
                return UseDisposition::NotPossible;
            }
            Some(participants)
        } else {
            None
        };
        let mut monsters = Vec::new();
        let source_forces_spawn = matches!(
            &encounter.phase,
            Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::Rebirth(_))
        );
        for (index, monster) in encounter.monsters.iter().enumerate() {
            let at = local(monster.position);
            let spawn_cell = tile(monster.position);
            let admissible = if source_forces_spawn {
                map.overlay
                    .base()
                    .tile(spawn_cell.x, spawn_cell.y, spawn_cell.floor)
                    .is_some()
                    && !map.facts.house_tile(spawn_cell)
            } else {
                self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
                    && !map
                        .facts
                        .quest_callback_blocked(map.overlay.base(), spawn_cell, false)
            };
            if !admissible
                || census
                    .iter()
                    .any(|(who, pos, _)| pos.position() == at && Some(*who) != native_koshei)
            {
                return UseDisposition::Occupied;
            }
            if native_koshei.is_some() {
                continue;
            }
            let creature = if monster.alternatives.is_empty() {
                monster.creature.as_str()
            } else {
                let QuestCause::Step(step) = cause else {
                    return UseDisposition::Rejected;
                };
                // The server-owned movement occurrence selects one boss consistently on replay.
                let choice = oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw(
                    *step.game_session_id().as_bytes(),
                    step.command_id().get(),
                    *b"PirateBossChoice",
                    1,
                    1 + monster.alternatives.len() as u64,
                );
                let Some(selected) = choice.and_then(|index| {
                    std::iter::once(&monster.creature)
                        .chain(&monster.alternatives)
                        .nth(index as usize)
                }) else {
                    return UseDisposition::Rejected;
                };
                selected.as_str()
            };
            let Ok(policy) = runtime.companion_policy(creature) else {
                return UseDisposition::Rejected;
            };
            if encounter.delayed_link_ms().is_none() || index == 0 {
                monsters.push((creature, policy.maximum_health, at));
            }
        }
        let mut solo_deadline = if let Some(timing) = solo_timer {
            let Some(exit) = timing.eject_to else {
                return UseDisposition::Rejected;
            };
            let exit = local(exit);
            if self.movement_cells.index().lookup(
                self.movement_cells.scope(),
                LogicalCell {
                    x: exit.x,
                    y: exit.y,
                    z: i32::from(exit.floor),
                },
            ) != Ok(CollisionClass::Walkable)
            {
                return UseDisposition::NotPossible;
            }
            let Some(due) = self
                .owner_now()
                .get()
                .checked_add(u64::from(timing.reset_after_ms) * 1_000)
            else {
                return UseDisposition::Exhausted;
            };
            let Some(revision) = expected_revision.checked_add(1) else {
                return UseDisposition::Exhausted;
            };
            let Ok(mut pending) = self.states.quest_callbacks.timed.lock() else {
                return UseDisposition::Rejected;
            };
            if pending
                .iter()
                .any(|active| active.holds_source_key(key) || active.overlaps_solo_room(encounter))
            {
                return UseDisposition::Occupied;
            }
            if pending.len() >= super::timed_encounter::MAX_TIMED_ENCOUNTERS
                || pending.try_reserve_one().is_err()
            {
                return UseDisposition::Exhausted;
            }
            Some((pending, due, revision))
        } else {
            None
        };
        if let Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::BossRoom(room)) =
            &encounter.phase
            && participants.len() < usize::from(room.minimum_players)
        {
            self.states.chat.push_quest_feedback(
                session,
                &format!(
                    "You need {} qualified players for this challenge.",
                    room.minimum_players
                ),
            );
            return UseDisposition::Rejected;
        }
        // The lever answers a short party itself; the fight would refuse it in silence.
        if let Some(oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::CracklerVortex(
            room,
        )) = &encounter.phase
            && participants.len() < usize::from(room.minimum_players)
        {
            self.states
                .chat
                .push_quest_feedback(session, ACCESS.crackler_reply);
            return UseDisposition::Rejected;
        }
        if preflight {
            let result = if encounter.phase.is_some() || native_koshei.is_some() {
                runtime.preflight_quest_encounter_with_phase(proofs, &monsters)
            } else {
                runtime.preflight_quest_encounter_entry(proofs, &monsters)
            };
            return if result.is_ok() {
                UseDisposition::Committed
            } else {
                UseDisposition::Occupied
            };
        }
        let shared_passage = super::timira_bonus::passage_party(
            &self.states.quest_callbacks.timira_bonus,
            runtime,
            (actor, session),
            callback,
        );
        let party = shared_passage
            .as_ref()
            .map_or(participants, |(_, participants, _)| participants.clone());
        let scoped_hash = self.quest_catalogue.as_deref().and_then(|catalogue| {
            use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
            let bindings = catalogue.authored_bindings()?;
            bindings.quests.iter().find(|quest| quest.stages.iter().any(|stage|
                matches!(&stage.trigger, Trigger::MapUse { callback: source } | Trigger::StepIn { callback: source }
                    if source.as_ref() == callback))
                && quest.stages.iter().any(|stage|
                    matches!(&stage.trigger, oteryn_gameplay_quests::quest::authored_bindings::Trigger::Kill { counter }
                        if counter.encounter_source.as_deref() == Some(callback.key.as_str()))))
                .and_then(|quest| catalogue.definition_hash(&quest.quest))
        });
        if (native_party_lever || shared_passage.is_some())
            && let Some((deadline, timer)) = room_return.as_mut()
        {
            if let Some((_, _, expires)) = &shared_passage {
                *deadline = *expires;
            }
            for &(actor, session) in &party {
                if let Ok(lease) = runtime.bound_attacker_lease(actor, session) {
                    timer.party.push((actor, session, lease.generation()));
                } else if native_party_lever {
                    return UseDisposition::Rejected;
                }
            }
        }
        let attack = if scoped_hash.is_some() {
            match self.states.attack.try_lock() {
                Ok(attack) => Some(attack),
                Err(_) => return UseDisposition::Rejected,
            }
        } else {
            None
        };
        let mut capture = if let Some(attack) = attack.as_ref() {
            match attack.kills().1.lock() {
                Ok(capture) => Some(capture),
                Err(_) => return UseDisposition::Rejected,
            }
        } else {
            None
        };
        let native_claim = if native_koshei.is_some() {
            let Some(claim) = KosheiVisitClaim::new(runtime, actor, session) else {
                return UseDisposition::Rejected;
            };
            Some(Arc::new(claim))
        } else {
            None
        };
        let prepared: Option<PreparedEncounter> =
            if let (Some(capture), Some(hash)) = (capture.as_mut(), scoped_hash) {
                match capture.prepare_encounter(
                    runtime,
                    &callback.key,
                    hash,
                    &party,
                    native_claim.clone(),
                    (callback.key == super::timira::FIGHT && shared_passage.is_some())
                        .then_some((actor, session)),
                ) {
                    Ok(prepared) => Some(prepared),
                    Err(_) => return UseDisposition::Rejected,
                }
            } else {
                None
            };
        if native_koshei.is_some() && prepared.is_none() {
            return UseDisposition::Rejected;
        }
        let credits = if matches!(
            encounter.phase,
            Some(
                oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::BossRoom(_)
                    | oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::KingZelos
                    | oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::GraveDanger(_)
                    | oteryn_gameplay_quests::quest::world_callbacks::EncounterPhase::CracklerVortex(_)
            )
        ) {
            // Grave Danger uses its own native damage-contributor quest objectives.
            Some(Vec::new())
        } else if encounter.phase.is_some() {
            let Ok(credits) =
                super::super::grizzly_kills::capture_encounter_admission(self, runtime, &party)
            else {
                return UseDisposition::Rejected;
            };
            Some(credits)
        } else {
            has_phase.then(Vec::new)
        };
        let mut phases = if has_phase {
            let active = if group.is_some() {
                states.encounter_phases.reserve_boss_forms(runtime, key)
            } else {
                states
                    .encounter_phases
                    .reserve(runtime, states, key, encounter, now)
            };
            let Ok(active) = active else {
                return UseDisposition::Occupied;
            };
            Some(active)
        } else {
            None
        };
        let group_transfer = if super::annihilator::owns(callback) {
            let Some(run) = super::timed_encounter::TimedEncounter::for_annihilator(
                runtime,
                map,
                callback,
                key,
                expected_revision,
                &party,
                self.owner_now().get(),
            ) else {
                return UseDisposition::Exhausted;
            };
            let Ok(mut timed) = self.states.quest_callbacks.timed.lock() else {
                return UseDisposition::Rejected;
            };
            if timed.len() >= super::timed_encounter::MAX_TIMED_ENCOUNTERS
                || timed.iter().any(|run| run.source_key() == key)
                || timed.try_reserve_one().is_err()
            {
                return UseDisposition::Exhausted;
            }
            Some((run, timed))
        } else {
            None
        };
        let has_defenders = !monsters.is_empty() || native_koshei.is_some();
        // Only the visit holds the room lease, so a leased boss-forms run needs one too.
        let mut visits = if (phases.is_none() || lease.is_some()) && has_defenders {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return UseDisposition::Rejected;
            };
            visits
                .live
                .retain(|visit| visit.recovery.is_some() || visit.active_at(runtime, now));
            if visits.live.len() + visits.returns.len()
                >= super::timed_encounter::MAX_TIMED_ENCOUNTERS
            {
                return UseDisposition::Exhausted;
            }
            let reserved = if room_return.is_some() {
                visits.returns.try_reserve_one()
            } else {
                visits.live.try_reserve(1)
            };
            if reserved.is_err() {
                return UseDisposition::Exhausted;
            }
            Some(visits)
        } else {
            None
        };
        let mut maior_attempt = if maior_room {
            let Ok(attempt) = states.maior_attempt.lock() else {
                return UseDisposition::Rejected;
            };
            Some(attempt)
        } else {
            None
        };
        let timira_room = callback.key == super::timira::FIGHT;
        let access_room = callback.key == thalassara_access::ENTRY;
        let mut timira_ending = if timira_room {
            let Ok(ending) = states.timira_ending.lock() else {
                return UseDisposition::Rejected;
            };
            if ending
                .as_ref()
                .is_some_and(|visit| visit.holds_room(runtime))
            {
                return UseDisposition::Occupied;
            }
            Some(ending)
        } else {
            None
        };
        let mut phosphorus_slot = if phosphorus_room {
            let Ok(slot) = states.phosphorus_trial.lock() else {
                return UseDisposition::Rejected;
            };
            if slot.is_some() {
                return UseDisposition::Occupied;
            }
            Some(slot)
        } else {
            None
        };
        let capture_required = prepared.is_some();
        let bind = |runtime: &mut ChannelRuntimeV1, actors: &[ExactActorRef]| {
            let actors = native_koshei.as_ref().map_or(actors, std::slice::from_ref);
            let roster = if capture_required {
                Some(oteryn_gameplay_entities::carrier::encounter_access::EncounterDefenders::from_admission(
                        party.iter().map(|(actor, _)| *actor).collect(), actors.to_vec(),
                    )?)
            } else {
                None
            };
            let moonsnow = (callback.key == moonsnow::ENTRY)
                .then(|| moonsnow::Attempt::new(runtime, actors, self.owner_now().get()))
                .transpose()?;
            let mimar = mimar_room
                .then(|| mimar::Attempt::arm(runtime, actors, self.owner_now().get()))
                .transpose()?;
            let maior = maior_room
                .then(|| {
                    super::maior::Attempt::arm(runtime, actors, &party, self.owner_now().get())
                })
                .transpose()?;
            let timira = timira_room
                .then(|| super::timira::Ending::arm(runtime, actors, &party))
                .transpose()?;
            let access = access_room
                .then(|| thalassara_access::Access::arm(runtime, actors, self.owner_now().get()))
                .transpose()?;
            let phosphorus = phosphorus_room
                .then(|| {
                    super::phosphorus::Trial::arm(
                        runtime,
                        map,
                        actors,
                        &party,
                        self.owner_now().get(),
                        phosphorus_difficulty,
                    )
                })
                .transpose()?;
            credits
                .or_else(|| sequence_participants.as_ref().map(|_| Vec::new()))
                .map(|credits| {
                    super::super::encounter_phases::bind(
                        runtime,
                        encounter,
                        &callback.key,
                        key,
                        actors,
                        &party,
                        credits,
                        sequence_participants,
                        self.movement_cells().clone(),
                        self.owner_now().get(),
                    )
                })
                .transpose()
                .map(|phase| PreparedPhase {
                    phase,
                    actors: actors.to_vec(),
                    roster,
                    moonsnow,
                    mimar,
                    maior,
                    timira,
                    access,
                    phosphorus,
                })
        };
        let paid = staged_source_boss.is_some();
        let result = if let Some(action) = staged_source_boss {
            let staged = if in_place {
                runtime.stage_quest_encounter_in_place(proofs, &monsters, bind)
            } else {
                runtime.stage_quest_encounter_with_phase(proofs, &monsters, bind)
            };
            let Ok(native) = staged else {
                return UseDisposition::Rejected;
            };
            match action {
                PaidEncounter::Reserve(out) => {
                    let actors = native.prepared().actors.clone();
                    let Ok(slots) = native.reserve_spawns(
                        actor,
                        session,
                        actors,
                        party.iter().map(|(member, _)| *member).collect(),
                        local(encounter.room_min),
                        local(encounter.room_max),
                    ) else {
                        return UseDisposition::Rejected;
                    };
                    *out = Some(ReservedEncounter { slots, players });
                    return UseDisposition::Committed;
                }
                PaidEncounter::Hold(out) => {
                    let Ok(held) = native.reserve() else {
                        return UseDisposition::Rejected;
                    };
                    *out = Some(ReservedSourceBoss {
                        native: held,
                        players,
                    });
                    return UseDisposition::Committed;
                }
                PaidEncounter::Publish {
                    players: expected,
                    actors,
                    lever,
                } => {
                    if players != expected
                        || actors.is_some_and(|actors| native.prepared().actors != actors)
                    {
                        return UseDisposition::StaleState;
                    }
                    let Some(lever) = lever.take() else {
                        return UseDisposition::StaleState;
                    };
                    let (_, result) = native.publish();
                    lever.publish();
                    Ok(result)
                }
            }
        } else {
            let project = || {
                map.facts
                    .apply_quest_callback(key, expected_revision, after, &[], &[], false, None)
            };
            if group.is_some() {
                runtime.commit_quest_group_encounter(proofs, &monsters, bind, project)
            } else {
                runtime.commit_quest_encounter_with_phase(proofs, &monsters, bind, project)
            }
        };
        let Ok((
            snapshots,
            PreparedPhase {
                phase,
                actors,
                roster,
                moonsnow,
                mimar,
                maior,
                timira,
                access,
                phosphorus,
            },
        )) = result
        else {
            return UseDisposition::Rejected;
        };
        if let Some((run, mut timed)) = group_transfer {
            timed.enqueue(run.reset_at(), run);
            states.owner_wake.notify_one();
        }
        if let (Some(capture), Some(prepared), Some(roster)) = (capture.as_mut(), prepared, roster)
        {
            capture.publish_encounter(prepared, roster);
        }
        if let (Some(phases), Some(phase)) = (&mut phases, phase) {
            phases.push(phase);
        }
        drop(phases);
        if let Some(attempt) = &mut maior_attempt {
            **attempt = maior;
        }
        drop(maior_attempt);
        if let Some(ending) = &mut timira_ending {
            **ending = timira;
        }
        drop(timira_ending);
        if let Some(slot) = &mut phosphorus_slot {
            **slot = phosphorus;
        }
        drop(phosphorus_slot);
        if access.is_some() {
            thalassara_access::project_portal(map, false);
        }
        if timira_lever {
            super::timira_bonus::start(
                &self.states.quest_callbacks.timira_bonus,
                runtime,
                map,
                &party,
                cause,
                self.owner_now().get(),
            );
        } else if let Some((room, _, _)) = shared_passage {
            super::timira_bonus::passage_started(
                &self.states.quest_callbacks.timira_bonus,
                runtime,
                room,
                (actor, session),
            );
        }
        if let Some(visits) = &mut visits {
            let visit = EncounterVisit {
                abandonment_scope: retire_abandoned_visit.then(|| runtime.encounter_owner_scope()),
                room: encounter.clone(),
                participants: party,
                creatures: actors.clone(),
                native_claim,
                moonsnow,
                mimar,
                timira_wave,
                access,
                phosphorus: phosphorus_room,
                lease,
                recovery,
                follow_up: match deployment {
                    Some(EncounterDeployment::InPlace { on_clear, .. }) => on_clear.clone(),
                    _ => None,
                },
                defeated: Vec::new(),
            };
            if let Some((deadline, timer)) = room_return {
                // A hunter can enter again before the old return fires.
                visits.returns.cancel_where(|pending| {
                    pending.visit.same_room(encounter) && pending.timer.scope == timer.scope
                });
                visits
                    .returns
                    .enqueue(deadline, ReturningVisit { visit, timer });
                states.owner_wake.notify_one();
            } else {
                if visit.recovery.is_some() {
                    states.owner_wake.notify_one();
                }
                visits.live.push(visit);
            }
        }
        drop(visits);
        if let Some((pending, due, revision)) = &mut solo_deadline {
            pending.enqueue(
                *due,
                super::timed_encounter::TimedEncounter::solo_room(
                    runtime,
                    map,
                    callback,
                    key,
                    *revision,
                    (actor, session),
                    *due,
                    actors.clone(),
                ),
            );
            states.owner_wake.notify_one();
        }
        drop(solo_deadline);
        // The ordinary spawn owner retains the ambient defender through both
        // personal quest cleanup and retirement of the player's room visit.
        if native_koshei.is_none()
            && let Some(reservation) = reservation
        {
            if paid {
                reservation.publish_staged(runtime, actors);
            } else if let Err(disposition) = reservation.publish(runtime, actors) {
                return disposition;
            }
        }
        self.project_encounter_movements(runtime, states, map, players, snapshots);
        UseDisposition::Committed
    }

    pub(super) fn zelos_eligible(&self, session: GameSessionId) -> bool {
        use oteryn_gameplay_quests::quest::{death_objectives, grave_danger};
        let Some(catalogue) = self.quest_catalogue.as_deref() else {
            return false;
        };
        let Some(objective) = death_objectives::load()
            .ok()
            .and_then(|rows| rows.iter().find(|row| row.key == grave_danger::ZELOS_DEATH))
        else {
            return false;
        };
        self.states.quest_sessions.lock().is_ok_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|entry| entry.copy.as_ref())
                .and_then(|copy| copy.read_tracks(catalogue))
                .is_some_and(|tracks| objective.active(&tracks))
        })
    }

    pub(super) fn expire_regional_visits(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
    ) {
        let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
            return;
        };
        // Crystal creaturescripts_zalamon_kill.lua:17-19 frees the arena when the last form dies.
        let scope = runtime.encounter_owner_scope();
        visits.live.retain(|visit| {
            let Some(lease) = visit.lease.filter(|lease| lease.scope == scope) else {
                return true;
            };
            visit
                .room
                .group_lease
                .as_ref()
                .is_none_or(|group| group.boss_forms.is_empty())
                || states
                    .encounter_phases
                    .boss_forms_run(runtime, states, lease.source)
        });
        self.tick_moonsnow(runtime, states, &mut visits, map);
        let now = self.owner_now().get();
        super::maior::tick(states, runtime, now);
        super::phosphorus::tick_owned(runtime, states, map, self.movement_cells(), now);
        visits.returns.expedite(now, |pending| {
            pending.timer.scope == scope
                && (pending.visit.timira_wave.is_some() || pending.visit.access.is_some())
                && !pending.visit.participants.iter().any(|(actor, _)| {
                    !states.is_dead(*actor)
                        && runtime
                            .read_actor_position(*actor)
                            .is_ok_and(|at| pending.visit.contains_position(at.position()))
                })
        });
        if let Some((boss, until)) = super::timira::tick(states, runtime, now) {
            visits.returns.expedite(until, |pending| {
                pending.timer.scope == scope && pending.visit.creatures.contains(&boss)
            });
        }
        for entry in visits
            .returns
            .iter_mut()
            .filter(|entry| entry.timer.scope == scope)
        {
            if entry.visit.abandonment_scope == Some(scope)
                && let Some(attempt) = &mut entry.visit.mimar
            {
                attempt.tick(runtime, now);
                attempt.refresh_miners(
                    runtime,
                    &mut entry.visit.creatures,
                    self.movement_cells(),
                    map,
                    now,
                );
                attempt.tick_souls(
                    runtime,
                    &mut entry.visit.creatures,
                    self.movement_cells(),
                    map,
                    now,
                );
            }
        }
        visits
            .live
            .retain_mut(|visit| visit.retain_after_departure(runtime, states));
        let doors = crate::map::floor::BundleDoors(&map.facts);
        let owed = states.encounter_phases.paid_uses.owed_cannons();
        let owes_load = |cannon| owed.contains(&cannon);
        visits.expire_returns(runtime, now, owes_load, |runtime, player, exit| {
            let (actor, session, before) = player;
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
                runtime,
                self.movement_cells(),
                actor,
                session,
                before,
                exit,
                &doors,
            ) else {
                return false;
            };
            let Ok(after) = runtime.commit_source_step(proof) else {
                return false;
            };
            self.project_encounter_movements(runtime, states, map, vec![player], vec![after]);
            true
        });
        super::timira_bonus::sync(
            &self.states.quest_callbacks.timira_bonus,
            runtime,
            states,
            map,
            now,
        );
        for entry in visits
            .returns
            .iter_mut()
            .filter(|pending| pending.timer.scope == scope)
        {
            if let Some(access) = &mut entry.visit.access
                && access.tick(runtime, map, now)
            {
                for &(_, session) in &entry.visit.participants {
                    self.states
                        .chat
                        .push_quest_feedback(session, ACCESS.sanctum_reply);
                }
            }
        }
        if !visits.returns.iter().any(|entry| {
            entry.timer.scope == scope
                && entry
                    .visit
                    .access
                    .as_ref()
                    .is_some_and(thalassara_access::Access::opened)
        }) {
            thalassara_access::project_portal(map, false);
        }
        for entry in visits
            .returns
            .iter_mut()
            .filter(|entry| entry.timer.scope == scope)
        {
            if let Some(wave) = &mut entry.visit.timira_wave {
                wave.tick(
                    runtime,
                    &entry.visit.room,
                    &mut entry.visit.creatures,
                    self.movement_cells(),
                    map,
                    now,
                );
            }
        }
    }

    pub(super) async fn retire_departed_visit(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        destination: MovementPositionSnapshot,
    ) {
        let (mut runtime, states) = self.lock_callback_guards().await;
        if runtime.bound_attacker_lease(actor, session).is_err()
            || runtime.read_actor_position(actor) != Ok(destination)
        {
            return;
        }
        if let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() {
            visits.live.retain_mut(|visit| {
                if visit.participants.contains(&(actor, session))
                    && visit.contains_position(origin.position())
                    && !visit.contains_position(destination.position())
                {
                    return visit.retain_after_departure(&mut runtime, &states);
                }
                true
            });
        }
    }

    pub(super) fn project_encounter_movements(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        players: Vec<(ExactActorRef, GameSessionId, MovementPositionSnapshot)>,
        snapshots: Vec<MovementPositionSnapshot>,
    ) {
        for ((who, member_session, expected), snapshot) in players.into_iter().zip(snapshots) {
            states.stage_special_movement_step(
                runtime,
                map,
                who,
                member_session,
                self.owner_now().get(),
                Some(expected.position()),
                snapshot.position(),
                None,
            );
            states.stage_underwater_step(
                runtime,
                who,
                member_session,
                self.owner_now().get(),
                underwater(map, expected.position()),
                underwater(map, snapshot.position()),
            );
            if let Some(pos) = native(snapshot.position()) {
                map.facts.emit_movement_effect(pos, 11);
            }
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "compare the original actor, movement, object and command fences"
)]
fn pending_encounter_matches(
    pending: &Pending,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    callback: &str,
    key: u64,
    revision: u64,
    cause: QuestCause,
) -> bool {
    pending.actor == actor
        && pending.session == session
        && pending.expected == expected
        && pending.callback == callback
        && pending.key == key
        && pending.revision == revision
        && pending.cause == cause
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "encounter_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "elemental_tests.rs"]
mod elemental_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod departure_tests {
    use super::*;

    #[test]
    fn cradle_departure_retires_defender_after_ownership_generation_change() -> Result<(), String> {
        let (previous, _, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(71);
        let binding = previous.binding();
        let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
            binding.runtime_scope(),
            binding.node_id(),
            binding.node_registration_revision(),
            2,
            2,
            "runtime-scope-assignment:2",
            2,
            previous.content_pin().clone(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let room = world_callbacks::embedded_callbacks()?
            .iter()
            .find(|callback| callback.key == CRADLE_BATTLE_LEVER)
            .and_then(|callback| callback.effects.encounter.clone())
            .ok_or("Cradle battle encounter")?;
        let boss = room.monsters.first().ok_or("Cradle defender")?;
        // Model a visit retaining a live defender at successor reconciliation.
        let defender = runtime
            .admit_encounter_actor(&boss.creature, 20, local(boss.position))
            .map_err(|e| format!("{e:?}"))?;
        let mut visit = EncounterVisit {
            abandonment_scope: Some(previous.encounter_owner_scope()),
            room,
            participants: Vec::new(),
            creatures: vec![defender],
            native_claim: None,
            moonsnow: None,
            mimar: None,
            timira_wave: None,
            access: None,
            phosphorus: false,
            lease: None,
            recovery: None,
            follow_up: None,
            defeated: Vec::new(),
        };

        assert!(runtime.contains_live_creature(defender));
        assert!(!visit.retain_after_departure(&mut runtime, &ChannelSpellStates::default()));
        assert!(!runtime.contains_live_creature(defender));
        assert!(visit.creatures.is_empty());
        Ok(())
    }
}
