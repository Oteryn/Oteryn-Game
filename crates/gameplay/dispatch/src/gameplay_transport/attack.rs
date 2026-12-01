//! ATTACK-1b: the Channel owner's attack-target state and auto-attack swing timer (ATTACK-0 §3,
//! §4, §9; `docs/architecture/reviews/OTERYN_GAME_ATTACK0_ATTACK_TARGET_AND_AUTO_ATTACK_DECISION_2026-09-30.md`).
//!
//! One entry per (player actor, session): the held creature target, the runtime-only fight modes
//! and the in-fight deadline. A due swing is one `AutoAttack` GAME-ABILITY-01 damage plan
//! committed by the physical owner under the swing identity `(character, lease generation,
//! session, lineage, swing ordinal)`: the lineage is the `CommandRef` of the `ATTACK_TARGET`
//! command that set the target and the ordinal counts the swings of that lineage from 0.
//! ATTACK-2: the swing uses the held melee weapon's attack (fists otherwise), and the creature
//! meets it with its block budget, its source defence and its armor (§4, §5).
//! Player targets use the same physical batch with current PvP legality and durable harm.
//! RANGED-ATTACK-1 resolves ranged Item authoring alongside that melee projection: launcher
//! range and matching ammo, throwing break rules, or a wand/rod's element, bounds and mana.
//! These shots retain the same timer, target, fenced damage and skill-training owners.
//!
//! CHASE-1 (RANGED-0 §8): with `chase=CHASE` and a held target the owner steps the player towards
//! the nearest tile next to it, one Movement-owner step at a time on the player's own pacing
//! clock, along a bounded path search (`combat_attack::chase`). A client step wins: it drops the
//! route and chase re-paths at its next 1,000 ms check. `STAND` never moves the player. `secure`
//! has no creature-target effect; its PvP refusal waits for player targets (PVP-RT-1).

mod activity_transfer;
pub(super) use activity_transfer::PreparedActivityAttackStates;

mod attack_chase_search;
pub(super) mod charm_combat;
mod cyclopedia;
mod drain;
mod equipped_offence;
#[path = "attack/house_transfer.rs"]
mod house_transfer;
pub(super) mod momentum;
mod monk_shrines;
mod perfect_shot;
pub(super) mod player_block;
pub(in crate::gameplay_transport) mod ranged;
mod shared_experience;
pub(super) mod skill_training;

#[cfg(test)]
use oteryn_protocol_oteryn::attack::FightMode as WireFightMode;
use oteryn_protocol_oteryn::attack::{
    ActorCombatState, AttackIntentDisposition, ChaseMode, FightModes,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
};
#[cfg(test)]
use sha2::{Digest, Sha256};
use std::sync::{Arc, Weak};
use tokio::time::{Duration, Instant};

use super::ComposedFreshAdmission;
#[cfg(test)]
use crate::ability::RevisionSet;
#[cfg(test)]
use crate::combat_attack::TargetFacts;
use crate::combat_attack::{
    AttackConstants, AttackState, BlockBudget, CREATURE_COST, ChaseDecision, ChaseSearchBudget,
    ChaseState, FightMode, chase_search_order,
};
use crate::content::{LogicalCell, QualifiedNativeEntryRoom, native_gameplay::NativeGameplayState};
#[cfg(test)]
use crate::durability::character_equipment::EquippedItem;
use crate::durability::character_proficiency::ProficiencyDefinitions;
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::movement::CardinalStep;
pub use oteryn_gameplay_dispatch_attack::{
    SwingWeapon, WEAPON_REFRESH_MICROS, run_charm_hook, swing_weapon,
};
use oteryn_gameplay_dispatch_attack::{
    chase_ends, creature_mitigated, hex, refusal_disposition, swing_ability_occurrence, swing_draw,
    swing_occurrence, swing_plan, target_facts,
};
pub(super) use oteryn_gameplay_dispatch_attack::{chase_path_tile, sees};

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::combat_continuity::{
    ATTACK_INTENT_WINDOW, CombatContinuity,
};
pub(super) use oteryn_gameplay_dispatch_core::combat_continuity::{COMBAT_REFRESH, IntentWindow};

/// The swing weapon read from the equipment owner under `content_digest` at `read_at`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WeaponFacts {
    weapon: SwingWeapon,
    item_key: Option<String>,
    ranged: Option<Arc<ranged::RangedLoadout>>,
    content_digest: [u8; 32],
    read_at: SemanticTimeMicros,
}

use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity;
pub use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivityObservation;

/// The attack state of one player actor in one session.
#[derive(Debug, Clone)]
struct ActorAttack {
    actor: ExactActorRef,
    session: GameSessionId,
    state: AttackState<ExactActorRef, CommandRef>,
    modes: FightModes,
    expert_mode: oteryn_protocol_oteryn::pvp_expert::ExpertMode,
    /// The wire reference of the held target, as the client named it.
    target_ref: Option<EntityRef>,
    /// When the held target was set; a `pacified` applied since then clears it.
    target_set_at: SemanticTimeMicros,
    /// The swing ordinal of the next swing of the held target's lineage.
    next_ordinal: u16,
    /// CHASE-1: the chase route towards the held target (runtime-only).
    chase: ChaseState,
    /// The last swing weapon read; a swing waits while it is missing or stale.
    weapon: Option<WeaponFacts>,
    /// Bumped by every equipment move, so a read that raced one is not stored.
    weapon_epoch: u64,
    shared_experience_activity: Option<SharedExperienceActivity>,
    /// SHIELD-DEFENCE-1: the player's block budget, created at the first creature hit.
    defence_blocks: Option<BlockBudget>,
    momentum_tick_us: Option<u64>,
}

impl ActorAttack {
    fn clear_target(&mut self) {
        self.state.clear_target();
        self.target_ref = None;
        self.chase.reset();
    }
}

/// CHASE-1: how soon a step that found its actor's clock held by another connection's step in
/// flight asks again.
const STEP_IN_FLIGHT_RETRY: Duration = Duration::from_millis(50);

/// CHASE-1 (RANGED-0 §8): a player actor's pacing clock.
#[derive(Debug)]
enum StepClock {
    /// A claimed step is in flight. It holds the clock until its claimer records the step's
    /// end, or the claimer's connection is gone (its holder no longer upgrades), never by time.
    InFlight(Weak<()>),
    /// The next step is due at this instant.
    Due(Instant),
}

/// The Channel owner's attack entries. Locked after `runtime` and `spell_states`, never before.
#[derive(Debug, Default)]
pub struct ChannelAttackStates {
    entries: Vec<ActorAttack>,
    /// Drawn player impacts waiting for the spell lane to publish the exact swing.
    pending_pvp: std::collections::VecDeque<drain::PvpSwing>,
    /// At most one source-qualified Bless selection per pending player death.
    death_charms: Vec<charm_combat::DeathCharmSnapshot>,
    /// The block budget of each live creature a player has hit (ATTACK-0 §5), created at its
    /// first hit.
    blocks: Vec<(ExactActorRef, BlockBudget)>,
    /// The Channel's unsettled creature kills (ARCH-KILL-REWARD-LOGOUT-1 §1.3).
    kills: super::kill_reward::KillSettlementQueue,
    /// CHASE-1: the Channel's player chase searches in the current owner window
    /// (`RANGED0-RL-03`).
    chase_searches: ChaseSearchBudget,
    pub(super) path_budget: crate::movement::path_budget::ChannelPathBudget,
    /// CHASE-1 (RANGED-0 §8): each player actor's pacing clock, owned by the actor rather than
    /// its connection, so a client step and a chase step share one clock and a replaced or
    /// resumed connection keeps it. Only held clocks are kept.
    step_clocks: Vec<(ExactActorRef, StepClock)>,
}

impl ChannelAttackStates {
    #[cfg(test)]
    pub(super) fn test_creature_blocks(&self, actor: ExactActorRef) -> Option<u8> {
        self.blocks
            .iter()
            .find(|(target, _)| *target == actor)
            .map(|(_, budget)| budget.blocks())
    }

    pub const fn kills(&self) -> &super::kill_reward::KillSettlementQueue {
        &self.kills
    }

    /// CHASE-1: when `actor`'s pacing clock may next be claimed, if it is still held at `now`.
    pub fn step_deadline(&self, actor: ExactActorRef, now: Instant) -> Option<Instant> {
        self.step_clocks
            .iter()
            .find(|(owner, _)| *owner == actor)
            .and_then(|(_, clock)| match clock {
                StepClock::InFlight(holder) => {
                    (holder.strong_count() > 0).then(|| now + STEP_IN_FLIGHT_RETRY)
                }
                StepClock::Due(due) => (now < *due).then_some(*due),
            })
    }

    /// CHASE-1: claim `actor`'s pacing clock at `now` for one step of the connection that owns
    /// `holder`, in one check-and-set, so a replaced connection cannot step between another's
    /// commit and its recorded deadline. `Some` with when to ask again while the clock is held;
    /// otherwise the claim holds it until [`Self::record_step_deadline`] with the same holder.
    pub fn begin_step(
        &mut self,
        actor: ExactActorRef,
        holder: &Arc<()>,
        now: Instant,
    ) -> Option<Instant> {
        if let Some(due) = self.step_deadline(actor, now) {
            return Some(due);
        }
        self.step_clocks.retain(|(owner, _)| *owner != actor);
        self.step_clocks
            .push((actor, StepClock::InFlight(Arc::downgrade(holder))));
        None
    }

    /// CHASE-1: the step `holder` claimed ended at `now`; `actor`'s pacing clock is due at
    /// `due`, or free with `None`. A record without the matching claim changes nothing.
    pub fn record_step_deadline(
        &mut self,
        actor: ExactActorRef,
        holder: &Arc<()>,
        now: Instant,
        due: Option<Instant>,
    ) {
        let claimed = Arc::downgrade(holder);
        let Some(index) = self.step_clocks.iter().position(|(owner, clock)| {
            *owner == actor && matches!(clock, StepClock::InFlight(kept) if kept.ptr_eq(&claimed))
        }) else {
            return;
        };
        self.step_clocks.swap_remove(index);
        self.step_clocks.retain(|(_, clock)| match clock {
            StepClock::InFlight(kept) => kept.strong_count() > 0,
            StepClock::Due(kept) => now < *kept,
        });
        if let Some(due) = due.filter(|due| now < *due) {
            self.step_clocks.push((actor, StepClock::Due(due)));
        }
    }
}

/// CONDITIONS-0 §3.5: the actor's runtime condition slot holds a current `pacified`. An
/// actor without a slot holds no condition there.
fn pacified_slot(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    now: SemanticTimeMicros,
) -> bool {
    runtime
        .actor_conditions(actor, Some(session))
        .is_ok_and(|store| store.attack_target_gate(now.get()).is_err())
}

/// ATTACK-0 §4 (as amended by #2106): a `pacified` was applied to `actor`, in its player store
/// or its runtime condition slot, at or after `since`, whether it is still current or not.
fn pacified_applied_since(
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    since: SemanticTimeMicros,
) -> bool {
    states.get(runtime, actor, session).is_some_and(|player| {
        player
            .owned_conditions()
            .pacified_applied_since(since.get())
    }) || runtime
        .actor_conditions(actor, Some(session))
        .is_ok_and(|store| store.pacified_applied_since(since.get()))
}

impl ChannelAttackStates {
    fn index(&self, actor: ExactActorRef, session: GameSessionId) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.actor == actor && entry.session == session)
    }

    /// Drop the entries whose actor is no longer controlled by its session's slot, and the
    /// block budgets of creatures no longer live.
    fn prune(&mut self, runtime: &ChannelRuntimeV1) {
        self.death_charms.retain(|entry| {
            runtime
                .player_control_facts(entry.actor, entry.session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        });
        self.kills.prune_proficiency(runtime);
        self.entries.retain(|entry| {
            runtime
                .player_control_facts(entry.actor, entry.session)
                .is_ok()
                || runtime
                    .house_player_control_facts(entry.actor, entry.session)
                    .is_ok()
        });
        self.blocks
            .retain(|(creature, _)| runtime.contains_live_creature(*creature));
    }

    /// The equipment epoch of `actor` when it holds a target whose swing weapon is missing,
    /// read under another digest or older than [`WEAPON_REFRESH_MICROS`]; `None` when no read
    /// is due.
    fn weapon_read_due(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        digest: &[u8; 32],
        now: SemanticTimeMicros,
    ) -> Option<u64> {
        let entry = &self.entries[self.index(actor, session)?];
        entry.state.target()?;
        let fresh = entry.weapon.as_ref().is_some_and(|facts| {
            &facts.content_digest == digest
                && now
                    .elapsed_since(facts.read_at)
                    .is_ok_and(|age| age < WEAPON_REFRESH_MICROS)
        });
        (!fresh).then_some(entry.weapon_epoch)
    }

    /// Store a swing weapon read that began at `epoch`; dropped when a move came since.
    fn store_weapon(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        epoch: u64,
        facts: WeaponFacts,
    ) {
        if let Some(index) = self.index(actor, session) {
            let entry = &mut self.entries[index];
            if entry.weapon_epoch == epoch {
                entry.weapon = Some(facts);
            }
        }
    }

    /// An equipment move of `actor`: its swing weapon must be read again.
    /// Clear the held target of `actor` in `session`, if it has an entry.
    fn clear_target_of(&mut self, actor: ExactActorRef, session: GameSessionId) {
        if let Some(index) = self.index(actor, session) {
            self.entries[index].clear_target();
        }
    }

    pub fn forget_weapon(&mut self, actor: ExactActorRef, session: GameSessionId) {
        if let Some(index) = self.index(actor, session) {
            let entry = &mut self.entries[index];
            entry.weapon = None;
            entry.weapon_epoch = entry.weapon_epoch.wrapping_add(1);
        }
    }

    /// The entry of a currently placed `actor` in `session`, created on first use.
    fn entry(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&mut ActorAttack> {
        runtime.player_control_facts(actor, session).ok()?;
        let index = match self.index(actor, session) {
            Some(index) => index,
            None => {
                self.prune(runtime);
                // SPAWN-CEILINGS-1 (Codex 4242381774): one entry per controlled player slot,
                // which `prune` keeps, so the carrier's slots bound it; the old
                // `AI01-ACTIVE-ACTORS` 256 refused the 257th player of a Channel built for 500.
                if self.entries.len() >= runtime.actor_slot_capacity() {
                    return None;
                }
                self.entries.push(ActorAttack {
                    actor,
                    session,
                    state: AttackState::default(),
                    modes: FightModes::DEFAULT,
                    expert_mode: oteryn_protocol_oteryn::pvp_expert::ExpertMode::Dove,
                    target_ref: None,
                    target_set_at: SemanticTimeMicros::from_micros(0),
                    next_ordinal: 0,
                    chase: ChaseState::default(),
                    weapon: None,
                    weapon_epoch: 0,
                    shared_experience_activity: None,
                    defence_blocks: None,
                    momentum_tick_us: None,
                });
                self.entries.len() - 1
            }
        };
        self.entries.get_mut(index)
    }

    /// One `ATTACK_TARGET` intent (§3). `None` stops attacking. A new target starts the lineage
    /// of command `command_id` at ordinal 0; a refused target leaves the held one unchanged.
    #[allow(clippy::too_many_arguments)]
    pub fn set_target(
        &mut self,
        runtime: &ChannelRuntimeV1,
        room: Option<&QualifiedNativeEntryRoom>,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
        target: Option<EntityRef>,
        command_id: u64,
    ) -> AttackIntentDisposition {
        let Some(entry) = self.entry(runtime, actor, session) else {
            return AttackIntentDisposition::Rejected;
        };
        let Some(target_ref) = target else {
            entry.clear_target();
            return AttackIntentDisposition::Ok;
        };
        // CONDITIONS-0 §3.5: `pacified` refuses setting a target before every other check.
        if pacified_slot(runtime, actor, session, now) {
            return AttackIntentDisposition::Rejected;
        }
        let Some(room) = room else {
            return AttackIntentDisposition::Rejected;
        };
        let Ok(command) = CommandId::new(command_id) else {
            return AttackIntentDisposition::Rejected;
        };
        if runtime
            .actor_staff_visibility(actor)
            .is_ok_and(|flags| flags.0)
        {
            return AttackIntentDisposition::Rejected;
        }
        let visible = runtime.visible_entities();
        let named = |actor: ExactActorRef, generation: u64| {
            actor.placement_identity() == target_ref.identity && generation == target_ref.generation
        };
        if visible
            .players
            .iter()
            .any(|p| p.actor == actor && named(p.actor, p.generation))
        {
            return AttackIntentDisposition::TargetNotACreature;
        }
        let Some(creature) = visible
            .creatures
            .iter()
            .find(|c| named(c.actor, c.generation))
            .map(|c| c.actor)
            .or_else(|| {
                visible
                    .players
                    .iter()
                    .find(|p| named(p.actor, p.generation))
                    .map(|p| p.actor)
            })
        else {
            return AttackIntentDisposition::TargetNotVisible;
        };
        let Some(facts) = target_facts(runtime, room, actor, session, creature, now) else {
            return AttackIntentDisposition::Rejected;
        };
        let previous = entry.state.target();
        match entry
            .state
            .set_target(creature, CommandRef::new(session, command), &facts)
        {
            Ok(()) => {
                entry.target_ref = Some(target_ref);
                entry.target_set_at = now;
                entry.next_ordinal = 0;
                // RANGED0-RL-08: only a target change clears the route and the refused cells;
                // reselecting the held target keeps them for their TTL.
                if previous != Some(creature) {
                    entry.chase.reset();
                }
                AttackIntentDisposition::Ok
            }
            Err(refusal) => refusal_disposition(refusal),
        }
    }

    /// One `FIGHT_MODES` intent: runtime-only, never persisted (§9).
    pub fn set_modes(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        modes: FightModes,
    ) -> bool {
        match self.entry(runtime, actor, session) {
            Some(entry) => {
                // The legacy stance is echoed for wire compatibility. Chase and secure
                // mode are the combat settings that can affect the current route.
                if modes.chase != entry.modes.chase
                    || modes.secure != entry.modes.secure
                    || modes.chase != ChaseMode::Chase
                {
                    entry.chase.reset();
                }
                entry.modes = modes;
                true
            }
            None => false,
        }
    }

    pub(super) fn expert_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> oteryn_protocol_oteryn::pvp_expert::ExpertFightModes {
        self.index(actor, session)
            .map_or_else(Default::default, |i| {
                let entry = &self.entries[i];
                oteryn_protocol_oteryn::pvp_expert::ExpertFightModes {
                    modes: entry.modes,
                    expert: entry.expert_mode,
                }
            })
    }

    pub(super) fn set_expert_modes(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> bool {
        if !self.set_modes(runtime, actor, session, modes.modes) {
            return false;
        }
        let Some(entry) = self.entry(runtime, actor, session) else {
            return false;
        };
        if entry.expert_mode != modes.expert {
            entry.chase.reset();
        }
        entry.expert_mode = modes.expert;
        true
    }

    /// The `ACTOR_COMBAT_STATE` of `actor` at `now`; the defaults when it holds no entry.
    pub fn combat_state(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> ActorCombatState {
        match self.index(actor, session).map(|index| &self.entries[index]) {
            Some(entry) => ActorCombatState {
                target: entry.target_ref,
                modes: entry.modes,
                in_fight: entry.state.in_fight(now),
            },
            None => ActorCombatState {
                target: None,
                modes: FightModes::DEFAULT,
                in_fight: false,
            },
        }
    }

    pub(super) fn party_attack_state(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&AttackState<ExactActorRef, CommandRef>> {
        self.index(actor, session).map(|i| &self.entries[i].state)
    }

    /// The running in-fight deadline of `actor` (`ATTACK0-RL-03`): a logout is refused and a
    /// closed client stays in the world until it ends.
    pub fn in_fight_until(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<SemanticTimeMicros> {
        let entry = &self.entries[self.index(actor, session)?];
        entry
            .state
            .in_fight(now)
            .then(|| entry.state.in_fight_until())
            .flatten()
    }

    /// ATTACK-0 §4 (as amended by #2106): applying `pacified` clears the held target. The
    /// condition appliers run under `runtime` and `spell_states` without this owner, so the clear
    /// lands under the attack guard before the held target is read, sent or swung: the caster's
    /// own cast completion and every reader settle it first. The condition store keeps the
    /// latest application time past the gate's expiry, so a target held across a `pacified` that
    /// ended before any reader ran is cleared as well. Returns whether a target was cleared.
    pub fn settle_pacified_target(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let Some(index) = self.index(actor, session) else {
            return false;
        };
        let entry = &mut self.entries[index];
        if entry.state.target().is_none()
            || !pacified_applied_since(runtime, states, actor, session, entry.target_set_at)
        {
            return false;
        }
        entry.clear_target();
        true
    }

    /// A previously selected player ceases to be a target when invisibility starts.
    pub(in crate::gameplay_transport) fn settle_invisible_target(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        if let Some(index) = self.index(actor, session)
            && self.entries[index]
                .state
                .target()
                .is_some_and(|target| states.player_hidden_from(runtime, actor, target, now))
        {
            self.entries[index].clear_target();
        }
    }

    /// Stop attacking (reconnect, control loss); the in-fight deadline is kept (§3 Reconnect).
    pub fn clear_target(&mut self, actor: ExactActorRef, session: GameSessionId) {
        if let Some(index) = self.index(actor, session) {
            self.entries[index].clear_target();
        }
    }

    /// Whether a creature may resolve `actor` as its melee target, and if so whether re-entry
    /// protection covers it. A closed client held in the world by its in-fight deadline
    /// (ATTACK0-RL-03) stays a target with no re-entry window, so a hit extends the hold; any
    /// other actor under control loss is no target. S15a: the fresh-login period counts as
    /// protection here as well (Crystal `monster.cpp:1014`, `checkLoginDelay`).
    pub fn creature_target_protection(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<bool> {
        match runtime.current_player_monster_target_protection(actor, session, now.get()) {
            Ok(protected) => Some(protected),
            Err(_) => {
                runtime
                    .player_control_facts(actor, session)
                    .ok()?
                    .control_loss?;
                self.in_fight_until(actor, session, now)?;
                Some(false)
            }
        }
    }

    /// A creature hit `actor`: the in-fight deadline runs from `now`.
    pub fn record_hit_taken(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        self.record_in_fight(runtime, actor, session, now);
    }

    /// Start or extend the existing fight window at the committed action time.
    pub(super) fn record_in_fight(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        let Some(constants) = AttackConstants::checked_in() else {
            return;
        };
        if let Some(entry) = self.entry(runtime, actor, session) {
            entry.state.record_hit(now, constants.in_fight_micros());
        }
    }
}

impl ChannelAttackStates {
    /// CHASE-1 (RANGED-0 §8): the step the chase of `actor` takes now, if any. Chase runs only
    /// with `chase=CHASE`, a held target that is alive, visible and on the attacker's floor,
    /// neither side in a protection zone, and no re-entry protection on the attacker; otherwise
    /// its route is dropped. `path_tile` says whether a cell is a path tile of the Channel; a
    /// creature on it costs [`CREATURE_COST`] more. The route comes from the Channel's search
    /// drain, never from a search of this call's own.
    pub fn chase_decision(
        &mut self,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
        path_tile: impl Fn(MovementLocalPosition) -> bool,
    ) -> Option<CardinalStep> {
        let index = self.index(actor, session)?;
        let entry = &mut self.entries[index];
        let chasing = entry.modes.chase == ChaseMode::Chase;
        let Some(target) = entry.state.target().filter(|_| chasing) else {
            entry.chase.reset();
            return None;
        };
        // The target stays held here, so only its route goes (RANGED-0 §8, `RANGED0-RL-08`).
        let Some((from, to)) = chase_ends(runtime, room, actor, session, target, now) else {
            entry.chase.hold();
            return None;
        };
        entry.chase.prepare(now.get(), from, to)?;
        self.drain_chase_searches(runtime, room, now, &path_tile);
        match self.entries[index].chase.next_step(from) {
            ChaseDecision::Step(step) => Some(step),
            ChaseDecision::Hold => None,
        }
    }

    /// CHASE-1: a client step wins over the chase; its route is dropped and it re-paths at its
    /// next 1,000 ms check.
    pub fn chase_yield_to_client(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        if let Some(index) = self.index(actor, session) {
            self.entries[index].chase.yield_to_client(now.get());
        }
    }

    /// CHASE-1: whether `actor`'s chase has a due search the Channel budget has not admitted
    /// yet (`RANGED0-RL-03`), which its connection retries in the next owner window.
    pub fn chase_search_waiting(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.index(actor, session)
            .is_some_and(|index| self.entries[index].chase.search_waiting_since().is_some())
    }

    /// CHASE-1: the chase step the Movement owner just refused at `now` drops the route. When it
    /// refused it as `blocked`, the refused cell also stays out of the next searches; any other
    /// refusal is transient and leaves the cell a path tile.
    pub fn chase_step_refused(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
        blocked: bool,
    ) {
        if let Some(index) = self.index(actor, session) {
            let chase = &mut self.entries[index].chase;
            if blocked {
                chase.step_blocked(now.get());
            } else {
                chase.step_refused();
            }
        }
    }
}

/// CHASE-1: the actor-id order of `RANGED0-RL-03` within one Channel.
const fn actor_order(actor: ExactActorRef) -> (u32, u64) {
    (actor.actor_local_id(), actor.actor_local_generation())
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// CHASE-1 (RANGED-0 §8): the chase step of `actor` due now, if any, taken as one ordinary
    /// paced step through the Movement owner, which revalidates it like a client step. A step
    /// that does not move drops the route. `None` when the chase takes no step.
    pub(in crate::gameplay_transport) async fn chase_step_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(super::StepOutcome, Option<Duration>)> {
        use super::FreshAdmissionAuthority as _;
        let room = self.rooms().gate_chase_step()?;
        let step = {
            // Lock order: runtime, spell states, door, then attack.
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            // DEATH-2 §4.2: a dead player takes no input, the chase included.
            if states.is_dead(actor) {
                return None;
            }
            // The same closed doors a player step reads (`paced_step`).
            let (none, bundle_doors, legacy);
            let blocking: &dyn crate::map::floor::CellBlocker = if self
                .rooms()
                .gate_source_world()
                .is_some_and(|room| room.source_world().is_some())
            {
                none = std::collections::BTreeSet::<LogicalCell>::new();
                &none
            } else if let Some(map) = self.bundle_map() {
                bundle_doors = crate::map::floor::BundleDoors(&map.facts);
                &bundle_doors
            } else {
                legacy = self.door.lock().await.blocking_cells().clone();
                &legacy
            };
            let cells = self.movement_cells();
            let mut attack = self.states.attack.lock().await;
            // Owner time is read once the locks that serialize chase decisions are held, so the
            // Channel search budget sees its windows in order (`RANGED0-RL-03`).
            let now = self.owner_now();
            // ATTACK-0 §4: a `pacified` applied over the held target clears it before the chase
            // reads it.
            attack.settle_pacified_target(&runtime, &states, actor, session);
            attack.settle_invisible_target(&runtime, &states, actor, session, now);
            attack.chase_decision(&runtime, room, actor, session, now, |cell| {
                chase_path_tile(cells, blocking, cell)
            })?
        };
        let direction = match step {
            CardinalStep::North => super::StepDirection::North,
            CardinalStep::East => super::StepDirection::East,
            CardinalStep::South => super::StepDirection::South,
            CardinalStep::West => super::StepDirection::West,
            CardinalStep::NorthEast => super::StepDirection::NorthEast,
            CardinalStep::SouthEast => super::StepDirection::SouthEast,
            CardinalStep::SouthWest => super::StepDirection::SouthWest,
            CardinalStep::NorthWest => super::StepDirection::NorthWest,
        };
        let (outcome, duration) = self.paced_step(actor, session, direction).await;
        if outcome.moved_to.is_none() {
            let blocked = outcome.disposition == super::StepDisposition::Blocked;
            // The refused cell's 2 s starts when the refusal returned (`RANGED0-RL-08`).
            let mut attack = self.states.attack.lock().await;
            let now = self.owner_now();
            attack.chase_step_refused(actor, session, now, blocked);
        }
        Some((outcome, duration))
    }
    /// CHASE-1: the actor-owned pacing deadline of `actor` still ahead of now.
    pub(in crate::gameplay_transport) async fn actor_step_deadline_now(
        &self,
        actor: ExactActorRef,
    ) -> Option<Instant> {
        self.states
            .attack
            .lock()
            .await
            .step_deadline(actor, Instant::now())
    }
    /// CHASE-1: claim `actor`'s pacing clock for one step; `Some` when it is still held.
    pub(in crate::gameplay_transport) async fn begin_actor_step_now(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
    ) -> Option<Instant> {
        self.states
            .attack
            .lock()
            .await
            .begin_step(actor, holder, Instant::now())
    }
    /// CHASE-1: the claimed step ended; `actor`'s pacing clock is now due at `due`, or free.
    pub(in crate::gameplay_transport) async fn record_actor_step_deadline_now(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
        due: Option<Instant>,
    ) {
        self.states
            .attack
            .lock()
            .await
            .record_step_deadline(actor, holder, Instant::now(), due);
    }
    /// CHASE-1: whether `actor`'s chase search waits for a later owner window.
    pub(in crate::gameplay_transport) async fn chase_search_waiting_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.states
            .attack
            .lock()
            .await
            .chase_search_waiting(actor, session)
    }
    /// CHASE-1: a client step of `actor` wins over its chase.
    pub(in crate::gameplay_transport) async fn chase_yield_to_client(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        let now = self.owner_now();
        self.states
            .attack
            .lock()
            .await
            .chase_yield_to_client(actor, session, now);
    }
    /// Read the swing weapon of this connection's `actor` from the equipment owner when its
    /// held target's swings need one ([`ChannelAttackStates::weapon_read_due`]). A failed read
    /// stores nothing, so the swings wait (fail closed).
    pub(in crate::gameplay_transport) async fn refresh_attack_weapon(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.refresh_attack_weapon_at_time(actor, session, None)
            .await;
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn refresh_attack_weapon_at(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        self.refresh_attack_weapon_at_time(actor, session, Some(now))
            .await;
    }

    async fn refresh_attack_weapon_at_time(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: Option<SemanticTimeMicros>,
    ) {
        let Some(content) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return;
        };
        let requested_at = now.unwrap_or_else(|| self.owner_now());
        let digest = self
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        let Some(epoch) =
            self.states
                .attack
                .lock()
                .await
                .weapon_read_due(actor, session, &digest, requested_at)
        else {
            return;
        };
        let Some(equipment) = super::equipment_move::read_current_equipment(self, session).await
        else {
            return;
        };
        let read_at = now.unwrap_or_else(|| self.owner_now());
        if equipment.content_digest != digest || content.source_digest() != digest {
            return;
        }
        let weights = super::item_ref_admission::NativeItemWeights(content);
        let quiver_entries = if equipment.items.iter().any(|item| {
            matches!(item.slot, 6 | 10)
                && crate::durability::item_loop_move::ItemLoopContent::is_quiver(
                    &weights,
                    &item.definition,
                )
        }) {
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                self.root.clone(),
            )
            .current_session_at(session)
            .await;
            let Some(fence) = current
                .ok()
                .and_then(|current| super::item_fence_of(current.0))
            else {
                return;
            };
            let Some(entries) = self
                .root
                .read_quiver_ammunition(
                    self.character,
                    self.holder,
                    &fence,
                    equipment.clone(),
                    &super::item_ref_admission::NativeItemWeights(content),
                )
                .await
                .ok()
            else {
                return;
            };
            entries
        } else {
            Vec::new()
        };
        let Some(ranged) = ranged::loadout(content, &equipment, &quiver_entries) else {
            return;
        };
        let Some(weapon) = swing_weapon(content, &equipment.items) else {
            return;
        };
        let item_key = self.proficiency_catalogue.as_ref().and_then(|catalogue| {
            equipment
                .items
                .iter()
                .filter(|item| matches!(item.slot, 5 | 6 | 10))
                .find_map(|item| {
                    catalogue
                        .resolve_weapon(&item.definition.production_key)
                        .map(|value| value.canonical_item_key)
                })
        });
        if let Some(catalogue) = self.proficiency_catalogue.as_ref()
            && let Ok((current, _)) =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    self.root.clone(),
                )
                .current_session_at(session)
                .await
            && let Ok(character) =
                crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
            && let Ok((tracks, _)) = self
                .root
                .read_character_proficiency_with_definitions(
                    self.character,
                    character,
                    None,
                    std::sync::Arc::clone(catalogue) as std::sync::Arc<dyn ProficiencyDefinitions>,
                )
                .await
            && let Ok(mut sessions) = self.states.proficiencies.lock()
        {
            let owner = sessions.entry(session).or_default();
            for stored in tracks {
                if let Some(track) = catalogue.live_track(&stored) {
                    owner.install_track(stored.state.item_key().to_owned(), track);
                }
            }
            if let Some(key) = item_key.as_deref()
                && owner.track(key).is_none()
                && let Some(track) = catalogue.empty_track(key)
            {
                owner.install_track(key, track);
            }
        }
        self.states.attack.lock().await.store_weapon(
            actor,
            session,
            epoch,
            WeaponFacts {
                weapon,
                item_key,
                ranged,
                content_digest: digest,
                read_at,
            },
        );
        let _ = self.refresh_cyclopedia_combat(actor, session, None).await;
    }
}

#[cfg(test)]
#[path = "channel_owner_auto_attack_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "attack_gate_tests.rs"]
pub(super) mod gate_tests;
