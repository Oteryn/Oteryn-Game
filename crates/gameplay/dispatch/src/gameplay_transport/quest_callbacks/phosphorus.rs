//! The first Phosphorus encounter reacts to actual Rival deaths on the five native pedestals.
use super::*;
use crate::combat::CapturedRewardPrincipal;
mod hazards;
mod rematches;
use crate::content::{CollisionClass, LogicalCell, NativeEntryMovementCells};
use crate::foundation::{CarrierError, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::map::view::MapFacts;
use rematches::{Battle, Rematch};

pub(super) fn admits_arena(at: MovementLocalPosition) -> bool {
    [Battle::Maior, Battle::Mimar, Battle::Phosphorus]
        .into_iter()
        .any(|battle| battle.admits(at))
}

pub(super) const EXIT: &str = "oteryn:quest-callback/authored-make-believe/phosphorus-victory-exit";
const ROLE_SPAWNS: [(i32, i32); 3] = [(33742, 32745), (33743, 32745), (33744, 32745)];

struct Role {
    creature: &'static str,
    appearance: u16,
    pedestal: (i32, i32),
    boss_landing: (i32, i32),
}

const ROLES: [Role; 5] = [
    Role {
        creature: "oteryn:creature.knight_rival",
        appearance: 54390,
        pedestal: (33752, 32756),
        boss_landing: (33751, 32757),
    },
    Role {
        creature: "oteryn:creature.paladin_rival",
        appearance: 54391,
        pedestal: (33742, 32759),
        boss_landing: (33744, 32758),
    },
    Role {
        creature: "oteryn:creature.sorcerer_rival",
        appearance: 54392,
        pedestal: (33752, 32748),
        boss_landing: (33751, 32748),
    },
    Role {
        creature: "oteryn:creature.druid_rival",
        appearance: 54393,
        pedestal: (33732, 32748),
        boss_landing: (33734, 32748),
    },
    Role {
        creature: "oteryn:creature.monk_rival",
        appearance: 54394,
        pedestal: (33732, 32756),
        boss_landing: (33734, 32757),
    },
];

#[derive(Debug)]
pub(in crate::gameplay_transport) struct Trial {
    scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    participants: Vec<(ExactActorRef, GameSessionId)>,
    creatures: Vec<ExactActorRef>,
    sentinel_fields: Vec<MovementLocalPosition>,
    next_protector: u64,
    rematches: [Rematch; 3],
    arrivals: [Vec<(ExactActorRef, GameSessionId)>; 3],
    expires: u64,
    difficulty: Option<([u8; 16], u8)>,
    next_rift: u64,
    hazards: hazards::Hazards,
    world: [u8; 32],
    visible_passages: [bool; 4],
    boss: ExactActorRef,
    phase: Phase,
    next_due: u64,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Pending(usize),
    Rival(usize, ExactActorRef),
    Exposed(u64),
    Retreated,
}

impl Trial {
    pub(super) fn arm(
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        actors: &[ExactActorRef],
        participants: &[(ExactActorRef, GameSessionId)],
        now: u64,
        difficulty: Option<([u8; 16], u8)>,
    ) -> Result<Self, CarrierError> {
        let mut boss = actors.iter().copied().filter(|actor| {
            runtime.matches_live_creature_identity(*actor, TRIAL_RULES.boss.as_bytes())
        });
        let first = boss.next().ok_or(CarrierError::CreatureTargetMismatch)?;
        if boss.next().is_some() {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        if participants.is_empty() || !ROLES.iter().all(|role| native_pedestal(map, role)) {
            return Err(CarrierError::PlanConflict);
        }
        for actor in actors.iter().copied() {
            runtime.apply_phosphorus_difficulty(actor, difficulty)?;
        }
        runtime.arm_phosphorus_hall(first)?;
        Ok(Self {
            scope: runtime.encounter_owner_scope(),
            participants: participants.to_vec(),
            creatures: actors
                .iter()
                .copied()
                .filter(|actor| *actor != first)
                .collect(),
            sentinel_fields: Vec::new(),
            next_protector: now,
            world: map.overlay.base().digest(),
            visible_passages: [false; 4],
            rematches: [Battle::Maior, Battle::Mimar, Battle::Phosphorus].map(Rematch::new),
            arrivals: std::array::from_fn(|_| Vec::new()),
            expires: now.saturating_add(TRIAL_RULES.trial_us),
            difficulty,
            next_rift: now.saturating_add(TRIAL_RULES.rift_us),
            hazards: hazards::Hazards::new(now, difficulty.map_or(0, |(_, level)| level)),
            boss: first,
            phase: Phase::Pending(0),
            next_due: now,
        })
    }

    pub(super) fn next_due(&self) -> u64 {
        self.next_due
            .min(self.next_rift)
            .min(self.expires)
            .min(self.hazards.next_due())
    }

    fn level(&self) -> u8 {
        self.difficulty.map_or(0, |(_, level)| level)
    }

    fn spawn_add(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        cells: &NativeEntryMovementCells,
        creature: &str,
        at: MovementLocalPosition,
    ) {
        let Some(at) = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .map(|(dx, dy)| MovementLocalPosition {
                x: at.x + dx,
                y: at.y + dy,
                ..at
            })
            .find(|at| walkable(runtime, map, cells, *at))
        else {
            return;
        };
        let Ok(health) = runtime
            .companion_policy(creature)
            .map(|policy| policy.maximum_health)
        else {
            return;
        };
        let Ok(actors) = runtime.commit_quest_creature_spawn(&[(creature, health, at)]) else {
            return;
        };
        if let [actor] = actors.as_slice() {
            if runtime
                .apply_phosphorus_difficulty(*actor, self.difficulty)
                .is_ok()
            {
                self.creatures.push(*actor);
            } else {
                let _ = runtime.remove_encounter_actor(*actor);
            }
        }
    }

    fn retreated(&self) -> bool {
        matches!(self.phase, Phase::Retreated)
    }

    pub(super) fn permits(
        &self,
        runtime: &ChannelRuntimeV1,
        player: (ExactActorRef, GameSessionId),
        callback: &str,
        now: u64,
    ) -> bool {
        if self.scope != runtime.encounter_owner_scope()
            || self.expires <= now
            || !self.participants.contains(&player)
        {
            return false;
        }
        match Battle::from_passage(callback) {
            Some(Battle::Maior) => self.retreated(),
            Some(Battle::Mimar) => self.rematches[0].defeated,
            Some(Battle::Phosphorus) => self.rematches[1].defeated,
            None => callback == EXIT && self.rematches[2].defeated,
        }
    }

    fn tick_rematches(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        cells: &NativeEntryMovementCells,
    ) {
        for (index, battle) in [Battle::Maior, Battle::Mimar, Battle::Phosphorus]
            .into_iter()
            .enumerate()
        {
            let unlocked = index == 0 || self.rematches[index - 1].defeated;
            if unlocked
                && self.arrivals[index].iter().any(|(actor, session)| {
                    runtime.player_control_facts(*actor, *session).is_ok()
                        && runtime
                            .read_actor_position(*actor)
                            .is_ok_and(|at| battle.admits(at.position()))
                })
                && self.rematches[index].spawn(runtime, map, cells, self.difficulty)
                && self.level() >= TRIAL_RULES.mid_level
                && battle == Battle::Phosphorus
            {
                for at in [TRIAL_RULES.sentinel_west, TRIAL_RULES.sentinel_east] {
                    self.spawn_add(
                        runtime,
                        map,
                        cells,
                        TRIAL_RULES.moonsilver_sentinel,
                        cell(at),
                    );
                }
            }
        }
    }

    fn release(&mut self, runtime: &mut ChannelRuntimeV1, map: &BundleMap) {
        for (pos_owner, actor) in self
            .rematches
            .iter()
            .filter_map(|round| round.actor.map(|actor| (round.battle, actor)))
        {
            if runtime
                .read_actor_position(actor)
                .is_ok_and(|pos| pos_owner.admits(pos.position()))
            {
                let _ = runtime.remove_encounter_actor(actor);
            }
        }
        for actor in self.creatures.drain(..).chain([self.boss]) {
            if runtime.contains_live_creature(actor) {
                let _ = runtime.remove_encounter_actor(actor);
            }
        }
        for phase in [
            TRIAL_RULES.retreat,
            AFTER_REMATCH[0],
            AFTER_REMATCH[1],
            EXIT,
        ] {
            publish_portal(map, phase, false);
        }
    }

    fn tick_hazards(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        cells: &NativeEntryMovementCells,
        now: u64,
    ) {
        if self.next_rift > now {
            return;
        }
        self.next_rift = now.saturating_add(TRIAL_RULES.rift_us);
        let Some(player) = self.participants.iter().find_map(|(player, session)| {
            runtime.player_control_facts(*player, *session).ok()?;
            let at = runtime.read_actor_position(*player).ok()?.position();
            [Battle::Maior, Battle::Mimar, Battle::Phosphorus]
                .into_iter()
                .any(|arena| arena.admits(at))
                .then_some((at, *session))
        }) else {
            return;
        };
        let frame = runtime.content_pin().server_artifact_digest();
        let Ok(seed) = frame[..16].try_into() else {
            return;
        };
        let Some(random) = oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw(
            seed,
            now,
            *player.1.as_bytes(),
            0,
            8,
        ) else {
            return;
        };
        const OFFSETS: [(i32, i32); 8] = [
            (2, 0),
            (2, 2),
            (0, 2),
            (-2, 2),
            (-2, 0),
            (-2, -2),
            (0, -2),
            (2, -2),
        ];
        let mut candidates = OFFSETS
            .into_iter()
            .cycle()
            .skip(random as usize)
            .take(OFFSETS.len())
            .filter_map(|(dx, dy)| {
                let candidate = MovementLocalPosition {
                    x: player.0.x + dx,
                    y: player.0.y + dy,
                    ..player.0
                };
                ([Battle::Maior, Battle::Mimar, Battle::Phosphorus]
                    .into_iter()
                    .any(|arena| arena.admits(player.0) && arena.admits(candidate))
                    && walkable(runtime, map, cells, candidate))
                .then_some(candidate)
            });
        let final_active = self.rematches[Battle::Phosphorus.index()].actor.is_some()
            && !self.rematches[Battle::Phosphorus.index()].defeated;
        let extra = match (final_active, self.level()) {
            (true, level) if level >= TRIAL_RULES.high_level => TRIAL_RULES.high_extra,
            (true, level) if level >= TRIAL_RULES.mid_level => TRIAL_RULES.mid_extra,
            _ => 0,
        };
        let field_count = 1 + extra;
        for tile in candidates.by_ref().take(field_count).filter_map(native) {
            map.facts.create_timed_movement_item(
                tile,
                TRIAL_RULES.rift,
                now.saturating_add(TRIAL_RULES.rift_us),
            );
        }
        for at in self.sentinel_fields.drain(..) {
            if let Some(tile) = native(at) {
                map.facts.create_timed_movement_item(
                    tile,
                    TRIAL_RULES.rift,
                    now.saturating_add(TRIAL_RULES.extended_rift_us),
                );
                map.facts.emit_movement_effect(tile, TRIAL_RULES.effect);
            }
        }
        if self.retreated()
            && self.rematches.iter().any(|round| {
                !round.defeated
                    && round
                        .actor
                        .is_some_and(|actor| runtime.contains_live_creature(actor))
                    && round.battle.admits(player.0)
            })
            && let Some(cloud) = candidates.next()
        {
            self.hazards.publish_root_cloud(map, cloud, now);
        }
        // Global documents the visible energy at every stage, with its effect still under investigation.
        if let Some(tile) = candidates.next().and_then(native) {
            // Native client presentation bindings: CONST_ME_ENERGYAREA.
            map.facts.emit_movement_effect(tile, TRIAL_RULES.effect);
        }
        if self.level() >= TRIAL_RULES.high_level
            && let Some(round) = self.rematches.iter().find(|round| {
                !round.defeated
                    && round
                        .actor
                        .is_some_and(|actor| runtime.contains_live_creature(actor))
                    && round.battle.admits(player.0)
            })
        {
            for &(actor, session) in &self.participants {
                if runtime.player_control_facts(actor, session).is_ok()
                    && let Ok(at) = runtime.read_actor_position(actor)
                    && round.battle.admits(at.position())
                {
                    self.hazards.publish_root_cloud(map, at.position(), now);
                    hazards::apply_root(runtime, states, actor, session, now);
                }
            }
        }
    }

    fn publish_unlocked_passages(&mut self, map: &BundleMap) {
        let unlocked = [
            self.retreated(),
            self.rematches[0].defeated,
            self.rematches[1].defeated,
            self.rematches[2].defeated,
        ];
        for (index, phase) in [
            TRIAL_RULES.retreat,
            AFTER_REMATCH[0],
            AFTER_REMATCH[1],
            EXIT,
        ]
        .into_iter()
        .enumerate()
        {
            if unlocked[index] && !self.visible_passages[index] {
                self.visible_passages[index] = publish_portal(map, phase, true);
            }
        }
    }

    pub(super) fn tick(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        cells: &NativeEntryMovementCells,
        now: u64,
    ) {
        self.tick_hazards(runtime, states, map, cells, now);
        self.publish_unlocked_passages(map);
        if self.next_due > now {
            return;
        }
        if self.retreated() {
            self.tick_rematches(runtime, map, cells);
            self.next_due = now.saturating_add(TRIAL_RULES.replacement_us);
            return;
        }
        match self.phase {
            Phase::Exposed(until) => {
                if self.level() >= TRIAL_RULES.mid_level
                    && now < until
                    && self.next_protector <= now
                {
                    self.next_protector = now.saturating_add(TRIAL_RULES.rift_us);
                    self.spawn_add(
                        runtime,
                        map,
                        cells,
                        TRIAL_RULES.moonsilver_protector,
                        cell(TRIAL_RULES.protector_spawn),
                    );
                }
                if runtime.live_creature_health(self.boss) == Some(1)
                    && runtime.remove_encounter_actor(self.boss).is_ok()
                {
                    self.phase = Phase::Retreated;
                    self.creatures.retain(|actor| {
                        runtime.contains_live_creature(*actor)
                            && runtime.remove_encounter_actor(*actor).is_err()
                    });
                    self.publish_unlocked_passages(map);
                } else if until <= now {
                    self.phase = Phase::Pending(0);
                    self.next_due = now;
                } else {
                    self.next_due = until.min(now.saturating_add(TRIAL_RULES.check_us));
                }
            }
            Phase::Pending(role) => {
                self.next_due = now.saturating_add(TRIAL_RULES.replacement_us);
                let role_data = &ROLES[role];
                let Some(spawn) = ROLE_SPAWNS
                    .into_iter()
                    .map(cell)
                    .find(|at| walkable(runtime, map, cells, *at))
                else {
                    return;
                };
                let retreat = cell(role_data.boss_landing);
                let Ok(before) = runtime.read_actor_position(self.boss) else {
                    return;
                };
                if before.position() != retreat
                    && (!walkable(runtime, map, cells, retreat)
                        || runtime
                            .borrow_movement_position()
                            .commit_creature_relocation(self.boss, before, retreat)
                            .is_err())
                {
                    return;
                }
                let Ok(health) = runtime
                    .companion_policy(role_data.creature)
                    .map(|policy| policy.maximum_health)
                else {
                    return;
                };
                if let Ok(actors) =
                    runtime.commit_quest_creature_spawn(&[(role_data.creature, health, spawn)])
                    && let [rival] = actors.as_slice()
                {
                    if runtime
                        .apply_phosphorus_difficulty(*rival, self.difficulty)
                        .is_err()
                    {
                        let _ = runtime.remove_encounter_actor(*rival);
                        return;
                    }
                    self.phase = Phase::Rival(role, *rival);
                    self.creatures
                        .retain(|actor| runtime.contains_live_creature(*actor));
                    self.creatures.push(*rival);
                    if self.level() >= TRIAL_RULES.mid_level {
                        self.spawn_add(runtime, map, cells, TRIAL_RULES.moonsilver_augur, retreat);
                    }
                }
            }
            Phase::Rival(role, actor) => {
                if !runtime.contains_live_creature(actor) {
                    let _ = runtime.enrage_phosphorus_hall(self.boss);
                    self.phase = Phase::Pending(role);
                }
                self.next_due = now.saturating_add(TRIAL_RULES.replacement_us);
            }
            Phase::Retreated => {}
        }
    }

    pub(super) fn note_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        now: u64,
    ) -> bool {
        if now >= self.expires {
            return false;
        }
        if self.level() >= TRIAL_RULES.mid_level
            && self.creatures.contains(&actor)
            && runtime
                .borrow_combat_death()
                .committed_lethal_receipt(actor)
                .is_ok()
            && let Ok(snapshot) = runtime.companion_snapshot_including_dead(actor)
            && snapshot.state.policy.definition_key == TRIAL_RULES.moonsilver_sentinel
        {
            self.sentinel_fields.push(snapshot.position);
            self.next_rift = now;
            return true;
        }
        for rematch in &mut self.rematches {
            if rematch.note_death(runtime, actor) {
                self.next_due = now;
                return true;
            }
        }
        let Phase::Rival(role, rival) = self.phase else {
            return false;
        };
        if actor != rival
            || runtime
                .borrow_combat_death()
                .committed_lethal_receipt(actor)
                .is_err()
        {
            return false;
        }
        let role_data = &ROLES[role];
        let Some(placed) = runtime
            .companion_snapshot_including_dead(actor)
            .ok()
            .filter(|snapshot| snapshot.state.policy.definition_key == role_data.creature)
            .map(|snapshot| snapshot.position)
        else {
            return false;
        };
        let converted = on_pedestal(role_data, placed)
            && runtime.read_actor_position(self.boss).is_ok_and(|boss| {
                let boss = boss.position();
                (boss.x - placed.x).abs().max((boss.y - placed.y).abs()) > 2
            });
        if !converted {
            if runtime.enrage_phosphorus_hall(self.boss).is_err() {
                return false;
            }
        } else if role + 1 == ROLES.len() {
            let until = now.saturating_add(TRIAL_RULES.vulnerable_us);
            if runtime
                .expose_phosphorus_hall(self.boss, until / 1_000)
                .is_err()
            {
                return false;
            }
            self.phase = Phase::Exposed(until);
            self.next_due = now;
            return true;
        }
        self.phase = Phase::Pending(if converted { role + 1 } else { role });
        self.next_due = now.saturating_add(TRIAL_RULES.replacement_us);
        true
    }
}

const AFTER_REMATCH: [&str; 3] = [
    "oteryn:quest-callback/authored-make-believe/phosphorus-maior-passage",
    "oteryn:quest-callback/authored-make-believe/phosphorus-mimar-passage",
    EXIT,
];

fn native_pedestal(map: &BundleMap, role: &Role) -> bool {
    let (x, y) = role.pedestal;
    (0..=1).all(|dx| {
        (0..=1).all(|dy| {
            let Some(tile) = native(cell((x + dx, y + dy))) else {
                return false;
            };
            let Some(base) = map.overlay.base().tile(tile.x, tile.y, tile.floor) else {
                return false;
            };
            base.ids()
                .first()
                .and_then(|id| map.facts.base_entry(tile, 0, *id))
                .is_some_and(|facts| facts.appearance_id == role.appearance)
        })
    })
}

fn publish_portal(map: &BundleMap, phase: &str, visible: bool) -> bool {
    let (x, y) = match phase {
        name if name == TRIAL_RULES.retreat => TRIAL_RULES.retreat_tile,
        name if name == EXIT => TRIAL_RULES.exit_tile,
        name if name == AFTER_REMATCH[0] => TRIAL_RULES.maior_tile,
        name if name == AFTER_REMATCH[1] => TRIAL_RULES.mimar_tile,
        _ => return false,
    };
    let position = TilePos {
        x,
        y,
        floor: TRIAL_RULES.portal_floor,
    };
    let Some(key) = placement_key(position, 1) else {
        return false;
    };
    let Some(after) = map.facts.movement_item_facts(if visible {
        TRIAL_RULES.open_portal
    } else {
        TRIAL_RULES.closed_portal
    }) else {
        return false;
    };
    map.facts.apply_quest_callback(
        key,
        map.facts.object_revision(key),
        after,
        &[],
        &[(key, after, visible)],
        false,
        None,
    )
}

fn cell((x, y): (i32, i32)) -> MovementLocalPosition {
    MovementLocalPosition {
        x,
        y,
        floor: TRIAL_RULES.hall_floor,
    }
}

fn on_pedestal(role: &Role, at: MovementLocalPosition) -> bool {
    let (x, y) = role.pedestal;
    at.floor == TRIAL_RULES.hall_floor && (x..=x + 1).contains(&at.x) && (y..=y + 1).contains(&at.y)
}

fn walkable(
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    cells: &crate::content::NativeEntryMovementCells,
    at: MovementLocalPosition,
) -> bool {
    cells.index().lookup(
        cells.scope(),
        LogicalCell {
            x: at.x,
            y: at.y,
            z: i32::from(at.floor),
        },
    ) == Ok(CollisionClass::Walkable)
        && runtime.native_summon_cell_free(at)
        && native(at).is_some_and(|tile| {
            !map.facts
                .quest_callback_blocked(map.overlay.base(), tile, false)
        })
}

pub(in crate::gameplay_transport) fn note_death(
    states: &ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
    principal: CapturedRewardPrincipal,
    now: u64,
) {
    if !runtime
        .bound_attacker_lease(principal.actor, principal.session)
        .is_ok_and(|lease| lease.generation() == principal.lease_generation)
    {
        return;
    }
    let Ok(mut trial) = states.phosphorus_trial.lock() else {
        return;
    };
    if let Some(trial) = trial.as_mut()
        && trial.scope == runtime.encounter_owner_scope()
        && trial
            .participants
            .contains(&(principal.actor, principal.session))
        && trial.note_death(runtime, target, now)
    {
        states.owner_wake.notify_one();
    }
}

pub(in crate::gameplay_transport) fn next_due(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
) -> Option<u64> {
    let slot = states.phosphorus_trial.lock().ok()?;
    slot.as_ref()
        .filter(|trial| trial.scope == runtime.encounter_owner_scope())
        .map(Trial::next_due)
}

pub(in crate::gameplay_transport) fn permits_hazard(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    position: MovementLocalPosition,
    now: u64,
) -> bool {
    admits_arena(position)
        && states.phosphorus_trial.lock().is_ok_and(|slot| {
            slot.as_ref().is_some_and(|trial| {
                trial.scope == runtime.encounter_owner_scope()
                    && trial.expires > now
                    && trial.participants.contains(&(actor, session))
            })
        })
}

pub(super) fn allows_step(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    callback: &str,
    now: u64,
) -> bool {
    if Battle::from_passage(callback).is_none() && callback != EXIT {
        return true;
    }
    states.phosphorus_trial.lock().is_ok_and(|slot| {
        slot.as_ref()
            .is_some_and(|trial| trial.permits(runtime, (actor, session), callback, now))
    })
}

pub(super) fn note_arrival(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    player: (ExactActorRef, GameSessionId),
    callback: &str,
    now: u64,
) {
    if callback == EXIT {
        hazards::clear(runtime, states, player.0, player.1);
        return;
    }
    let Some(battle) = Battle::from_passage(callback) else {
        return;
    };
    let Ok(mut trial) = states.phosphorus_trial.lock() else {
        return;
    };
    if let Some(trial) = trial.as_mut()
        && trial.permits(runtime, player, callback, now)
        && runtime
            .read_actor_position(player.0)
            .is_ok_and(|at| battle.admits(at.position()))
        && !trial.arrivals[battle.index()].contains(&player)
    {
        trial.arrivals[battle.index()].push(player);
        trial.next_due = now;
        states.owner_wake.notify_one();
    }
}

pub(super) fn tick_owned(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    map: &BundleMap,
    cells: &NativeEntryMovementCells,
    now: u64,
) {
    let Ok(slot) = states.phosphorus_trial.get_mut() else {
        return;
    };
    let Some(mut trial) = slot.take() else {
        return;
    };
    let scope = runtime.encounter_owner_scope();
    if trial.scope.0 != scope.0 || trial.world != map.overlay.base().digest() {
        *slot = Some(trial);
        return;
    }
    let retained = trial.participants.iter().any(|(actor, _)| {
        !states.is_dead(*actor)
            && runtime
                .read_actor_position(*actor)
                .is_ok_and(|at| admits_arena(at.position()))
    });
    if trial.scope != scope || trial.expires <= now || !retained {
        for &(actor, session) in &trial.participants {
            hazards::clear(runtime, states, actor, session);
        }
        trial.release(runtime, map);
    } else {
        trial
            .hazards
            .apply_curse_if_needed(runtime, states, map, cells, &trial.participants, now);
        trial.tick(runtime, states, map, cells, now);
        if let Ok(slot) = states.phosphorus_trial.get_mut() {
            *slot = Some(trial);
        }
    }
}

pub(in crate::gameplay_transport) fn owns_final_curse(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    issuer: ExactActorRef,
) -> bool {
    states.phosphorus_trial.lock().is_ok_and(|slot| {
        slot.as_ref().is_some_and(|trial| {
            trial.scope == runtime.encounter_owner_scope()
                && trial.rematches[Battle::Phosphorus.index()].actor == Some(issuer)
        })
    })
}

pub(in crate::gameplay_transport) fn root_contact(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    player: (ExactActorRef, GameSessionId),
    position: MovementLocalPosition,
    now: u64,
) -> bool {
    let hits = states.phosphorus_trial.lock().is_ok_and(|slot| {
        slot.as_ref().is_some_and(|trial| {
            trial.scope == runtime.encounter_owner_scope()
                && trial.expires > now
                && trial.participants.contains(&player)
                && trial.hazards.root_at(position, now)
        })
    });
    hits && hazards::apply_root(runtime, states, player.0, player.1, now)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TrialRules<'a> {
    cloud_pulses_s: [u64; 5],
    high_extra: usize,
    mid_extra: usize,
    high_level: u8,
    mid_level: u8,
    portal_floor: i8,
    retreat: &'a str,
    boss: &'a str,
    hall_floor: i16,
    vulnerable_us: u64,
    check_us: u64,
    replacement_us: u64,
    curse: &'a str,
    root: &'a str,
    curse_period: u64,
    root_window: u64,
    root_duration: u32,
    root_cloud_effect: u16,
    moonsilver_sentinel: &'a str,
    moonsilver_protector: &'a str,
    moonsilver_augur: &'a str,
    maior_domus_final: &'a str,
    mimar_haffar_final: &'a str,
    phosphorus_final: &'a str,
    trial_us: u64,
    rift_us: u64,
    extended_rift_us: u64,
    rift: u16,
    effect: u16,
    open_portal: u16,
    closed_portal: u16,
    sentinel_west: (i32, i32),
    sentinel_east: (i32, i32),
    protector_spawn: (i32, i32),
    maior_center: (i32, i32),
    mimar_center: (i32, i32),
    final_center: (i32, i32),
    maior_bounds: (i32, i32, i32, i32),
    mimar_bounds: (i32, i32, i32, i32),
    final_bounds: (i32, i32, i32, i32),
    retreat_tile: (u16, u16),
    exit_tile: (u16, u16),
    maior_tile: (u16, u16),
    mimar_tile: (u16, u16),
    curse_interval_ms: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TRIAL_RULES: std::sync::LazyLock<TrialRules<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/phosphorus-trial.json"
    ))
    .expect("invalid phosphorus-trial content")
});

#[test]
fn loads_trial_rules() {
    assert!(TRIAL_RULES.vulnerable_us > TRIAL_RULES.check_us);
}
