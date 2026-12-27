//! Ordered phases of the Channel owner's auto-attack pass.

mod melee_damage;

#[path = "swing_skip.rs"]
mod swing_skip;
pub(super) use swing_skip::SwingSkips;

use super::super::pvp_live::StagedPvpEquipment;
use super::entries::SwingCaller;
use super::shared_experience::aggressive_monster;
use super::skill_training::{TrainingDue, swing_block, swing_family, train_hit};
use super::*;
use super::{
    charm_combat::{self, AutoAttackTarget},
    equipped_offence,
};
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::ability::exact_actor_resolution::{ExactActorProposal, resolve_exact_actor};
use crate::combat_attack::{SwingPoll, player_fist_formula, player_melee_formula};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::foundation::CharacterId;
use crate::foundation::owner_timer::SemanticTimeMicros as OwnerTime;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::kill_reward::KillSettlementQueue;
use crate::gameplay_transport::monster_reflection::MonsterReflection;
use crate::gameplay_transport::node_metrics::{RuntimeGuard, RuntimeUser, wait_runtime};
use crate::gameplay_transport::task_board::bounty_talisman;
use crate::spell::cast::{CharacterCastFacts, SwingSkills};
use crate::spell::combat_execution::actor_atom;
use crate::spell::formula::FormulaInputs;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::attack::formulas::player_monk_formula;
use oteryn_gameplay_combat_rules::attack::target::Swing;
use oteryn_gameplay_combat_rules::elite_bounty;
use oteryn_gameplay_combat_rules::resolution::{
    creature_melee_mitigation, creature_physical_resistance, creature_physically_immune,
    equipped_offence::{CRITICAL_ROLL_MAX, CRITICAL_ROLL_MIN, EquippedOffence},
    swing_mitigated,
};
use oteryn_gameplay_items::equipment_effects::apply_protection;
use oteryn_gameplay_progression::charm_effects::{
    CharmAttackerFacts, CharmEffectOutcome, CharmHookEvent,
};
use oteryn_gameplay_progression::hit_training::HitBlock;
use sha2::Digest;
use std::collections::BTreeMap;

pub(super) type PvpEquipment = BTreeMap<[u8; 16], StagedPvpEquipment>;

#[derive(Debug, Clone)]
pub(super) struct SelectedSwing {
    pub(super) target: ExactActorRef,
    pub(super) character_facts: CharacterCastFacts,
    pub(super) skills: SwingSkills,
    pub(super) weapon: WeaponFacts,
    pub(super) swing: Swing<ExactActorRef, CommandRef>,
    pub(super) ordinal: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CompanionHit {
    creature: ExactActorRef,
    think: u64,
    spell: Option<creature_blow::SpellBlow>,
}

/// A PvP swing the attacker's pass drew for a player target; its defence is met after
/// the pass (PVP-DEFENCE-1).
#[derive(Debug, Clone)]
pub(super) struct PvpSwing {
    primary: ExactActorRef,
    /// The attacker's creature that dealt the hit, and the think it chose it in. Absent for a
    /// swing of the attacker itself.
    companion: Option<CompanionHit>,
    /// What the hit of the creature leaves on a player it hurt.
    conditions: Vec<crate::foundation::ConditionDefinition>,
    target_session: GameSessionId,
    leech: Option<crate::spell::delayed_execution::SpellLeechTarget>,
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) extension: bool,
    pub(super) train: bool,
    pub(super) target: ExactActorRef,
    pub(super) lineage: CommandRef,
    pub(super) ordinal: u16,
    pub(super) components: (i64, i64, crate::content::ProjectV2RangedElement),
    pub(super) outgoing_percent: i32,
    modifiers: HitModifiers,
    /// The committed magnitude, the HP it took from the target, and the block it met.
    pub(super) committed_impact: Option<(i64, Option<std::num::NonZeroU64>, Option<PvpBlock>)>,
    /// The swing's critical or fatal hit effect, shown once its damage commits.
    pub(super) effect: Option<u16>,
    pub(super) revision: &'static str,
    pub(super) weapon: WeaponFacts,
    pub(super) attacker: CharacterId,
    pub(super) generation: u64,
}

// Inspect a clone: a missing source name read must not consume the real swing
// deadline/ordinal or draw any RNG. Cleave uses its existing exact target selector.
fn native_health_swing_targets(
    entry: &ActorAttack,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    digest: [u8; 32],
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Result<Vec<ExactActorRef>, ()> {
    let mut targets = swing_candidate_targets(entry, runtime, states, room, digest, now, constants);
    targets.retain(|target| runtime.contains_live_creature(*target));
    let mut required = Vec::new();
    for target in targets {
        if runtime.companion_snapshot(target).is_err() {
            let key = std::str::from_utf8(
                runtime
                    .current_live_creature_identity(target)
                    .map_err(|_| ())?,
            )
            .map_err(|_| ())?;
            if crate::content::native_monster_callbacks::requires_native_health_event(key) {
                return Err(());
            }
            continue;
        }
        if runtime.native_health_event(target).map_err(|_| ())?.is_some_and(|event| {
            event.kind() == crate::content::native_monster_callbacks::NativeHealthEventKind::HealthForgotten
        }) && !required.contains(&target) {
            required.push(target);
        }
    }
    Ok(required)
}

fn swing_candidate_targets(
    entry: &ActorAttack,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    digest: [u8; 32],
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Vec<ExactActorRef> {
    // A held swing that is not yet due selects nothing; skip the clone and preview.
    if entry
        .state
        .next_due(constants.attack_interval_micros())
        .is_some_and(|due| now < due)
    {
        return Vec::new();
    }
    let mut preview = entry.clone();
    let Some(selected) = select_swing(&mut preview, runtime, states, room, digest, now, constants)
    else {
        return Vec::new();
    };
    let mut targets = equipped_offence::cleave_targets(&preview, &selected, runtime, room, now);
    targets.extend(ranged::possible_area_targets(
        &preview, &selected, runtime, room, now,
    ));
    targets.push(selected.target);
    targets
}

/// Identify the exact held target and command that require Soul War caster DATA.
fn soul_war_swing_source(
    entry: &ActorAttack,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Option<(ExactActorRef, CommandRef)> {
    let (target, lineage) = entry.state.held_target_lineage()?;
    if entry
        .state
        .next_due(constants.attack_interval_micros())
        .is_some_and(|due| due > now)
        || !content.qualifies_soul_war_callbacks(runtime.content_pin().server_artifact_digest())
        || runtime
            .player_control_facts(entry.actor, entry.session)
            .ok()?
            .control_loss
            .is_some()
    {
        return None;
    }
    let snapshot = runtime.companion_snapshot(target).ok()?;
    content.policies().soul_war_health_policy(
        &snapshot.state.policy.definition_key,
        &snapshot.state.policy.definition_revision,
    )?;
    Some((target, lineage))
}

fn observe_native_attack_health(
    runtime: &ChannelRuntimeV1,
    names: Option<&crate::gameplay_transport::source_names::NativeHealthNamesData>,
    target: ExactActorRef,
) -> Result<Option<crate::foundation::NativeHealthChangeObservation>, ()> {
    match names {
        Some(names) => names.observe(runtime, target),
        None => match runtime.observe_native_health_change(
            target,
            &|_: crate::foundation::ExactActorRef,
              _: crate::foundation::MovementPositionSnapshot| None,
        ) {
            Ok(None) => Ok(None),
            Ok(Some(_)) | Err(_) => Err(()),
        },
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static CLEAR_RANGED_TARGET_AFTER_PAYMENT: GameSessionId;
}

/// Swings the combat tick could not make, reported to the owner of their scope.
#[derive(Debug, Default)]
pub(super) struct StarvedSwings {
    /// The time of the reporting pass, when it had one of its own.
    now: std::sync::Mutex<Option<SemanticTimeMicros>>,
    wake: tokio::sync::Notify,
}

impl StarvedSwings {
    fn report(&self, now: Option<SemanticTimeMicros>) {
        *self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = now;
        self.wake.notify_one();
    }

    async fn reported(&self) -> Option<SemanticTimeMicros> {
        self.wake.notified().await;
        *self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

type AttackOwners<'a> = (
    RuntimeGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, ChannelSpellStates>,
    tokio::sync::MutexGuard<'a, LocalObjectRuntime>,
    tokio::sync::MutexGuard<'a, ChannelAttackStates>,
);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// One owner pass over every held target: at most one swing per attacker (`DEADLINE_STATE`
    /// catch-up), never a backlog. Fixtures drive their swings with it.
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drain_auto_attacks(&self) {
        self.drain_auto_attacks_at_time(None, SwingCaller::Every)
            .await;
    }

    /// The combat tick of one connection. The first tick after a due time makes that swing for
    /// the whole Channel; a tick that finds none due makes no pass. The Bounty state of the own
    /// session stays as fresh as its tick while its copy is proven.
    pub(in crate::gameplay_transport) async fn tick_auto_attacks(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.drain_auto_attacks_at_time(None, SwingCaller::Tick(session))
            .await;
        let attacks = {
            let attack = self.states.attack.lock().await;
            attack.index(actor, session).is_some_and(|index| {
                let entry = &attack.entries[index];
                entry.state.target().is_some() && entry.weapon.is_some()
            })
        };
        if attacks && self.states.owner_copies.note(session).proven() {
            self.root
                .with_periodic_lock_budget(self.swing_talisman(actor, session))
                .await;
        }
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drain_auto_attacks_at(
        &self,
        now: SemanticTimeMicros,
    ) {
        self.drain_auto_attacks_at_time(Some(now), SwingCaller::Every)
            .await;
    }

    // Preserve the owner order without blocking position readers behind a lower owner.
    pub(in crate::gameplay_transport) async fn lock_attack_owners(&self) -> AttackOwners<'_> {
        let wait = wait_runtime(RuntimeUser::Attack);
        loop {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                drop(runtime);
                drop(self.states.spell_states.lock().await);
                continue;
            };
            let Ok(objects) = self.door.try_lock() else {
                drop(states);
                drop(runtime);
                drop(self.door.lock().await);
                continue;
            };
            let Ok(attack) = self.states.attack.try_lock() else {
                drop(objects);
                drop(states);
                drop(runtime);
                drop(self.states.attack.lock().await);
                continue;
            };
            return (wait.held(runtime), states, objects, attack);
        }
    }

    async fn drain_auto_attacks_at_time(
        &self,
        now: Option<SemanticTimeMicros>,
        caller: SwingCaller,
    ) {
        let mut starved = false;
        Box::pin(self.auto_attack_turn(now, caller, &mut starved)).await;
        if starved {
            // The combat tick runs in a player's connection, which answers nothing meanwhile.
            // The scope's owner waits for the write connection instead of this pass.
            let swings = Arc::clone(&self.states.attack.lock().await.starved);
            swings.report(now);
        }
    }

    /// Makes the swings that found the write connection busy, now with a place in its queue.
    /// The combat tick is background work and may take none, so on a busy channel its single
    /// attempt loses to the waiting owners every time and an arrow never leaves the bow. One
    /// owner per scope: a pass runs every attacker that is due. Runs until it is dropped.
    pub(in crate::gameplay_transport) async fn run_starved_swings(&self) {
        let swings = Arc::clone(&self.states.attack.lock().await.starved);
        loop {
            let now = swings.reported().await;
            self.fire_starved_swings(now).await;
        }
    }

    /// The wait holds neither the lane nor a guard and is bounded by the command window. Swings
    /// that are still due after it are reported by the next combat tick.
    async fn fire_starved_swings(&self, now: Option<SemanticTimeMicros>) {
        use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, HOLDER_RETRY_FLOOR};
        crate::durability::DurabilityRoot::with_holder_owner(Box::pin(async move {
            let deadline = Instant::now() + COMMAND_HOLDER_WINDOW;
            let Some(_place) = self.root.holder_waiter_by(deadline) else {
                return;
            };
            loop {
                let earliest = Instant::now() + HOLDER_RETRY_FLOOR;
                if !self.root.wait_holder_turn(earliest, deadline).await
                    || Instant::now() >= deadline
                {
                    return;
                }
                let mut starved = false;
                self.auto_attack_turn(now, SwingCaller::Starved, &mut starved)
                    .await;
                if !starved {
                    return;
                }
            }
        }))
        .await;
    }

    /// One pass. `starved` tells that a due swing was not made because the write connection was
    /// busy; that swing kept its clock, its ordinal and its ammunition.
    async fn auto_attack_turn(
        &self,
        now: Option<SemanticTimeMicros>,
        caller: SwingCaller,
        starved: &mut bool,
    ) {
        // In a hold nobody hits. A due swing keeps its clock and is made once after it.
        if self.stands_still() {
            return;
        }
        let Some(constants) = AttackConstants::checked_in() else {
            return;
        };
        let interval = constants.attack_interval_micros();
        // An exit before the attackers are visited leaves every due swing. It names its step.
        let (rows, mut pass) = {
            let mut attack = self.states.attack.lock().await;
            let claimed_at = now.unwrap_or_else(|| self.owner_now());
            let Some(rows) = attack.entries.claim(caller, claimed_at, interval) else {
                return;
            };
            let pass = swing_skip::DueSwing::of_pass(
                &attack.skips,
                rows.swinging(&attack.entries),
                claimed_at,
                interval,
            );
            (rows, pass)
        };
        pass.at("pass_room");
        let Some(room) = self.rooms().gate_auto_attack() else {
            return;
        };
        pass.at("pass_content");
        let Some(active) = self.active_generation else {
            return;
        };
        let Some(content) = active.native_gameplay() else {
            return;
        };
        pass.at("pass_source_map");
        // A genuine Cloak hit has a synchronous source Item callback. Prepare
        // its existing map owner before retaining the physical lane for the hit.
        let cloak_target = {
            let runtime = self.runtime.lock().await;
            let attack = self.states.attack.lock().await;
            rows.swinging(&attack.entries)
                .into_iter()
                .filter_map(|entry| entry.state.target())
                .any(|target| {
                    runtime.matches_live_creature_identity(
                        target,
                        crate::gameplay_transport::actor_spell::cloak_of_terror(),
                    )
                })
        };
        if cloak_target && !self.ensure_source_map_initialized().await {
            return;
        }
        // Preview due swings and retain targets of queued impacts before taking the lane.
        // The real pass selects again and retries a target whose sample is missing or stale.
        let candidate_now = now.unwrap_or_else(|| self.owner_now());
        let (digest, candidates) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let attack = self.states.attack.lock().await;
            let digest = runtime.content_pin().server_artifact_digest();
            let mut candidates = BTreeMap::new();
            let mut add = |target: ExactActorRef| {
                if let Ok((session, _)) = runtime.present_player_lease(target) {
                    candidates.insert(target.placement_identity(), (target, session));
                }
            };
            for hit in &attack.pending_pvp {
                if hit.committed_impact.is_none() {
                    add(hit.target);
                }
            }
            for entry in rows.swinging(&attack.entries) {
                for target in swing_candidate_targets(
                    entry,
                    &runtime,
                    &states,
                    room,
                    digest,
                    candidate_now,
                    constants,
                ) {
                    add(target);
                }
            }
            (digest, candidates)
        };
        let mut equipment = PvpEquipment::new();
        for (key, (target, session)) in candidates {
            if let Ok(Some(read)) = self.stage_pvp_equipment(target, session, digest).await {
                equipment.insert(key, read);
            }
        }
        #[cfg(test)]
        super::super::pvp_live::faults::equipment_read(
            super::super::pvp_live::faults::EquipmentCheckpoint::DrainStaged,
        )
        .await;
        // Soul War source DATA for held lineages is read before the Channel
        // runtime and the spell lane are taken. Each swing revalidates it below.
        use crate::durability::admission_journal::party_target_binding::observe_current_visible_actor_for_source_read;
        let (scope_binding, source_lineages, source_observations) = {
            let (runtime, states, _objects, attack) = self.lock_attack_owners().await;
            let mut lineages = BTreeMap::new();
            let mut observations = Vec::new();
            for entry in rows.swinging(&attack.entries) {
                if let Some(target_lineage) =
                    soul_war_swing_source(entry, &runtime, content, candidate_now, constants)
                    && let Some(observation) = observe_current_visible_actor_for_source_read(
                        &runtime,
                        entry.actor,
                        entry.session,
                    )
                {
                    lineages.insert(
                        (entry.actor.placement_identity(), entry.session),
                        (
                            target_lineage,
                            observations.len(),
                            states.cooldown_transport_generation(entry.actor, entry.session),
                        ),
                    );
                    observations.push(observation);
                }
            }
            (runtime.binding(), lineages, observations)
        };
        let source_facts = if source_observations.is_empty() {
            None
        } else {
            match self.root.checkout_semantic_pass().checkout_outcome() {
                crate::durability::CheckoutOutcome::Acquired(pass) => {
                    let mut context = (self, &source_observations);
                    pass.run_with_context(&mut context, move |holder, deadline, context| {
                        Box::pin(async move {
                            use crate::durability::spell_item_transaction::{
                                begin_spell_owner_transaction, read_auto_attack_soul_war_taints,
                            };
                            let (owner, observations) = context;
                            let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                            let facts = read_auto_attack_soul_war_taints(
                                &mut tx,
                                owner.root,
                                owner.character,
                                owner.holder,
                                scope_binding.runtime_scope(),
                                scope_binding.scope_generation().get(),
                                observations,
                            )
                            .await?;
                            tx.rollback().await?;
                            Ok(facts)
                        })
                    })
                    .await
                    .ok()
                }
                crate::durability::CheckoutOutcome::Busy(busy) => {
                    crate::gameplay_transport::flag_busy(busy);
                    None
                }
                crate::durability::CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    None
                }
            }
        };
        pass.at("pass_spell_lane");
        let (permit, refused) =
            crate::durability::observe_checkout_refusal(self.optional_spell_lane_permit()).await;
        let Some(mut pvp_permit) = permit else {
            // The lane can hold a parked shot whose receipt needs the write connection.
            *starved |= refused.is_some();
            return;
        };
        // The Channel may have begun to stand still while this turn waited for the lane.
        if self.stands_still() {
            return;
        }
        // A failed native health callback retains its original occurrence.
        // Resolve it under this same physical lane before spending another
        // attacker's canonical clock or ordinal.
        pass.at("pass_cloak_blood");
        if !matches!(
            self.drain_cloak_blood_with_permit(&pvp_permit).await,
            Ok(true)
        ) {
            return;
        }
        let sessions = rows
            .swinging(&self.states.attack.lock().await.entries)
            .into_iter()
            // No swing without a loaded weapon: such an attacker needs no talisman yet, and
            // looking for one costs every pass a read attempt and two Channel locks.
            .filter(|entry| entry.state.target().is_some() && entry.weapon.is_some())
            .map(|entry| (entry.session, entry.actor))
            .collect::<BTreeMap<_, _>>();
        // A busy optional bounty read must not delay the base swing. Read outside
        // the runtime lock and keep the exact actor and equipment fences below.
        let mut talismans = std::collections::BTreeMap::new();
        for (session, actor) in sessions {
            if let Some(snapshot) = self
                .root
                .with_periodic_lock_budget(self.swing_talisman(actor, session))
                .await
            {
                talismans.insert(session, snapshot);
            }
        }
        let no_talisman = BountyTalismanSnapshot::default();
        let now = now.unwrap_or_else(|| self.owner_now());
        let needs_health_names = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let attack = self.states.attack.lock().await;
            let digest = runtime.content_pin().server_artifact_digest();
            let mut required = false;
            for entry in rows.swinging(&attack.entries) {
                // Missing metadata belongs to this entry; the real pass below
                // retries it without starving unrelated attackers.
                if let Ok(targets) = native_health_swing_targets(
                    entry, &runtime, &states, room, digest, now, constants,
                ) {
                    required |= !targets.is_empty();
                }
            }
            required
        };
        // The actual fixed-name SQL runs with no Runtime, spell-state or attack
        // guard held. Ordinary targets cause no extra name read.
        let health_names = if needs_health_names {
            self.read_native_health_names(&pvp_permit).await.ok()
        } else {
            None
        };
        let (mut runtime, mut states, mut objects, mut attack) = self.lock_attack_owners().await;
        let health_names_data =
            health_names.and_then(|read| self.seal_native_health_names(&runtime, read).ok());
        let digest = runtime.content_pin().server_artifact_digest();
        pass.at("pass_owner_fence");
        if runtime.owner_fence().is_err()
            || content.source_digest() != digest
            || room.movement_cells().scope().generation_digest != digest
        {
            return;
        }
        if rows.housekeeping {
            attack.prune(&runtime);
        }
        let root = GameplayDecisionRoot::from_bytes(digest);
        let mut trained = TrainingDue::new();
        let mut stalled_pvp = Vec::new();
        pass.at("pass_queued_hit");
        if !attack.pending_pvp.is_empty() {
            (runtime, states, objects, attack) = self
                .drain_pvp_impacts(
                    &mut pvp_permit,
                    (runtime, states, objects, attack),
                    room,
                    content,
                    (&root, &digest, constants, now),
                    &mut trained,
                    &mut stalled_pvp,
                    &equipment,
                )
                .await;
            if pvp_permit.has_unresolved() {
                drop(attack);
                drop(objects);
                drop(states);
                drop(runtime);
                drop(pvp_permit);
                self.save_trained_levels(trained).await;
                return;
            }
        }
        attack.kills.bind_kill_notices(&self.states.server_messages);
        let attackers = rows.visited(&attack.entries);
        let mut activity_cells: Vec<_> = attack
            .entries
            .iter()
            .filter_map(|e| e.shared_experience_activity)
            .collect();
        for (target, lethal, at) in std::mem::take(&mut states.equipment_reflection_kills) {
            crate::gameplay_transport::kill_reward::record_creature_kill(
                &mut runtime,
                crate::gameplay_transport::kill_reward::KillSink {
                    prey: Some(&states),
                    queue: &mut attack.kills,
                    rewards: self.reward_table(),
                    activity: &activity_cells,
                    charms: Some(self.imported_charms),
                },
                target,
                lethal,
                at / 1_000,
                Some(SemanticTimeMicros::from_micros(at)),
            );
        }
        let copies = &self.states.owner_copies;
        pass.settled();
        let skips = Arc::clone(&attack.skips);
        if rows.housekeeping {
            skips.keep(&attackers);
        }
        for (actor, session) in attackers {
            let Some(index) = attack.index(actor, session) else {
                continue;
            };
            // Names the step of any exit below that holds this swing for a whole interval.
            let mut due = swing_skip::DueSwing::of(&skips, &attack.entries[index], now, interval);
            due.at("hit_in_flight");
            if attack.pending_pvp.iter().any(|hit| hit.actor == actor)
                || attack.shot_in_flight(actor)
            {
                continue;
            }
            let entry = &mut attack.entries[index];
            if runtime
                .actor_staff_visibility(entry.actor)
                .is_ok_and(|flags| flags.0)
            {
                entry.clear_target();
                due.refused(swing_skip::Reason::Left("hidden_staff_attacker"));
                continue;
            }
            if entry.state.target().is_some_and(|target| {
                if runtime.contains_live_creature(target) {
                    // Crystal creature.cpp onThink drops a target that its attacker cannot see.
                    self.states.staff_world.group(entry.actor) < 4
                        && states.native_actor_invisible(&runtime, target, None, now) == Some(true)
                } else {
                    states.player_hidden_from(&runtime, entry.actor, target, now)
                }
            }) {
                // The clear has its own line.
                entry.clear_target_for(AttackTargetReason::Invisible);
                due.settled();
                continue;
            }
            entry.settle_held_target(&runtime, room, now);
            if entry.state.target().is_none() {
                due.settled();
            }
            // Housekeeping looks at every entry; a swing that came due since the claim belongs
            // to the next tick, which reads its facts first.
            if !rows.may_swing(entry) {
                due.waits();
                continue;
            }
            due.at("soul_war_source");
            // An unavailable source read defers only its own attacker.
            let source_fact = if let Some(target_lineage) =
                soul_war_swing_source(entry, &runtime, content, now, constants)
            {
                let key = (entry.actor.placement_identity(), entry.session);
                let Some(&(observed_lineage, index, generation)) = source_lineages.get(&key) else {
                    continue;
                };
                let Some(fact) = source_facts.as_ref().and_then(|facts| facts.get(index)) else {
                    continue;
                };
                if observed_lineage != target_lineage
                    || fact.actor != entry.actor
                    || fact.session != entry.session
                    || !source_observations[index].matches(&runtime)
                    || !states.current_cooldown_transport(entry.actor, entry.session, generation)
                {
                    continue;
                }
                Some((fact, target_lineage.1))
            } else {
                None
            };
            due.at("native_health");
            let Ok(required_health) =
                native_health_swing_targets(entry, &runtime, &states, room, digest, now, constants)
            else {
                continue;
            };
            if required_health.iter().any(|target| {
                observe_native_attack_health(&runtime, health_names_data.as_ref(), *target).is_err()
            }) {
                // A foreign identity change after the detached read retries
                // without consuming the actual held attack's timer or ordinal.
                continue;
            }
            due.at("soul_war_publish");
            // The source is installed for the held lineage before the swing is
            // selected or paid, so a refused install consumes neither.
            if let Some((fact, lineage)) = source_fact
                && crate::gameplay_transport::soul_war_callbacks::player_source::publish_auto_source(
                    active,
                    room,
                    &mut runtime,
                    &states,
                    fact,
                    lineage,
                    now.get(),
                )
                .is_none()
            {
                continue;
            }
            let state_before = entry.state.clone();
            let ordinal_before = entry.next_ordinal;
            // Without a proof of the scope for too long no weapon is trusted, but none is
            // forgotten: the next proof lets the swings go on.
            entry.settle_weapon(copies);
            let selection = if copies.holds() {
                Err(swing_skip::Reason::WeaponUnavailable)
            } else {
                select_swing_result(entry, &runtime, &states, room, digest, now, constants)
            };
            let mut selected = match selection {
                Ok(selected) => selected,
                Err(reason) => {
                    if matches!(reason, swing_skip::Reason::Cooldown) {
                        due.waits();
                    } else {
                        due.refused(reason);
                    }
                    continue;
                }
            };
            // The selected swing already owns the current weapon. Read its current
            // selections as for spell casts; no reward survives a weapon change.
            if let Some(catalogue) = &self.proficiency_catalogue
                && let Some(key) = selected.weapon.item_key.as_deref()
                && let Ok(sessions) = self.states.proficiencies.lock()
                && let Some(track) = sessions.get(&entry.session).and_then(|p| p.track(key))
                && let Some(perks) = catalogue.cast_perks(key, track, None)
            {
                let index = if selected.weapon.ranged.is_some() {
                    4
                } else {
                    match selected.weapon.weapon {
                        SwingWeapon::Fists => 0,
                        SwingWeapon::Melee { skill, .. } => skill.index(),
                    }
                };
                selected.skills.attack = selected.skills.attack.saturating_add(perks.skills[index]);
                selected.skills.shielding =
                    selected.skills.shielding.saturating_add(perks.skills[5]);
                selected.character_facts.magic_level = selected
                    .character_facts
                    .magic_level
                    .saturating_add(perks.skills[7]);
            }
            let proficiency = selected.weapon.item_key.as_deref().and_then(|key| {
                self.states
                    .proficiencies
                    .lock()
                    .ok()?
                    .get(&entry.session)?
                    .active_attack_effects(key)
            });
            let mut pure_elemental_with_attack_points = false;
            if let Some(points) =
                proficiency.and_then(|effects| u32::try_from(effects.flat_attack).ok())
                && points > 0
            {
                if let Some(ranged) = &mut selected.weapon.ranged {
                    if let ranged::RangedDamage::Distance { attack, .. } =
                        &mut Arc::make_mut(ranged).damage
                    {
                        *attack = attack.saturating_add(points);
                    }
                } else if let SwingWeapon::Melee {
                    attack, elemental, ..
                } = &mut selected.weapon.weapon
                {
                    pure_elemental_with_attack_points = elemental.is_some() && *attack == 0;
                    *attack = attack.saturating_add(points);
                }
            }
            if selected.weapon.ranged.is_none()
                && matches!(selected.weapon.weapon, SwingWeapon::Melee { skill, .. } if (1..=3).contains(&skill.index()))
                && states
                    .get(&runtime, entry.actor, entry.session)
                    .and_then(|state| state.wheel_effects_at(now.get()))
                    .is_some_and(|effects| effects.active_unique_perks.contains("battle_instinct"))
                && let Some(bonuses) = battle_instinct_for_actor(&runtime, entry.actor)
            {
                selected.skills.attack = selected.skills.attack.saturating_add(bonuses.melee);
                selected.skills.shielding =
                    selected.skills.shielding.saturating_add(bonuses.shielding);
            }
            // The players of this swing that were read with no guard held.
            let mut aimed_player = None;
            let mut cleave_players = Vec::new();
            if !runtime.contains_live_creature(selected.target) {
                let modes = attack.expert_modes(actor, session);
                let entry = &mut attack.entries[index];
                let Some(prepared) = super::super::pvp_live::PreparedPvpTarget::capture(
                    &runtime,
                    &states,
                    room,
                    &objects,
                    (actor, session),
                    selected.target,
                ) else {
                    entry.clear_target();
                    due.refused(swing_skip::Reason::Left("player_target_gone"));
                    continue;
                };
                let state_after = std::mem::replace(&mut entry.state, state_before.clone());
                let ordinal_after = std::mem::replace(&mut entry.next_ordinal, ordinal_before);
                let epoch = entry.weapon_epoch;
                let weapon = entry.weapon.clone();
                let staged_equipment = equipment.get(&selected.target.placement_identity());
                due.at("player_target_moved");
                drop(attack);
                drop(objects);
                drop(states);
                drop(runtime);
                let (legality, refused) =
                    crate::durability::observe_checkout_refusal(self.read_pvp_target(
                        &pvp_permit,
                        room,
                        selected.swing.lineage,
                        modes,
                        &prepared,
                        staged_equipment,
                        #[cfg(test)]
                        super::super::pvp_live::faults::EquipmentCheckpoint::PreSwing,
                    ))
                    .await;
                *starved |= refused.is_some() && legality.is_err();
                (runtime, states, objects, attack) = self.lock_attack_owners().await;
                let Some(index) = attack.index(actor, session) else {
                    continue;
                };
                let current_modes = attack.expert_modes(actor, session);
                let entry = &mut attack.entries[index];
                entry.settle_weapon(copies);
                if entry.state != state_before
                    || entry.next_ordinal != ordinal_before
                    || entry.weapon_epoch != epoch
                    || entry.weapon != weapon
                    || current_modes != modes
                    || !prepared.current_for(&runtime, &states, room, &objects)
                    || states.player_hidden_from(&runtime, actor, selected.target, self.owner_now())
                    || staged_equipment
                        .is_some_and(|read| !read.matches_runtime(&runtime, selected.target))
                {
                    continue;
                }
                match legality {
                    Ok(Some(_)) => {
                        entry.state = state_after;
                        entry.next_ordinal = ordinal_after;
                        aimed_player = Some(prepared);
                    }
                    Ok(None) => {
                        entry.clear_target();
                        due.refused(swing_skip::Reason::Left("player_target_refused"));
                        continue;
                    }
                    Err(_) => {
                        due.at("player_target_read");
                        continue;
                    }
                }
            }
            let Some(index) = attack.index(actor, session) else {
                continue;
            };
            let entry = &mut attack.entries[index];
            let impact = if selected.weapon.ranged.is_some() {
                due.at("shot_stage");
                let staged = Self::stage_ranged_shot(
                    &runtime, &states, &objects, room, content, entry, &selected,
                );
                let state_after = std::mem::replace(&mut entry.state, state_before.clone());
                let ordinal_after = std::mem::replace(&mut entry.next_ordinal, ordinal_before);
                let Some(staged) = staged else {
                    continue;
                };
                due.at("shot_players");
                let Some(mut players) = ranged::ShotPlayers::capture(
                    &runtime,
                    &states,
                    &objects,
                    room,
                    entry,
                    &selected,
                    &staged,
                    self.owner_now(),
                ) else {
                    continue;
                };
                let epoch = entry.weapon_epoch;
                let weapon = entry.weapon.clone();
                let modes = (entry.modes, entry.expert_mode);
                drop(attack);
                drop(objects);
                drop(states);
                drop(runtime);
                let ((prepared, players_read), refused) =
                    crate::durability::observe_checkout_refusal(async {
                        let prepared = self
                            .prepare_ranged_shot(
                                &pvp_permit,
                                room,
                                content,
                                actor,
                                session,
                                &selected,
                                &staged,
                            )
                            .await;
                        let players_read = match &prepared {
                            Some(attempt) => {
                                self.read_shot_players(
                                    &pvp_permit,
                                    room,
                                    selected.swing.lineage,
                                    oteryn_protocol_oteryn::pvp_expert::ExpertFightModes {
                                        modes: modes.0,
                                        expert: modes.1,
                                    },
                                    attempt,
                                    &mut players,
                                    &equipment,
                                )
                                .await
                            }
                            None => false,
                        };
                        (prepared, players_read)
                    })
                    .await;
                *starved |= refused.is_some() && !players_read;
                due.at("shot_read");
                (runtime, states, objects, attack) = self.lock_attack_owners().await;
                let Some(mut attempt) = prepared.filter(|_| players_read) else {
                    continue;
                };
                due.at("shot_moved");
                let Some(index) = attack.index(actor, session) else {
                    continue;
                };
                let entry = &mut attack.entries[index];
                entry.settle_weapon(copies);
                if entry.state != state_before
                    || entry.next_ordinal != ordinal_before
                    || entry.weapon_epoch != epoch
                    || entry.weapon != weapon
                    || (entry.modes, entry.expert_mode) != modes
                    || !staged.current_for(
                        &runtime,
                        &states,
                        &objects,
                        room,
                        entry,
                        &selected,
                        attempt.fence,
                    )
                    || select_swing(
                        &mut entry.clone(),
                        &runtime,
                        &states,
                        room,
                        digest,
                        now,
                        constants,
                    )
                    .is_none()
                    || !players.recheck(
                        &runtime,
                        &states,
                        &objects,
                        room,
                        &equipment,
                        self.owner_now(),
                        &mut attempt,
                    )
                    || !self.shooter_items_free(session, &selected)
                    || !self.shot_may_hit(&runtime, &states, actor, selected.target)
                {
                    continue;
                }
                due.at("shot_install");
                let impact = if attempt.is_free() {
                    entry.state = state_after;
                    entry.next_ordinal = ordinal_after;
                    let Some(impact) =
                        ranged::install_free_shot(&runtime, &mut states, attempt, now)
                    else {
                        entry.state = state_before;
                        entry.next_ordinal = ordinal_before;
                        continue;
                    };
                    impact
                } else {
                    let Some(claim) = attack.claim_shot(actor) else {
                        continue;
                    };
                    let entry = &mut attack.entries[index];
                    entry.state = state_after.clone();
                    entry.next_ordinal = ordinal_after;
                    if self.queue_ranged_shot(&attempt) {
                        due.at("queued_shot_impact");
                        drop(claim);
                        let Some(impact) = ranged::install_queued_shot(
                            &runtime,
                            &mut states,
                            &mut attack,
                            attempt,
                            now,
                        ) else {
                            continue;
                        };
                        impact
                    } else {
                        // The window owns the attempt from here: dropping this turn parks it in the
                        // lane. Nobody waits for the payment behind a runtime or spell-state guard.
                        let mut window = ranged::open_shot_window(&mut pvp_permit, attempt, claim);
                        due.at("shot_payment");
                        drop(attack);
                        drop(objects);
                        drop(states);
                        drop(runtime);
                        let (payment, refused) = crate::durability::observe_checkout_refusal(
                            self.commit_ranged_shot(&mut window),
                        )
                        .await;
                        *starved |=
                            refused.is_some() && matches!(payment, ranged::ShotPayment::Refused);
                        (runtime, states, objects, attack) = self.lock_attack_owners().await;
                        match payment {
                            ranged::ShotPayment::Paid => {
                                let attempt = window.install();
                                due.at("paid_shot_impact");
                                let impact = attack.index(actor, session).and_then(|index| {
                                    self.paid_shot_impact(
                                        &runtime,
                                        &states,
                                        room,
                                        &attack.entries[index],
                                        &selected,
                                        &staged,
                                        &attempt,
                                        now,
                                    )
                                });
                                ranged::settle_shot_cost(
                                    &runtime,
                                    &mut states,
                                    &mut attack,
                                    attempt,
                                    now,
                                );
                                let Some(impact) = impact else {
                                    continue;
                                };
                                impact
                            }
                            ranged::ShotPayment::Refused => {
                                window.release();
                                if let Some(index) = attack.index(actor, session) {
                                    attack.entries[index].return_unpaid_swing(
                                        (&state_before, ordinal_before),
                                        (&state_after, ordinal_after),
                                        constants.attack_interval_micros(),
                                    );
                                }
                                continue;
                            }
                            ranged::ShotPayment::Unknown => {
                                due.at("shot_payment_unknown");
                                window.park();
                                break;
                            }
                        }
                    }
                };
                #[cfg(test)]
                if CLEAR_RANGED_TARGET_AFTER_PAYMENT
                    .try_with(|held| *held == session)
                    .is_ok_and(|matches| matches)
                    && let Some(index) = attack.index(actor, session)
                {
                    let entry = &mut attack.entries[index];
                    entry.clear_target();
                    entry.modes.fight_mode = oteryn_protocol_oteryn::attack::FightMode::Defensive;
                }
                impact
            } else {
                if equipped_offence::attacker_offence(&states, &runtime, actor, session).cleave > 0
                {
                    let entry = &attack.entries[index];
                    for target in
                        equipped_offence::cleave_targets(entry, &selected, &runtime, room, now)
                    {
                        if !runtime.contains_live_creature(target)
                            && !states.player_hidden_from(&runtime, actor, target, self.owner_now())
                            && let Some(prepared) =
                                super::super::pvp_live::PreparedPvpTarget::capture(
                                    &runtime,
                                    &states,
                                    room,
                                    &objects,
                                    (actor, session),
                                    target,
                                )
                        {
                            cleave_players.push((target, prepared));
                        }
                    }
                }
                if !cleave_players.is_empty() {
                    let modes = attack.expert_modes(actor, session);
                    let entry = &mut attack.entries[index];
                    let state_after = std::mem::replace(&mut entry.state, state_before.clone());
                    let ordinal_after = std::mem::replace(&mut entry.next_ordinal, ordinal_before);
                    let epoch = entry.weapon_epoch;
                    let weapon = entry.weapon.clone();
                    drop(attack);
                    drop(objects);
                    drop(states);
                    drop(runtime);
                    due.at("cleave_moved");
                    for (target, prepared) in std::mem::take(&mut cleave_players) {
                        // A player that may not be hit or could not be read leaves the cleave.
                        let legality = self
                            .read_pvp_target(
                                &pvp_permit,
                                room,
                                selected.swing.lineage,
                                modes,
                                &prepared,
                                equipment.get(&target.placement_identity()),
                                #[cfg(test)]
                                super::super::pvp_live::faults::EquipmentCheckpoint::PreSwing,
                            )
                            .await;
                        if matches!(legality, Ok(Some(_))) {
                            cleave_players.push((target, prepared));
                        }
                    }
                    (runtime, states, objects, attack) = self.lock_attack_owners().await;
                    let Some(index) = attack.index(actor, session) else {
                        continue;
                    };
                    let current_modes = attack.expert_modes(actor, session);
                    let entry = &mut attack.entries[index];
                    // Nothing is spent yet: a swing that moved meanwhile is selected again.
                    entry.settle_weapon(copies);
                    if entry.state != state_before
                        || entry.next_ordinal != ordinal_before
                        || entry.weapon_epoch != epoch
                        || entry.weapon != weapon
                        || current_modes != modes
                        || select_swing(
                            &mut entry.clone(),
                            &runtime,
                            &states,
                            room,
                            digest,
                            now,
                            constants,
                        )
                        .is_none_or(|again| again.target != selected.target)
                        || aimed_player.as_ref().is_some_and(|prepared| {
                            !prepared.current_for(&runtime, &states, room, &objects)
                        })
                    {
                        continue;
                    }
                    entry.state = state_after;
                    entry.next_ordinal = ordinal_after;
                }
                if self.charged_weapon_may_move(session) {
                    due.at("weapon_in_command");
                    if let Some(index) = attack.index(actor, session) {
                        let entry = &mut attack.entries[index];
                        entry.state = state_before;
                        entry.next_ordinal = ordinal_before;
                    }
                    continue;
                }
                ranged::ShotImpact::Ordinary
            };
            let Some(index) = attack.index(actor, session) else {
                continue;
            };
            due.at("swing_offence");
            let ChannelAttackStates {
                entries,
                pending_pvp,
                blocks,
                kills,
                ..
            } = &mut *attack;
            let entry = &mut entries[index];
            if selected.weapon.ranged.is_some()
                && content.training_formula().is_some_and(|formula| {
                    states
                        .get(&runtime, entry.actor, entry.session)
                        .is_some_and(|state| state.training_successor_due(formula, false))
                })
                && !trained.contains(&(entry.actor, entry.session))
            {
                trained.push((entry.actor, entry.session));
            }
            if !matches!(impact, ranged::ShotImpact::Refused) {
                entry.record_offensive_action(selected.swing.at);
            }
            let mut offence =
                equipped_offence::attacker_offence(&states, &runtime, entry.actor, entry.session);
            if let Some(state) = states.get(&runtime, entry.actor, entry.session) {
                equipped_offence::apply_avatar_critical(&mut offence, state, now);
            }
            // Conviction leech is part of the same primary-hit projection as equipment leech.
            // Recompute it for every due swing from the session's latest committed allocation;
            // the live spell-state Premium deadline prevents expired Premium from retaining it.
            if let Some(state) = states.get(&runtime, entry.actor, entry.session)
                && let Some(effects) = state.wheel_effects_at(now.get())
            {
                apply_wheel_leech(&mut offence, effects);
                let global_critical =
                    effects.gem_value_milli("critical_extra_damage", "Critical Extra Damage") / 10;
                let Ok(global_critical) = u16::try_from(global_critical) else {
                    continue;
                };
                offence.critical_damage = offence.critical_damage.saturating_add(global_critical);
                if effects.active_unique_perks.contains("ballistic_mastery")
                    && state.wheel_equipment().and_then(|hands| hands.ammunition())
                        == Some(crate::content::ReferenceAmmoType::Bolt)
                {
                    offence.critical_damage = offence.critical_damage.saturating_add(1_000);
                }
            }
            let primary = selected.target;
            let has_area = matches!(impact, ranged::ShotImpact::Area(_));
            let targets = match impact {
                ranged::ShotImpact::Refused => {
                    due.settled();
                    ranged::train_distance(
                        &mut states,
                        &runtime,
                        content,
                        entry,
                        None,
                        now,
                        &mut trained,
                    );
                    continue;
                }
                ranged::ShotImpact::Area(mut targets) => {
                    // A shot provides one distance-training event even when it hits several actors.
                    if let Some(index) = targets.iter().position(|target| *target == primary) {
                        targets.swap(0, index);
                    }
                    if targets.is_empty() {
                        due.settled();
                        ranged::train_distance(
                            &mut states,
                            &runtime,
                            content,
                            entry,
                            None,
                            now,
                            &mut trained,
                        );
                        continue;
                    }
                    targets
                }
                ranged::ShotImpact::Ordinary => {
                    let mut targets = if offence.cleave > 0 {
                        equipped_offence::cleave_targets(entry, &selected, &runtime, room, now)
                    } else {
                        Vec::new()
                    };
                    targets.push(primary);
                    targets
                }
            };
            // Only eligible player victims participate in the blast divisor. Each
            // queued impact is qualified again before spending a block or applying harm.
            // The players of an area shot or a cleave were read before, with no guard held.
            let mut qualified = Vec::with_capacity(targets.len());
            for target in targets {
                if runtime.contains_live_creature(target) {
                    qualified.push(target);
                    continue;
                }
                let Ok((session, _)) = runtime.present_player_lease(target) else {
                    continue;
                };
                if !self.states.player_trades.allows_combat_write(session, []) {
                    continue;
                }
                if target == primary
                    || has_area
                    || (cleave_players.iter().any(|(player, prepared)| {
                        *player == target && prepared.current_for(&runtime, &states, room, &objects)
                    }) && !states.player_hidden_from(&runtime, actor, target, self.owner_now())
                        && equipment
                            .get(&target.placement_identity())
                            .is_none_or(|read| read.matches_runtime(&runtime, target)))
                {
                    qualified.push(target);
                }
            }
            let targets = qualified;
            let leech_targets = if has_area { targets.len() } else { 1 };
            let area_damage = if has_area {
                draw_swing_damage(
                    entry,
                    &runtime,
                    &selected,
                    constants,
                    SwingDamageContext {
                        root: &root,
                        offence: &offence,
                        pure_elemental_with_attack_points,
                        area: true,
                    },
                )
            } else {
                None
            };
            // D186: one uniform critical draw for the attack, compared with each
            // species' own augmented threshold. Damage/armor retain their target roots.
            let Some(critical_roll) = swing_draw(
                &root,
                entry.actor,
                selected.swing.lineage,
                selected.ordinal,
                b"critical-hit",
                "attack.critical-hit",
                CRITICAL_ROLL_MIN as i64,
                CRITICAL_ROLL_MAX as i64,
            )
            .and_then(|roll| u64::try_from(roll).ok()) else {
                continue;
            };
            let attack_root = &root;
            due.at("no_target_left");
            for (index, target) in targets.into_iter().enumerate() {
                due.at("swing_damage");
                let extension = target != primary;
                let charm_target = AutoAttackTarget::classify(extension, has_area);
                let cleave = extension && !has_area;
                let train = !has_area || index == 0;
                selected.target = target;
                // Off-target mitigation and charm draws retain their target-specific roots.
                let root = if extension {
                    GameplayDecisionRoot::from_bytes(
                        sha2::Sha256::new()
                            .chain_update(digest)
                            .chain_update(selected.target.placement_identity())
                            .finalize()
                            .into(),
                    )
                } else {
                    GameplayDecisionRoot::from_bytes(digest)
                };
                let SelectedSwing {
                    target,
                    character_facts,
                    swing,
                    ordinal,
                    ..
                } = selected;
                let Ok(lease) = runtime
                    .borrow_exact_actor_commit()
                    .bound_attacker_lease(entry.actor, swing.lineage)
                else {
                    continue;
                };
                let mut offence = offence.clone();
                if let Ok(snapshot) = runtime.companion_snapshot(target) {
                    let outcomes = charm_target.outcomes(
                        &states,
                        &runtime,
                        self.imported_charms,
                        entry.actor,
                        entry.session,
                        &snapshot.state.policy.definition_key,
                        &root,
                        swing_occurrence(
                            entry.actor,
                            swing.lineage,
                            ordinal,
                            b"damage-calculation",
                        ),
                        |source| CharmHookEvent::AttackDamageCalculation { source },
                    );
                    charm_combat::bonuses(&mut offence, &outcomes);
                }
                let drawn = if has_area {
                    area_damage
                } else {
                    draw_swing_damage(
                        entry,
                        &runtime,
                        &selected,
                        constants,
                        SwingDamageContext {
                            root: &root,
                            offence: &offence,
                            pure_elemental_with_attack_points,
                            area: false,
                        },
                    )
                };
                if runtime.contains_live_creature(selected.target)
                    && entry.state.in_fight(swing.at)
                    && let Some(until) = entry.state.in_fight_until()
                    && let Some(player) = states.get_mut(&runtime, entry.actor, entry.session)
                {
                    player.record_wheel_gift_battle(swing.at.get(), until.get());
                }
                let Some((mut damage, revision)) = drawn else {
                    continue;
                };
                // The drawn primary auto-attack receives one additive shrine multiplier
                // before any target defence or armor. Ranged attacks are not Monk melee.
                if selected.weapon.ranged.is_none()
                    && damage >= 0
                    && super::monk_shrines::is_monk(selected.character_facts.vocation)
                {
                    let serene = states
                        .get(&runtime, entry.actor, entry.session)
                        .and_then(|state| state.monk.as_ref())
                        .is_some_and(|monk| monk.serene());
                    let Some(boosted) =
                        oteryn_gameplay_combat_rules::monk_shrines::MonkShrineBonuses::checked_in()
                            .and_then(|tuning| {
                                tuning.attack(
                                    damage,
                                    super::monk_shrines::counts(
                                        &self.states.quest_sessions,
                                        entry.session,
                                    )
                                    .1,
                                    super::monk_shrines::is_monk(selected.character_facts.vocation),
                                    serene,
                                )
                            })
                    else {
                        continue;
                    };
                    damage = boosted;
                }
                if damage >= 0
                    && let Some(state) = states.get(&runtime, entry.actor, entry.session)
                {
                    damage = damage.saturating_mul(i64::from(
                        100 + state.virtue_party_bonuses(now.get()).auto_attack,
                    )) / 100;
                }
                if damage < 0 {
                    due.settled();
                    ranged::train_distance(
                        &mut states,
                        &runtime,
                        content,
                        entry,
                        None,
                        now,
                        &mut trained,
                    );
                    continue;
                }
                let Some((physical, secondary, element)) =
                    (if let Some(ranged) = &selected.weapon.ranged {
                        ranged.split(damage)
                    } else {
                        melee_damage::split(
                            selected.weapon.weapon,
                            damage,
                            cleave.then_some(offence.cleave),
                        )
                    })
                else {
                    continue;
                };
                // Cleave extensions skip critical and Fatal Hit processing.
                let hit_effect = if cleave {
                    None
                } else {
                    equipped_offence::hit_effect(
                        &offence,
                        attack_root,
                        entry.actor,
                        swing.lineage,
                        ordinal,
                        critical_roll,
                    )
                };
                let critical = (physical > 0 || secondary > 0)
                    && !cleave
                    && critical_roll <= u64::from(offence.player_critical().0);
                let extend_component = |value| {
                    if cleave {
                        // Cleave extensions skip critical and Fatal Hit processing.
                        Some((value, false))
                    } else {
                        // Fatal Hit uses the attack's roll for every blast target.
                        equipped_offence::critical_swing(
                            &offence,
                            attack_root,
                            entry.actor,
                            swing.lineage,
                            ordinal,
                            value,
                            critical_roll,
                        )
                    }
                };
                let (Some((physical, primary_fatal)), Some((secondary, secondary_fatal))) =
                    (extend_component(physical), extend_component(secondary))
                else {
                    continue;
                };
                let mut modifiers = HitModifiers {
                    critical,
                    fatal: primary_fatal || secondary_fatal,
                    perfect_shot: false,
                };
                let Some((physical, secondary, element)) =
                    offence.convert_physical(physical, secondary, element)
                else {
                    continue;
                };
                let raw = if super::super::hazard::outgoing_damage(
                    &runtime,
                    entry.actor,
                    entry.session,
                    target,
                    physical.saturating_add(secondary),
                    (swing.lineage.command_id().get(), ordinal),
                ) == 0
                {
                    [0, 0]
                } else {
                    [physical, secondary]
                };
                due.at("attacker_state");
                // Apply outgoing conditions per component before target defence, after
                // PvP halving when the target is a player.
                let Ok(conditions) =
                    runtime.actor_conditions_at(entry.actor, Some(entry.session), now.get())
                else {
                    continue;
                };
                let Some(player) = states.get(&runtime, entry.actor, entry.session) else {
                    continue;
                };
                let Some(retained) = player.conditions.damage_dealt_percent_with_hex_at(
                    now.get(),
                    conditions.intense_hex_delta_at(now.get()),
                ) else {
                    continue;
                };
                let Some(retained) =
                    i32::try_from(player.divine_empowerment_percent(entry.actor, now.get()))
                        .ok()
                        .and_then(|bonus| retained.checked_add(bonus))
                else {
                    continue;
                };
                if !runtime.contains_live_creature(target) {
                    let Ok((target_session, _)) = runtime.present_player_lease(target) else {
                        continue;
                    };
                    due.settled();
                    pending_pvp.push_back(PvpSwing {
                        primary,
                        companion: None,
                        conditions: Vec::new(),
                        target_session,
                        leech: (has_area && (offence.life_leech != 0 || offence.mana_leech != 0))
                            .then_some(crate::spell::delayed_execution::SpellLeechTarget {
                                target,
                                ordinal: 0,
                                damage: None,
                                rates: (
                                    u32::from(offence.life_leech),
                                    u32::from(offence.mana_leech),
                                ),
                                affected: leech_targets,
                            }),
                        actor: entry.actor,
                        session: entry.session,
                        extension,
                        train,
                        target,
                        lineage: swing.lineage,
                        ordinal,
                        components: (raw[0], raw[1], element),
                        outgoing_percent: retained,
                        modifiers,
                        committed_impact: None,
                        effect: hit_effect,
                        revision,
                        weapon: selected.weapon.clone(),
                        attacker: lease.character_id(),
                        generation: lease.generation(),
                    });
                    continue;
                }
                let (Some(damage), Some(elemental)) = (
                    scale_outgoing(raw[0], retained),
                    scale_outgoing(raw[1], retained),
                ) else {
                    continue;
                };
                due.at("creature_state");
                let Ok(snapshot) = runtime.companion_snapshot(target) else {
                    continue;
                };
                let race_key = snapshot.state.policy.definition_key.clone();
                let (bestiary_class_id, boss_or_forged) = proficiency
                    .filter(|effects| effects.bestiary_class_id != 0 || effects.boss_numerator > 0)
                    .map_or((None, false), |_| {
                        use oteryn_gameplay_domain::domain::forge_creature::ForgeCreature;
                        let (class_id, boss) = content
                            .creature_proficiency_target(&race_key)
                            .unwrap_or_default();
                        let forged = matches!(
                            snapshot.forge,
                            Some(ForgeCreature::Influenced(_) | ForgeCreature::Fiendish)
                        );
                        (class_id, boss || forged)
                    });
                let talisman = talismans
                    .get(&entry.session)
                    .map_or(&no_talisman, Arc::as_ref);
                let Some([talisman_damage, talisman_life]) = bounty_talisman::hit_bonuses(
                    talisman,
                    &race_key,
                    &root,
                    swing_occurrence(entry.actor, swing.lineage, ordinal, b"bounty-talisman"),
                    0,
                ) else {
                    continue;
                };
                // The creature's content defence and armor (ATTACK-0 §5, `monster.cpp:242-251`);
                // a creature without them takes no hit (fail closed).
                let (Some(defense), Some(armor)) = (
                    runtime.effective_creature_defense(&snapshot).ok(),
                    snapshot.state.policy.armor,
                ) else {
                    continue;
                };
                // CREATURE-RESIST-MELEE-1: a creature immune to physical damage meets the swing
                // before its block (`Creature::blockHit` `isImmune`): no block, no training, no hit.
                let split_melee = selected.weapon.weapon.has_elemental_attack()
                    || offence.elemental_conversion.is_some();
                let physical_immune = creature_physically_immune(&snapshot.state.policy);
                due.at("creature_health");
                let health_change = match observe_native_attack_health(
                    &runtime,
                    health_names_data.as_ref(),
                    target,
                ) {
                    Ok(observation) => observation,
                    Err(()) => continue,
                };
                let cruelty_drain = match runtime.soul_war_health_callback(target) {
                    Ok(Some(policy)) if policy.is_cruelty() => {
                        match runtime.soul_war_cruelty_drain(&snapshot) {
                            Ok(value) => Some(value.unwrap_or(2)),
                            Err(_) => continue,
                        }
                    }
                    Ok(_) => None,
                    Err(_) => continue,
                };
                let creature_max_health = u64::try_from(snapshot.maximum_health).unwrap_or(0);
                // The creature's healing map uses the components before outgoing conditions.
                let healing = |key, value| snapshot.state.policy.damage_healing(key, value).ok();
                let Some(healing) = healing("physical", raw[0])
                    .zip(healing(ranged::element_key(element), raw[1]))
                    .and_then(|(primary, secondary)| {
                        u64::try_from(primary.checked_add(secondary)?).ok()
                    })
                else {
                    continue;
                };
                let mut creature_health = u64::try_from(snapshot.health).unwrap_or(0);
                if healing > 0 {
                    let Ok(receipts) = runtime.commit_source_creature_heal_batch(
                        digest,
                        &[(target, race_key.clone(), creature_max_health, healing)],
                    ) else {
                        continue;
                    };
                    let [receipt] = receipts.as_slice() else {
                        continue;
                    };
                    creature_health = u64::try_from(receipt.health_after).unwrap_or(0);
                }
                let proficiency_damage = |value| {
                    proficiency.map_or(value, |effects| {
                        effects.apply_target_percent(
                            value,
                            creature_health,
                            creature_max_health,
                            bestiary_class_id,
                            boss_or_forged,
                        )
                    })
                };
                if selected.weapon.ranged.is_none() && !split_melee && physical_immune {
                    due.settled();
                    self.spend_weapon_charge(entry.session);
                    continue;
                }
                if let Some(ranged) = &selected.weapon.ranged
                    && ranged::immune(ranged, &snapshot.state.policy, &offence)
                {
                    due.settled();
                    if train && matches!(ranged.damage, ranged::RangedDamage::Distance { .. }) {
                        ranged::train_distance(
                            &mut states,
                            &runtime,
                            content,
                            entry,
                            Some(HitBlock::Immunity),
                            now,
                            &mut trained,
                        );
                    }
                    continue;
                }
                due.at("creature_defence");
                let mut resolved_element = crate::content::ProjectV2RangedElement::Physical;
                let mut training_block = (None, HitBlock::Unblocked);
                let mut ranged_magnitude = if let Some(ranged) = &selected.weapon.ranged {
                    ranged::creature_damage(
                        ranged,
                        &snapshot.state.policy,
                        (damage, elemental, element),
                        (&root, constants, entry.actor, swing.lineage, ordinal),
                        states
                            .get(&runtime, entry.actor, entry.session)
                            .map(|state| (state, now.get())),
                    )
                    .map(|shot| {
                        resolved_element = element;
                        training_block = shot.blocks;
                        shot.parts
                    })
                } else {
                    None
                };
                let index = match blocks.iter().position(|(creature, _)| *creature == target) {
                    Some(index) => index,
                    None => {
                        if blocks.len() >= runtime.actor_slot_capacity() {
                            continue;
                        }
                        // A creature's budget refills from spawn, not from the first hit on it.
                        blocks.push((target, BlockBudget::settled(&constants.block, swing.at)));
                        blocks.len() - 1
                    }
                };
                let melee_components = (selected.weapon.ranged.is_none() && split_melee)
                    .then_some((damage, elemental, element));
                let secondary_immune = melee_components.is_some_and(|(_, _, element)| {
                    snapshot
                        .state
                        .policy
                        .damage_immunities
                        .iter()
                        .any(|key| key == ranged::element_key(element))
                });
                if physical_immune && secondary_immune {
                    due.settled();
                    self.spend_weapon_charge(entry.session);
                    if train {
                        train_swing(
                            &mut states,
                            &runtime,
                            content,
                            entry,
                            &selected.weapon,
                            (None, HitBlock::Immunity),
                            now,
                            &mut trained,
                        );
                    }
                    continue;
                }
                // The physical primary meets defence even when its split was zero.
                let blocked = selected.weapon.ranged.is_none()
                    && !physical_immune
                    && blocks[index].1.try_block(&constants.block, swing.at);
                let melee_damage = |physical| {
                    creature_melee_damage(
                        &snapshot.state.policy,
                        physical,
                        blocked,
                        armor,
                        |damage, blocked, armor| {
                            creature_mitigated(
                                &root,
                                constants,
                                (entry.actor, swing.lineage, ordinal),
                                damage,
                                blocked.then_some((defense / 2, defense)),
                                armor,
                            )
                        },
                    )
                };
                if let Some((physical, elemental, element)) = melee_components {
                    ranged_magnitude = (|| {
                        let (physical, primary_block) = if physical_immune {
                            (0, HitBlock::Immunity)
                        } else {
                            let (block, landed) = melee_damage(physical)?;
                            (landed, block)
                        };
                        let elemental =
                            oteryn_gameplay_combat_rules::resolution::creature_damage_response(
                                &snapshot.state.policy,
                                elemental,
                                ranged::element_key(element),
                            )?;
                        resolved_element = element;
                        training_block = (
                            Some(primary_block),
                            if secondary_immune {
                                HitBlock::Immunity
                            } else {
                                HitBlock::Unblocked
                            },
                        );
                        Some([physical, elemental])
                    })();
                }
                let damage_parts = if selected.weapon.ranged.is_some() || split_melee {
                    let Some(parts) = ranged_magnitude else {
                        continue;
                    };
                    if parts[0].checked_add(parts[1]).is_none() {
                        continue;
                    }
                    parts
                } else {
                    let Some((block, landed)) = melee_damage(damage) else {
                        continue;
                    };
                    training_block = (None, block);
                    [landed, 0]
                };
                let prey = states.prey_percent(
                    &runtime,
                    entry.actor,
                    entry.session,
                    &race_key,
                    1,
                    now.get(),
                );
                let perfect = perfect_shot::damage(
                    &runtime,
                    (entry.actor, target),
                    selected.weapon.ranged.as_deref(),
                    extension,
                    |dx, dy| offence.perfect_damage(dx, dy),
                )
                .unwrap_or_default();
                modifiers.perfect_shot = perfect != 0;
                let elemental_primary = selected
                    .weapon
                    .ranged
                    .as_ref()
                    .is_some_and(|r| r.elemental_primary());
                let finish = |prey| {
                    let mut parts = boost_attack_components(damage_parts, prey, talisman_damage)
                        .map(proficiency_damage);
                    let ranged = selected.weapon.ranged.as_ref();
                    if ranged.is_some() {
                        parts = ranged::native_health_primary_components(
                            elemental_primary,
                            parts,
                            health_change.as_ref(),
                        )?;
                    }
                    if elemental_primary {
                        parts.swap(0, 1);
                    }
                    let received_parts = parts;
                    let mut parts = finish_melee_components(
                        parts,
                        |primary| match (ranged, health_change.as_ref()) {
                            (None, Some(event)) => primary
                                .checked_neg()
                                .and_then(|value| event.primary(value).ok())
                                .and_then(i64::checked_neg),
                            _ => Some(primary),
                        },
                        cruelty_drain,
                        |primary, secondary| {
                            if let Some(state) = states.get(&runtime, entry.actor, entry.session) {
                                state.finish_wheel_attack_components(
                                    primary,
                                    secondary,
                                    creature_health,
                                    creature_max_health,
                                    now.get(),
                                    crate::spell::cast::wheel_adjacent_target(
                                        &runtime,
                                        entry.actor,
                                        target,
                                    )?,
                                )
                            } else {
                                Some((primary, secondary))
                            }
                        },
                    )?;
                    parts[0] = parts[0].saturating_add(perfect).max(0);
                    if elemental_primary {
                        parts.swap(0, 1);
                    }
                    Some((
                        elite_attack_components(parts, talisman.elite(&race_key)),
                        received_parts,
                    ))
                };
                let Some((final_parts, received_parts)) = finish(prey) else {
                    continue;
                };
                let leech_parts = if prey == 0 {
                    final_parts
                } else {
                    finish(0).map_or([0, 0], |(parts, _)| parts)
                };
                let leech_damage =
                    u32::try_from(leech_parts[0].saturating_add(leech_parts[1]).max(0))
                        .unwrap_or(u32::MAX);
                let reflected = match runtime.native_health_event(target) {
                    Ok(event) => event.map_or([0; 2], |event| {
                        event.reflected_components(received_parts, false)
                    }),
                    Err(_) => continue,
                };
                let landed = final_parts[0].saturating_add(final_parts[1]);
                if landed <= 0 {
                    due.settled();
                    if selected.weapon.ranged.is_none() {
                        self.spend_weapon_charge(entry.session);
                    }
                    if train {
                        train_swing(
                            &mut states,
                            &runtime,
                            content,
                            entry,
                            &selected.weapon,
                            training_block,
                            now,
                            &mut trained,
                        );
                    }
                    continue;
                }
                due.at("hit_commit");
                let Some(plan) = swing_plan(
                    entry.actor,
                    swing.lineage,
                    ordinal,
                    landed,
                    &digest,
                    &race_key,
                    revision,
                ) else {
                    continue;
                };
                let Ok(resolved) = resolve_exact_actor(
                    &runtime.borrow_exact_actor_lookup(),
                    plan.occurrence(),
                    ExactActorProposal::client(target),
                ) else {
                    continue;
                };
                // Crystal weapons.cpp:360-372 marks melee cleave as an extension.
                let reflection = if (!extension || has_area)
                    && let Some(caster) = states.get(&runtime, entry.actor, entry.session)
                {
                    MonsterReflection::prepare(
                        &runtime,
                        target,
                        race_key.as_bytes(),
                        [
                            (damage_parts[0], "physical"),
                            (damage_parts[1], ranged::element_key(resolved_element)),
                        ],
                        caster.vitals().max_health,
                    )
                } else {
                    None
                };
                // The owner clock of this turn, in ms, stamps the hit's contributor and, for a lethal
                // hit, the death time the kill reward reads (§1.2).
                let committed = {
                    let Ok(mut cache) = kills.1.lock() else {
                        continue;
                    };
                    let item = selected.weapon.ranged.as_ref().map_or_else(
                        || selected.weapon.item_key.as_deref().unwrap_or(""),
                        |loadout| loadout.weapon.definition.production_key.as_str(),
                    );
                    let creature = if extension { "" } else { race_key.as_str() };
                    let objective = super::super::quest_hits::queue::DamageTarget {
                        actor: target,
                        ordinal,
                        creature,
                        item,
                        spell: None,
                    };
                    let Ok(mut hits) = cache.hits.prepare(
                        &runtime,
                        entry.actor,
                        swing.lineage,
                        std::slice::from_ref(&objective),
                    ) else {
                        continue;
                    };
                    let committed = crate::ability::commit::commit_exact_owner_swing_damage(
                        &mut runtime.borrow_exact_actor_commit_at_us(now.get()),
                        &resolved,
                        &plan,
                        entry.actor,
                        swing.lineage,
                        ordinal,
                    );

                    if hits.is_armed()
                        && committed
                            .as_ref()
                            .is_ok_and(|result| result.committed_health_loss().is_some())
                        && let Ok(Some(witness)) = runtime
                            .borrow_exact_actor_commit_at(now.get() / 1_000)
                            .committed_quest_hit_for_bound_attacker(
                                target,
                                entry.actor,
                                swing.lineage,
                                ordinal,
                                hits.includes_raid(),
                            )
                    {
                        hits.capture(witness, &objective);
                    }
                    committed
                };
                let Ok(result) = committed else {
                    continue;
                };
                due.settled();
                if selected.weapon.ranged.is_none() {
                    self.spend_weapon_charge(entry.session);
                }
                if result.committed_health_loss().is_some() {
                    states.apply_received_damage_reflection(
                        &runtime,
                        entry.actor,
                        entry.session,
                        reflected,
                        OwnerTime::from_micros(now.get()),
                    );
                }
                if let Some(applied) = result.committed_health_loss()
                    && let Some(map) = self.bundle_map()
                    && let Ok(stamp) = runtime.issue_owner_work()
                    && let Some(cue) = crate::map::facts::CreatureVisualCue::player_swing_damage(
                        &runtime,
                        stamp,
                        entry.actor,
                        target,
                        applied,
                        swing_element(&selected.weapon),
                        perfect != 0,
                    )
                {
                    map.facts.emit_creature_visual(&runtime, cue);
                    if let Some(effect) = hit_effect
                        && let Ok(stamp) = runtime.issue_owner_work()
                        && let Some(cue) = crate::map::facts::CreatureVisualCue::player_hit_effect(
                            &runtime,
                            stamp,
                            entry.actor,
                            target,
                            effect,
                        )
                    {
                        map.facts.emit_creature_visual(&runtime, cue);
                    }
                }
                if result.applied
                    && let Some(reflection) = reflection
                {
                    reflection.apply(
                        &runtime,
                        &mut states,
                        (entry.actor, entry.session),
                        &race_key,
                        OwnerTime::from_micros(now.get()),
                    );
                }
                if result.applied
                    && result.health_after > 0
                    && selected
                        .weapon
                        .ranged
                        .as_ref()
                        .and_then(|r| r.scripted_arrow())
                        == Some(ranged::ScriptedArrow::Poison)
                {
                    ranged::apply_creature_poison(
                        &mut runtime,
                        target,
                        entry.actor,
                        &root,
                        swing_occurrence(entry.actor, swing.lineage, ordinal, b"poison-arrow"),
                        now,
                    );
                }
                if result.committed_health_loss().is_some() {
                    self.publish_hit_modifiers(
                        &runtime,
                        &mut states,
                        (entry.actor, entry.session),
                        (target, Some(snapshot.position)),
                        plan.occurrence().id().as_str(),
                        modifiers,
                    );
                }
                if !extension && result.applied {
                    publish_hit_sound(
                        &mut states,
                        &runtime,
                        content,
                        entry.actor,
                        &selected.weapon,
                    );
                }
                if result.applied {
                    let value = u32::try_from(
                        result
                            .health_before
                            .saturating_sub(result.health_after)
                            .max(0),
                    )
                    .unwrap_or(0);
                    let primary =
                        super::super::item_spell_augments::leech_projection::owner_damage_amount(
                            &runtime,
                            target,
                            final_parts[0],
                            result.health_before,
                            0,
                        )
                        .unwrap_or(final_parts[0]);
                    let primary = reported_primary(primary, value);
                    let element = ranged::analyser_element(resolved_element);
                    states.analyser.impact(
                        entry.actor,
                        entry.session,
                        primary,
                        Some(oteryn_protocol_oteryn::damage_element::DamageElement::Physical),
                    );
                    states.analyser.impact(
                        entry.actor,
                        entry.session,
                        value.saturating_sub(primary),
                        Some(element),
                    );
                }
                if train {
                    train_swing(
                        &mut states,
                        &runtime,
                        content,
                        entry,
                        &selected.weapon,
                        training_block,
                        now,
                        &mut trained,
                    );
                }
                let outcomes = charm_target.outcomes(
                    &states,
                    &runtime,
                    self.imported_charms,
                    entry.actor,
                    entry.session,
                    &race_key,
                    &root,
                    swing_occurrence(entry.actor, swing.lineage, ordinal, b"committed-hit"),
                    |source| {
                        CharmHookEvent::committed_hit(
                            &result,
                            source,
                            CharmAttackerFacts {
                                level: character_facts.level,
                                max_health: u64::from(character_facts.max_health),
                                max_mana: u64::from(character_facts.max_mana),
                            },
                            creature_max_health,
                        )
                    },
                );
                charm_combat::committed_hit_bonuses(&mut offence, &outcomes, cleave);
                if !cleave {
                    // Canary on_combat_taskboard.lua:24-27 adds the proc to the ordinary
                    // life skill. The owner uses the retained pre-Prey, pre-overkill basis.
                    offence.life_leech = offence.life_leech.saturating_add(talisman_life);
                }
                // Keep the owner's Enrage callback even though Leech excludes Prey
                // and HP clipping. A failed projection suppresses only regeneration,
                // never the already committed hit or its remaining kill/charm work.
                if let Ok(leech_damage) = crate::gameplay_transport::item_spell_augments::leech_projection::owner_damage_basis(
                    &runtime, target, leech_damage, result.health_before, 0,
                ) {
                    equipped_offence::leech_hit(
                        &mut states, &runtime, entry.actor, entry.session, &offence,
                        (leech_damage, leech_targets), &result,
                    );
                }
                if result.committed_health_loss().is_some()
                    && snapshot.state.master.is_none()
                    && !snapshot.state.policy.is_familiar
                {
                    states.prey_activity(&runtime, entry.actor, entry.session, super::super::prey::PreyActivity {
                        creature: &race_key,
                        kind: oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::DealtDamage,
                        now: now.get(),
                    });
                }
                record_hit_activity(
                    entry,
                    &runtime,
                    content,
                    target,
                    now,
                    &result,
                    &mut activity_cells,
                );
                if result.committed_health_loss().is_some() {
                    kills.boss_damage_dealt(&runtime, target, entry.actor, entry.session);
                }
                // Source-qualified leaf damage uses the existing independent replay stream.
                // It neither consumes another player command nor re-enters Charm evaluation.
                let mut lethal_result = result;
                if result.committed_health_loss().is_some() {
                    for outcome in &outcomes {
                        if let Some(CharmEffectOutcome::PreventCreatureFlee { duration_ms }) =
                            charm_combat::effect(outcome)
                            && runtime.companion_snapshot(target).is_ok_and(|s| {
                                s.health > 0
                                    && s.state.master.is_none()
                                    && !s.state.policy.is_familiar
                            })
                            && let Some(until) =
                                now.get().checked_add(u64::from(duration_ms) * 1_000)
                        {
                            let creature = crate::content::ProjectV2DefinitionRef {
                                family: crate::content::ProjectV2Family::Creature,
                                key: snapshot.state.policy.definition_key.clone(),
                                revision: snapshot.state.policy.definition_revision.clone(),
                            };
                            if states.monster_melee.creature_ai.state(target).is_none() {
                                let _ = states.monster_melee.creature_ai.admit_native_creature(
                                    &runtime,
                                    content,
                                    target,
                                    &creature,
                                    now.get(),
                                );
                            }
                            states
                                .monster_melee
                                .creature_ai
                                .apply_fatal_hold(target, until);
                        }
                        if let Some(CharmEffectOutcome::ParalyseCreature { duration_ms }) =
                            charm_combat::effect(outcome)
                        {
                            charm_combat::paralyse_creature(
                                &mut runtime,
                                entry.actor,
                                entry.session,
                                target,
                                duration_ms,
                                &root,
                                swing_occurrence(
                                    entry.actor,
                                    swing.lineage,
                                    ordinal,
                                    b"committed-hit",
                                ),
                                now.get(),
                            );
                        }
                    }
                }
                if result.applied
                    && result.health_after > 0
                    && result.health_before > result.health_after
                {
                    for outcome in &outcomes {
                        let Some(CharmEffectOutcome::ProcDamage { damage, amount }) =
                            charm_combat::effect(outcome)
                        else {
                            continue;
                        };
                        let Some(draw) = swing_draw(
                            &root,
                            entry.actor,
                            swing.lineage,
                            ordinal,
                            b"charm-armor",
                            "attack.charm-armor",
                            0,
                            i64::MAX,
                        ) else {
                            continue;
                        };
                        let Some(amount) = charm_combat::damage_amount(
                            &runtime,
                            target,
                            damage,
                            amount,
                            draw as u64,
                        )
                        .filter(|n| *n > 0) else {
                            continue;
                        };
                        let amount = if talisman.elite(&race_key) {
                            elite_bounty::outgoing(amount)
                        } else {
                            amount
                        };
                        if amount == 0 {
                            continue;
                        }
                        let stream = format!(
                            "charm-attack:{}:{}",
                            swing.lineage.command_id().get(),
                            outcome.charm_key
                        );
                        if let Ok(child) = runtime.commit_source_damage_at_us(
                            target,
                            entry.actor,
                            entry.session,
                            stream.as_bytes(),
                            u64::from(ordinal),
                            amount,
                            now.get(),
                        ) {
                            if child.committed_health_loss().is_some() {
                                runtime.record_tibiadrome_source_hit(entry.actor, target);
                            }
                            if child.applied {
                                states.analyser.charm_impact(
                                    &runtime,
                                    entry.actor,
                                    entry.session,
                                    super::super::analyser::CharmImpact {
                                        target,
                                        result: child,
                                        element: damage.element,
                                        key: &outcome.charm_key,
                                    },
                                );
                            }
                            record_hit_activity(
                                entry,
                                &runtime,
                                content,
                                target,
                                now,
                                &child,
                                &mut activity_cells,
                            );
                            lethal_result = child;
                        }
                    }
                }
                if lethal_result.health_after <= 0 {
                    let lethal = crate::combat::CapturedRewardPrincipal {
                        character: lease.character_id(),
                        lease_generation: lease.generation(),
                        session: entry.session,
                        actor: entry.actor,
                    };
                    // Canary 47dfd51f iobestiary.cpp:51-97: Carnage affects only the four
                    // cardinal neighbouring monsters. Source damage never re-enters charms.
                    for outcome in &outcomes {
                        let Some(CharmEffectOutcome::AreaDamageAroundKill { damage, amount }) =
                            charm_combat::effect(outcome)
                        else {
                            continue;
                        };
                        let origin = snapshot.position;
                        let neighbours: Vec<_> = runtime
                            .visible_entities_near(origin, 1)
                            .creatures
                            .into_iter()
                            .filter_map(|creature| {
                                let candidate = runtime.companion_snapshot(creature.actor).ok()?;
                                let at = candidate.position;
                                (creature.actor != target
                                    && candidate.health > 0
                                    && candidate.state.master.is_none()
                                    && !candidate.state.policy.is_familiar
                                    && candidate.state.policy.flags.attackable
                                    && at.floor == origin.floor
                                    && ((at.x == origin.x && at.y.abs_diff(origin.y) == 1)
                                        || (at.y == origin.y && at.x.abs_diff(origin.x) == 1)))
                                    .then_some(creature.actor)
                            })
                            .collect();
                        for neighbour in neighbours {
                            let occurrence =
                                swing_occurrence(neighbour, swing.lineage, ordinal, b"carnage");
                            let Ok(draw) =
                                oteryn_simulation_determinism::deterministic_decision_u64(
                                    &root,
                                    occurrence,
                                    "charm.carnage-armor",
                                    0,
                                )
                            else {
                                continue;
                            };
                            let Some(amount) = charm_combat::damage_amount(
                                &runtime, neighbour, damage, amount, draw,
                            )
                            .filter(|amount| *amount > 0) else {
                                continue;
                            };
                            let amount =
                                if runtime
                                    .companion_snapshot(neighbour)
                                    .is_ok_and(|candidate| {
                                        talisman.elite(&candidate.state.policy.definition_key)
                                    })
                                {
                                    elite_bounty::outgoing(amount)
                                } else {
                                    amount
                                };
                            if amount == 0 {
                                continue;
                            }
                            let stream = format!(
                                "charm-carnage:{}:{}:{}",
                                swing.lineage.command_id().get(),
                                outcome.charm_key,
                                hex(&target.placement_identity())
                            );
                            let Ok(child) = runtime.commit_source_damage(
                                neighbour,
                                entry.actor,
                                entry.session,
                                stream.as_bytes(),
                                u64::from(ordinal),
                                amount,
                                now.get() / 1_000,
                            ) else {
                                continue;
                            };
                            if child.committed_health_loss().is_some() {
                                runtime.record_tibiadrome_source_hit(entry.actor, neighbour);
                            }
                            if child.applied {
                                kills.boss_damage_dealt(
                                    &runtime,
                                    neighbour,
                                    entry.actor,
                                    entry.session,
                                );
                                states.analyser.charm_impact(
                                    &runtime,
                                    entry.actor,
                                    entry.session,
                                    super::super::analyser::CharmImpact {
                                        target: neighbour,
                                        result: child,
                                        element: damage.element,
                                        key: &outcome.charm_key,
                                    },
                                );
                                record_hit_activity(
                                    entry,
                                    &runtime,
                                    content,
                                    neighbour,
                                    now,
                                    &child,
                                    &mut activity_cells,
                                );
                                if child.health_after == 0 {
                                    settle_kill(
                                        entry,
                                        &mut runtime,
                                        kills,
                                        self.reward_table(),
                                        self.imported_charms,
                                        &activity_cells,
                                        &states,
                                        neighbour,
                                        lethal,
                                        now,
                                        false,
                                    );
                                }
                            }
                        }
                    }
                    settle_kill(
                        entry,
                        &mut runtime,
                        kills,
                        self.reward_table(),
                        self.imported_charms,
                        &activity_cells,
                        &states,
                        target,
                        lethal,
                        now,
                        !extension,
                    );
                }
            }
            // Complete this swing (including cleave) before its health callback;
            // leave later attackers' untouched clocks for the next coalesced turn.
            if runtime
                .pending_cloak_blood_events(1)
                .is_ok_and(|events| !events.is_empty())
            {
                states.owner_wake.notify_one();
                break;
            }
        }
        #[cfg(test)]
        if super::super::pvp_live::faults::take(
            super::super::pvp_live::faults::Point::FreshImpactBusy,
        ) {
            return;
        }
        (runtime, states, objects, attack) = self
            .drain_pvp_impacts(
                &mut pvp_permit,
                (runtime, states, objects, attack),
                room,
                content,
                (&root, &digest, constants, now),
                &mut trained,
                &mut stalled_pvp,
                &equipment,
            )
            .await;
        drop(attack);
        drop(objects);
        drop(states);
        drop(runtime);
        // No later Item command can overtake the normal hit's source callback.
        let _ = self.drain_cloak_blood_with_permit(&pvp_permit).await;
        drop(pvp_permit);
        self.save_trained_levels(trained).await;
        let _ = self.drain_native_quest_hits().await;
    }
}

fn apply_wheel_leech(
    offence: &mut oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
    wheel: &oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects,
) {
    offence.life_leech = offence
        .life_leech
        .saturating_add(u16::try_from(wheel.life_leech_hundredths_percent).unwrap_or(u16::MAX));
    offence.mana_leech = offence
        .mana_leech
        .saturating_add(u16::try_from(wheel.mana_leech_hundredths_percent).unwrap_or(u16::MAX));
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod wheel_leech_tests {
    use super::*;

    #[test]
    fn conviction_leech_joins_equipment_without_wrapping() {
        let mut offence =
            oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
                life_leech: 1_000,
                mana_leech: u16::MAX - 5,
                ..Default::default()
            };
        let wheel = oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects {
            life_leech_hundredths_percent: 250,
            mana_leech_hundredths_percent: 10,
            ..Default::default()
        };

        apply_wheel_leech(&mut offence, &wheel);

        assert_eq!(offence.life_leech, 1_250);
        assert_eq!(offence.mana_leech, u16::MAX);
    }
}

fn battle_instinct_for_actor(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Option<oteryn_gameplay_progression::wheel_effects::BattleInstinctBonuses> {
    let adjacent = crate::spell::cast::wheel_adjacent_monsters(runtime, actor)?;
    let data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded().ok()?;
    oteryn_gameplay_progression::wheel_effects::battle_instinct_bonuses(data.wheel(), adjacent)
}

impl ChannelAttackStates {
    /// Queues one hit of `master`'s creature on `target`, the player the master attacks. It is a
    /// hit of the master in every way but its strength: the queue reads the master's right to hit
    /// that player just before the hit, and the damage, the skull and the frag are the master's.
    /// It takes the master's next swing ordinal, for a victim accepts one attacker's hits in order.
    pub(in crate::gameplay_transport) fn queue_companion_hit(
        &mut self,
        runtime: &ChannelRuntimeV1,
        (blow, conditions): (
            &creature_blow::CreatureBlow,
            &[crate::foundation::ConditionDefinition],
        ),
        (master, session): (ExactActorRef, GameSessionId),
        target: ExactActorRef,
    ) -> Option<()> {
        // A condition reaches a player with the damage of its hit; alone it has no owner there.
        if blow.only_conditions() {
            return None;
        }
        let think = CompanionHit {
            creature: blow.attacker,
            think: blow.sequence,
            spell: blow.spell,
        };
        // A creature whose last hits still wait for their read hits nobody meanwhile.
        if self.pending_pvp.iter().any(|hit| {
            hit.companion.is_some_and(|queued| {
                queued.creature == think.creature && queued.think != think.think
            })
        }) {
            return None;
        }
        let index = self.index(master, session)?;
        let (_, lineage) = self.entries[index]
            .state
            .held_target_lineage()
            .filter(|(held, _)| *held == target)?;
        let target_session = runtime.present_player_lease(target).ok()?.0;
        let lease = runtime.bound_attacker_lease(master, session).ok()?;
        self.pending_pvp.try_reserve(1).ok()?;
        let ordinal = self.entries[index].next_ordinal;
        // The last ordinal of the lineage is left to the master's own swing, which ends it.
        self.entries[index].next_ordinal = ordinal.checked_add(1)?;
        self.pending_pvp.push_back(PvpSwing {
            primary: target,
            companion: Some(think),
            conditions: conditions
                .iter()
                .filter_map(super::super::pvp_live::summon_hit_condition)
                .collect(),
            target_session,
            leech: None,
            actor: master,
            session,
            extension: true,
            train: false,
            target,
            lineage,
            ordinal,
            components: (
                i64::from(blow.damage),
                0,
                crate::content::ProjectV2RangedElement::Physical,
            ),
            outgoing_percent: 100,
            modifiers: HitModifiers::default(),
            committed_impact: None,
            effect: None,
            revision: "formula:creature-melee",
            weapon: WeaponFacts {
                weapon: SwingWeapon::Fists,
                item_key: None,
                ranged: None,
                content_digest: runtime.content_pin().server_artifact_digest(),
            },
            attacker: lease.character_id(),
            generation: lease.generation(),
        });
        Some(())
    }

    pub(in crate::gameplay_transport) fn reconcile_pvp_impact(
        &mut self,
        command: CommandRef,
        ordinal: u16,
        target: ExactActorRef,
        committed_impact: Option<(i64, Option<std::num::NonZeroU64>, Option<PvpBlock>)>,
    ) {
        let Some(hit) = self.pending_pvp.front_mut() else {
            return;
        };
        if (hit.lineage, hit.ordinal, hit.target) != (command, ordinal, target) {
            return;
        }
        if committed_impact.is_some() {
            hit.committed_impact = committed_impact;
        } else if hit.weapon.ranged.is_none() {
            self.pending_pvp.pop_front();
        }
    }
}

/// What the turn under the Channel guards decided about one queued PvP impact.
enum PvpLanding<'a> {
    /// The impact ended without a write, or stalls its attacker (`false`) for this turn.
    Done(bool),
    Swing(Box<LandingPvpSwing<'a>>),
}

/// A staged and reserved impact, and what its visuals and training need after the write.
struct LandingPvpSwing<'a> {
    staged: super::super::pvp_live::PendingPvpHit,
    write: super::super::pvp_live::PvpSwingWrite<'a>,
    magnitude: i64,
    block: Option<PvpBlock>,
    perfect_shot: bool,
}

/// SKILL-TRAIN-1: the swing at a creature trains the swing's skill by how its block met it.
impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    async fn drain_pvp_impacts<'owner>(
        &'owner self,
        permit: &mut SpellLanePermit,
        (mut runtime, mut states, mut objects, mut attack): AttackOwners<'owner>,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        facts: (
            &GameplayDecisionRoot,
            &[u8; 32],
            &AttackConstants,
            SemanticTimeMicros,
        ),
        trained: &mut TrainingDue,
        stalled: &mut Vec<ExactActorRef>,
        equipment: &PvpEquipment,
    ) -> AttackOwners<'owner> {
        while !permit.has_unresolved() {
            let Some(index) = attack
                .pending_pvp
                .iter()
                .position(|hit| !stalled.contains(&hit.actor))
            else {
                break;
            };
            let Some(hit) = attack.pending_pvp.remove(index) else {
                break;
            };
            // Receipt reconciliation refers to the front. Keep the in-flight
            // impact there across awaits without reordering any attacker's hits.
            attack.pending_pvp.push_front(hit.clone());
            let mut legality = Ok(None);
            let mut aimed = None;
            if hit.committed_impact.is_none()
                && !states.player_hidden_from(&runtime, hit.actor, hit.target, self.owner_now())
                && let Some(prepared) = super::super::pvp_live::PreparedPvpTarget::capture(
                    &runtime,
                    &states,
                    room,
                    &objects,
                    (hit.actor, hit.session),
                    hit.target,
                )
            {
                let modes = attack.expert_modes(hit.actor, hit.session);
                let equipment = equipment.get(&hit.target.placement_identity());
                drop(attack);
                drop(objects);
                drop(states);
                drop(runtime);
                legality = self
                    .read_pvp_target(
                        permit,
                        room,
                        hit.lineage,
                        modes,
                        &prepared,
                        equipment,
                        #[cfg(test)]
                        super::super::pvp_live::faults::EquipmentCheckpoint::Impact,
                    )
                    .await;
                (runtime, states, objects, attack) = self.lock_attack_owners().await;
                if !prepared.current_for(&runtime, &states, room, &objects)
                    || modes != attack.expert_modes(hit.actor, hit.session)
                    || states.player_hidden_from(&runtime, hit.actor, hit.target, self.owner_now())
                    || equipment.is_some_and(|read| !read.matches_runtime(&runtime, hit.target))
                {
                    stalled.push(hit.actor);
                    continue;
                }
                aimed = Some(prepared);
            }
            let landed = match self.land_pvp_swing(
                &mut runtime,
                &mut states,
                &mut attack,
                room,
                content,
                facts,
                &hit,
                trained,
                legality,
            ) {
                PvpLanding::Done(landed) => landed,
                PvpLanding::Swing(swing) => {
                    let LandingPvpSwing {
                        staged,
                        write,
                        magnitude,
                        block,
                        perfect_shot,
                    } = *swing;
                    // Both players are reserved and the window owns the hit from here: nobody
                    // waits for its transaction behind a Channel guard, and dropping this turn
                    // parks the hit in the lane.
                    let copies = self.pvp_swing_copies(&staged);
                    let health_loss = staged.target_health_loss();
                    let mut window = super::super::pvp_live::open_pvp_window(permit, staged);
                    drop(attack);
                    drop(objects);
                    drop(states);
                    drop(runtime);
                    let result = match &aimed {
                        Some(prepared) => {
                            self.commit_pvp_swing(&mut window, room, prepared, write)
                                .await
                        }
                        // A landing swing always read its target.
                        None => Err(crate::durability::DurabilityError::RootNotReady),
                    };
                    (runtime, states, objects, attack) = self.lock_attack_owners().await;
                    let result = self.settle_pvp_swing(&mut runtime, &mut states, window, result);
                    drop(copies);
                    match result {
                        Ok(true) => {
                            self.emit_pvp_swing_visuals(
                                &mut runtime,
                                &hit,
                                magnitude,
                                health_loss,
                                perfect_shot,
                            );
                            let now = facts.3;
                            finish_pvp_block(
                                &runtime,
                                &mut states,
                                &mut attack,
                                content,
                                (hit.target, block, now),
                                trained,
                            );
                            self.spend_pvp_charge(&hit);
                            finish_pvp_swing(
                                &mut states,
                                &runtime,
                                content,
                                &hit,
                                magnitude,
                                now,
                                trained,
                            );
                            true
                        }
                        Ok(false) => {
                            clear_refused_pvp_target(&mut attack, &hit);
                            true
                        }
                        Err(error) if super::super::pvp_live::retryable_pvp(&error) => false,
                        Err(_) => !permit.has_unresolved() && hit.weapon.ranged.is_none(),
                    }
                }
            };
            if landed {
                attack.pending_pvp.pop_front();
            } else {
                // A retryable read only stalls this attacker's impacts for the turn.
                stalled.push(hit.actor);
            }
        }
        if permit.has_unresolved() {
            states.owner_wake.notify_one();
        }
        (runtime, states, objects, attack)
    }

    /// PVP-DEFENCE-1 (`Creature::blockHit`, `Player::getDefense`): a PvP swing spends one of the
    /// target's blocks and meets the defence of what the target's hands hold, then the target's
    /// worn armor. A block trains the target's shielding (SKILL-TRAIN-1), and the attacker trains
    /// by what is left: a swing they stop commits nothing and trains as blocked.
    #[allow(clippy::too_many_arguments)]
    fn land_pvp_swing<'a>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        (root, digest, constants, now): (
            &GameplayDecisionRoot,
            &[u8; 32],
            &AttackConstants,
            SemanticTimeMicros,
        ),
        hit: &PvpSwing,
        trained: &mut TrainingDue,
        legality: Result<
            Option<super::super::pvp_live::PvpSwingTarget<'a>>,
            crate::durability::DurabilityError,
        >,
    ) -> PvpLanding<'a> {
        if let Some((magnitude, health_loss, block)) = hit.committed_impact {
            // The reconciled receipt no longer carries the landing's Perfect Shot bonus.
            self.emit_pvp_swing_visuals(runtime, hit, magnitude, health_loss, false);
            finish_pvp_block(
                runtime,
                states,
                attack,
                content,
                (hit.target, block, now),
                trained,
            );
            self.spend_pvp_charge(hit);
            finish_pvp_swing(states, runtime, content, hit, magnitude, now, trained);
            return PvpLanding::Done(true);
        }
        if !attack.holds_swing(
            (runtime, states),
            hit.actor,
            hit.session,
            hit.primary,
            hit.lineage,
            hit.extension,
        ) || !self
            .states
            .player_trades
            .allows_combat_write(hit.session, [])
            || !self
                .states
                .player_trades
                .allows_combat_write(hit.target_session, [])
            || hit.weapon.content_digest != *digest
        {
            return PvpLanding::Done(true);
        }
        let reaches = match hit.companion {
            Some(companion) => companion_reaches(runtime, room, companion, hit),
            None => {
                hit.weapon.ranged.is_some()
                    || target_facts(runtime, room, hit.actor, hit.session, hit.target, now)
                        .is_ok_and(|facts| facts.same_floor && facts.distance <= 1)
            }
        };
        if !reaches {
            // No ammunition or mana was paid. Preserve the target for a later swing.
            return PvpLanding::Done(true);
        }
        let Some(target_session) = states
            .actors
            .iter()
            .find(|(actor, _, _)| *actor == hit.target)
            .map(|(_, session, _)| *session)
        else {
            clear_refused_pvp_target(attack, hit);
            return PvpLanding::Done(true);
        };
        if target_session != hit.target_session {
            return PvpLanding::Done(true);
        }
        let modes = attack.expert_modes(hit.actor, hit.session);
        let target_protection = match legality {
            Ok(Some(current)) => current,
            Ok(None) => {
                clear_refused_pvp_target(attack, hit);
                return PvpLanding::Done(true);
            }
            Err(_) => return PvpLanding::Done(false),
        };
        // Crystal combat.cpp:790-803 halves the damage of an attacking player; a summon's stays.
        let components = if hit.companion.is_some() {
            Some(hit.components)
        } else {
            pvp_swing_components(
                hit.components,
                target_protection.black,
                hit.outgoing_percent,
            )
        };
        let Some(components) = components else {
            return PvpLanding::Done(true);
        };
        let Some(occurrence) =
            swing_ability_occurrence(hit.actor, hit.lineage, hit.ordinal, digest, hit.revision)
        else {
            return PvpLanding::Done(true);
        };
        if (components.0 > 0 || components.1 > 0)
            && states
                .get(runtime, hit.target, target_session)
                .is_some_and(|target| {
                    crate::spell::actor_conditions::ruse_dodges(
                        runtime,
                        hit.target,
                        target,
                        occurrence.id().as_str().as_bytes(),
                        0,
                    )
                })
        {
            self.spend_pvp_charge(hit);
            finish_pvp_swing(states, runtime, content, hit, 0, now, trained);
            return PvpLanding::Done(true);
        }
        let ranged_damage = hit.weapon.ranged.as_ref().and_then(|ranged| {
            ranged_player_damage(
                ranged,
                hit,
                components,
                constants,
                root,
                states.target_armor(runtime, hit.target, target_session),
                states.target_physical_protection(runtime, hit.target, target_session),
            )
        });
        let (physical_raw, secondary_raw, converted_element) = components;
        // The physical primary meets a block even on a pure elemental swing.
        let spell = hit.companion.and_then(|companion| companion.spell);
        let block = if hit.weapon.ranged.is_some() || spell.is_some() {
            None
        } else {
            attack.preview_pvp_block(runtime, states, hit.target, target_session, now)
        };
        let defence = block.and_then(|block| block.bounds);
        let armor = states.target_armor(runtime, hit.target, target_session);
        let protection = states.target_physical_protection(runtime, hit.target, target_session);
        let Some(mitigated) = (if hit.weapon.ranged.is_some() {
            ranged_damage
                .as_ref()
                .and_then(|read| read.primary.0.checked_add(read.secondary.0))
                .map(i64::from)
        } else {
            let reduce = |damage, defence, armor| {
                swing_mitigated(
                    root,
                    constants,
                    hit.actor.placement_identity(),
                    (
                        *hit.lineage.game_session_id().as_bytes(),
                        hit.lineage.command_id().get(),
                    ),
                    hit.ordinal,
                    damage,
                    defence,
                    armor,
                )
            };
            // A spell of the attacker's creature meets the armour only where it says so.
            let physical = spell.is_none_or(|spell| {
                spell.kind == Some(crate::player_lethal::PlayerHitKind::Physical)
            });
            if !physical {
                Some(physical_raw)
            } else if spell.is_some_and(|spell| !spell.armor) {
                player_melee_after_defence(physical_raw, protection, Some)
            } else {
                reduce(physical_raw, defence, 0).and_then(|damage| {
                    player_melee_after_defence(damage, protection, |protected| {
                        reduce(protected, None, armor)
                    })
                })
            }
        }) else {
            return PvpLanding::Done(true);
        };
        let Some(perfect_damage) = perfect_shot::damage(
            runtime,
            (hit.actor, hit.target),
            hit.weapon.ranged.as_deref(),
            hit.extension,
            |dx, dy| {
                equipped_offence::attacker_offence(states, runtime, hit.actor, hit.session)
                    .perfect_damage(dx, dy)
            },
        ) else {
            return PvpLanding::Done(true);
        };
        let parts = if hit.weapon.ranged.is_some() {
            let Some(read) = &ranged_damage else {
                return PvpLanding::Done(true);
            };
            *read
        } else {
            let Ok(primary) = u32::try_from(mitigated) else {
                return PvpLanding::Done(true);
            };
            crate::spell::cast::WheelAttackComponents {
                primary: (
                    primary,
                    spell
                        .and_then(|spell| spell.kind)
                        .unwrap_or(crate::player_lethal::PlayerHitKind::Physical),
                ),
                secondary: (
                    u32::try_from(secondary_raw).unwrap_or(0),
                    match converted_element {
                        crate::content::ProjectV2RangedElement::Fire => {
                            crate::player_lethal::PlayerHitKind::Fire
                        }
                        crate::content::ProjectV2RangedElement::Earth => {
                            crate::player_lethal::PlayerHitKind::Earth
                        }
                        crate::content::ProjectV2RangedElement::Ice => {
                            crate::player_lethal::PlayerHitKind::Ice
                        }
                        crate::content::ProjectV2RangedElement::Energy => {
                            crate::player_lethal::PlayerHitKind::Energy
                        }
                        crate::content::ProjectV2RangedElement::Death => {
                            crate::player_lethal::PlayerHitKind::Death
                        }
                        crate::content::ProjectV2RangedElement::Physical => {
                            crate::player_lethal::PlayerHitKind::Physical
                        }
                    },
                ),
            }
        };
        let Some(attacker) = states.get(runtime, hit.actor, hit.session) else {
            return PvpLanding::Done(true);
        };
        let Some(target) = states.get(runtime, hit.target, target_session) else {
            return PvpLanding::Done(true);
        };
        let mut spends = std::collections::BTreeSet::new();
        let charges = target_protection.charges();
        let mut after_equipment = |magnitude: u32, kind: crate::player_lethal::PlayerHitKind| {
            let magnitude = if let Some(charges) = &charges {
                charges.mitigate(&mut spends, magnitude, kind)?
            } else {
                magnitude
            };
            let sum = creature_blow::worn_resistance(kind)
                .and_then(|kind| target.equipped_element_protection(kind));
            let magnitude = match sum {
                Some(sum) => apply_protection(i64::from(magnitude), sum)?,
                None => i64::from(magnitude),
            };
            let magnitude = if hit.weapon.ranged.is_none() {
                super::monk_shrines::taken(
                    &self.states.quest_sessions,
                    target_session,
                    target.character_facts().vocation,
                    magnitude,
                )?
            } else {
                magnitude
            };
            u32::try_from(magnitude).ok()
        };
        let source = crate::spell::cast::WheelAttackActor {
            actor: hit.actor,
            session: hit.session,
            state: attacker,
        };
        let struck = crate::spell::cast::WheelAttackActor {
            actor: hit.target,
            session: target_session,
            state: target,
        };
        let damage = if hit.companion.is_some() {
            crate::spell::cast::PreparedWheelAttackHit::prepare_companion(
                runtime,
                source,
                struck,
                parts,
                now.get(),
                &mut after_equipment,
            )
        } else {
            crate::spell::cast::PreparedWheelAttackHit::prepare(
                runtime,
                source,
                struck,
                parts,
                perfect_damage,
                now.get(),
                &mut after_equipment,
            )
        };
        let Some(damage) = damage else {
            return PvpLanding::Done(true);
        };
        let magnitude = i64::from(damage.magnitude());
        if magnitude == 0 && spends.is_empty() {
            finish_pvp_block(
                runtime,
                states,
                attack,
                content,
                (hit.target, block, now),
                trained,
            );
            self.spend_pvp_charge(hit);
            finish_pvp_swing(states, runtime, content, hit, magnitude, now, trained);
            return PvpLanding::Done(true);
        }
        let atom = actor_atom(hit.target);
        let mut conditions = hit
            .conditions
            .iter()
            .filter(|_| magnitude > 0)
            .enumerate()
            .map(|(index, definition)| {
                let tag = [b"summon-condition:".as_slice(), &index.to_be_bytes()].concat();
                (
                    definition.clone(),
                    swing_occurrence(hit.actor, hit.lineage, hit.ordinal, &tag),
                )
            })
            .collect::<Vec<_>>();
        let poison = hit
            .weapon
            .ranged
            .as_ref()
            .filter(|_| magnitude > 0)
            .and_then(|r| r.scripted_arrow())
            .filter(|arrow| *arrow == ranged::ScriptedArrow::Poison)
            .and_then(|_| ranged::poison_definition())
            .map(|definition| {
                (
                    definition,
                    swing_occurrence(hit.actor, hit.lineage, hit.ordinal, b"poison-arrow"),
                )
            });
        conditions.extend(poison);
        let batch = crate::spell::combat_batch::OwnerCombatBatch {
            caster: hit.actor,
            attacker: hit.attacker,
            current_lease_generation: hit.generation,
            command: hit.lineage,
            occurrence: occurrence.into(),
            binding: b"oteryn:pvp-melee:v1".to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1000,
            effects: vec![crate::spell::combat_batch::OwnerCombatEffect {
                target: hit.target,
                sub_ordinal: 0,
                change: crate::spell::combat_batch::OwnerCombatChange::Damage {
                    target_atom: atom,
                    magnitude,
                },
            }],
            deferred: None,
        };
        let perfect_shot = perfect_damage != 0;
        let Some((staged, write)) = self.stage_pvp_swing(
            runtime,
            states,
            batch,
            hit.ordinal,
            modes,
            super::super::pvp_live::PvpSwingProtection {
                target: target_protection,
                leech: hit.leech.as_ref(),
                spends,
                block,
            },
            damage,
            conditions,
            HitModifiers {
                perfect_shot,
                ..hit.modifiers
            },
        ) else {
            clear_refused_pvp_target(attack, hit);
            return PvpLanding::Done(true);
        };
        PvpLanding::Swing(Box::new(LandingPvpSwing {
            staged,
            write,
            magnitude,
            block,
            perfect_shot,
        }))
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A committed PvP swing shows the HP it took to the attacker and the struck player,
    /// and its critical or fatal hit effect to every observer of the target tile.
    /// The weapon of the player pays for its own hit, not for one of its creature.
    fn spend_pvp_charge(&self, hit: &PvpSwing) {
        if hit.companion.is_none() && hit.weapon.ranged.is_none() {
            self.spend_weapon_charge(hit.session);
        }
    }

    fn emit_pvp_swing_visuals(
        &self,
        runtime: &mut ChannelRuntimeV1,
        hit: &PvpSwing,
        magnitude: i64,
        health_loss: Option<std::num::NonZeroU64>,
        perfect_shot: bool,
    ) {
        if magnitude <= 0 {
            return;
        }
        let Some(map) = self.bundle_map() else {
            return;
        };
        if let Some(applied) = health_loss
            && let Ok(stamp) = runtime.issue_owner_work()
            && let Some(cue) = crate::map::facts::CreatureVisualCue::player_swing_damage(
                runtime,
                stamp,
                hit.actor,
                hit.target,
                applied,
                hit_element(hit),
                perfect_shot,
            )
        {
            map.facts.emit_creature_visual(runtime, cue);
        }
        if let Some(effect) = hit.effect
            && let Ok(stamp) = runtime.issue_owner_work()
            && let Some(cue) = crate::map::facts::CreatureVisualCue::player_hit_effect(
                runtime, stamp, hit.actor, hit.target, effect,
            )
        {
            map.facts.emit_creature_visual(runtime, cue);
        }
    }
}

/// Whether the attacker's creature may still hit `hit`'s target: it is the attacker's, stands
/// within its reach of the target and outside a protection zone.
fn companion_reaches(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    companion: CompanionHit,
    hit: &PvpSwing,
) -> bool {
    let owned = runtime
        .companion_snapshot(companion.creature)
        .is_ok_and(|snapshot| {
            snapshot
                .state
                .master
                .is_some_and(|master| (master.actor, master.session) == (hit.actor, hit.session))
        });
    let (Ok(from), Ok(to)) = (
        runtime.read_actor_position(companion.creature),
        runtime.read_actor_position(hit.target),
    ) else {
        return false;
    };
    let same_place = from.context() == to.context();
    let (from, to) = (from.position(), to.position());
    owned
        && same_place
        && from.floor == to.floor
        && companion_range(companion.spell, from, to)
        && in_protection_zone(room, from) == Some(false)
}

/// Whether `from` and `to` on one floor are within a melee hit or within `spell`'s range.
fn companion_range(
    spell: Option<creature_blow::SpellBlow>,
    from: MovementLocalPosition,
    to: MovementLocalPosition,
) -> bool {
    let within = match spell {
        None => 1,
        Some(spell) if spell.range == 0 => {
            return crate::ai_think::companion::companion_sees(from, to);
        }
        Some(spell) => u32::from(spell.range),
    };
    from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) <= within
}

fn hit_element(hit: &PvpSwing) -> oteryn_protocol_oteryn::damage_element::DamageElement {
    match hit
        .companion
        .and_then(|companion| companion.spell)
        .and_then(|spell| spell.kind)
    {
        Some(kind) => crate::gameplay_transport::analyser::element(kind),
        None => swing_element(&hit.weapon),
    }
}

/// The element of a swing's primary damage: a wand, rod or storm arrow deals its own.
fn swing_element(weapon: &WeaponFacts) -> oteryn_protocol_oteryn::damage_element::DamageElement {
    weapon.ranged.as_ref().map_or(
        oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
        |ranged| ranged.primary_element(),
    )
}

fn clear_refused_pvp_target(attack: &mut ChannelAttackStates, hit: &PvpSwing) {
    if !hit.extension
        && attack
            .party_attack_state(hit.actor, hit.session)
            .and_then(|state| state.held_target_lineage())
            == Some((hit.target, hit.lineage))
        && let Some(index) = attack.index(hit.actor, hit.session)
    {
        attack.entries[index].finish_primary();
    }
}

fn finish_pvp_block(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    content: &NativeGameplayState,
    (target, block, now): (ExactActorRef, Option<PvpBlock>, SemanticTimeMicros),
    trained: &mut TrainingDue,
) {
    if let Some(block) = block
        && let Some((session, shield)) = attack.commit_pvp_block(runtime, target, block)
    {
        train_hit(
            states,
            runtime,
            content.training_formula(),
            target,
            session,
            oteryn_gameplay_progression::hit_training::SkillFamily::Shielding,
            now.get(),
            |hits| hits.block_hit(shield),
            trained,
        );
    }
}

fn finish_pvp_swing(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    hit: &PvpSwing,
    magnitude: i64,
    now: SemanticTimeMicros,
    trained: &mut TrainingDue,
) {
    if !hit.extension {
        publish_hit_sound(states, runtime, content, hit.actor, &hit.weapon);
    }
    train_pvp_swing(states, runtime, content, hit, magnitude, now, trained);
}

/// The attacker of `hit` trains its weapon skill by what the target's defence and armor left.
fn train_pvp_swing(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    hit: &PvpSwing,
    magnitude: i64,
    now: SemanticTimeMicros,
    trained: &mut TrainingDue,
) {
    let block = swing_block(magnitude);
    if !hit.train {
        return;
    }
    if let Some(ranged) = &hit.weapon.ranged {
        if matches!(ranged.damage, ranged::RangedDamage::Distance { .. }) {
            train_hit(
                states,
                runtime,
                content.training_formula(),
                hit.actor,
                hit.session,
                oteryn_gameplay_progression::hit_training::SkillFamily::Distance,
                now.get(),
                |hits| hits.distance_shot(Some(block)),
                trained,
            );
        }
        return;
    }
    train_hit(
        states,
        runtime,
        content.training_formula(),
        hit.actor,
        hit.session,
        swing_family(hit.weapon.weapon),
        now.get(),
        |hits| hits.melee_hit(block),
        trained,
    );
}

#[allow(clippy::too_many_arguments)]
fn train_swing(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    entry: &ActorAttack,
    weapon: &WeaponFacts,
    (previous, block): (Option<HitBlock>, HitBlock),
    now: SemanticTimeMicros,
    trained: &mut TrainingDue,
) {
    let distance = match weapon.ranged.as_ref().map(|ranged| ranged.damage) {
        Some(ranged::RangedDamage::Magic { .. }) => return,
        Some(ranged::RangedDamage::Distance { .. }) => true,
        None => false,
    };
    train_hit(
        states,
        runtime,
        content.training_formula(),
        entry.actor,
        entry.session,
        if distance {
            oteryn_gameplay_progression::hit_training::SkillFamily::Distance
        } else {
            swing_family(weapon.weapon)
        },
        now.get(),
        |hits| {
            if distance {
                if let Some(previous) = previous {
                    hits.distance_shot(Some(previous));
                }
                hits.distance_shot(Some(block))
            } else {
                if let Some(previous) = previous {
                    hits.melee_hit(previous);
                }
                hits.melee_hit(block)
            }
        },
        trained,
    );
}

pub(super) fn select_swing(
    entry: &mut ActorAttack,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    digest: [u8; 32],
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Option<SelectedSwing> {
    select_swing_result(entry, runtime, states, room, digest, now, constants).ok()
}

fn select_swing_result(
    entry: &mut ActorAttack,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    digest: [u8; 32],
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Result<SelectedSwing, swing_skip::Reason> {
    use swing_skip::Reason;
    let target = entry.state.target().ok_or(Reason::NoTarget)?;
    let player = states
        .get(runtime, entry.actor, entry.session)
        .ok_or(Reason::AttackerUnavailable)?;
    if !runtime.contains_live_creature(target)
        && states.player_hidden_from(runtime, entry.actor, target, now)
    {
        entry.clear_target();
        return Err(Reason::HiddenTarget);
    }
    if states.is_dead(entry.actor) {
        entry.clear_target();
        return Err(Reason::DeadAttacker);
    }
    // CONDITIONS-0 §3.5: applying `pacified` clears a running target.
    if pacified_applied_since(
        runtime,
        states,
        entry.actor,
        entry.session,
        entry.target_set_at,
    ) {
        entry.clear_target();
        return Err(Reason::Pacified);
    }
    // Canary Player::doAttacking pauses swings without dropping the held target or timer.
    if player
        .cooldowns
        .group_ready_at(oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY)
        .is_some_and(|until| now < until)
    {
        return Err(Reason::StairhopCooldown);
    }
    // SPELL-LOCK-2 §1.3: while the attacker's own slot is reserved by a pending spell
    // batch, its swing defers to a later turn; the held target and swing clock stay.
    if states.has_pending_spell_commit(entry.actor, entry.session)
        || runtime.assert_actor_spell_unreserved(entry.actor).is_err()
    {
        return Err(Reason::SpellPending);
    }
    // ATTACK-2: a swing waits for a swing weapon read under this pin. Its age says nothing:
    // the caller forgot it when its equipment moved (`ActorAttack::settle_weapon`), and the
    // attacker's own connection reads the next one (`refresh_attack_weapon`).
    let weapon = entry
        .weapon
        .as_ref()
        .filter(|facts| {
            facts.content_digest == digest
                && facts.matches_level(Some(player.character_facts().level))
        })
        .cloned()
        .ok_or(Reason::WeaponUnavailable)?;
    let mut character_facts = player.character_facts();
    character_facts.magic_level = player
        .owned_effective_magic_level(now.get())
        .map_err(|_| Reason::SkillUnavailable)?;
    // MELEE-SKILL-1: the swing reads the attacker's live skill of the swung weapon (fist for
    // fists) and live shielding, before the swing is taken, so an unresolved skill takes none.
    let attack_index = if weapon.ranged.is_some() {
        4
    } else {
        match weapon.weapon {
            SwingWeapon::Fists => 0,
            SwingWeapon::Melee { skill, .. } => skill.index(),
        }
    };
    let mut skills = player
        .swing_skills(attack_index, now.get())
        .ok_or(Reason::SkillUnavailable)?
        .unwrap_or(SwingSkills {
            attack: constants.starting_skill,
            shielding: constants.starting_skill,
        });
    if attack_index == 4
        && player
            .wheel_effects_at(now.get())
            .is_some_and(|effects| effects.active_unique_perks.contains("positional_tactics"))
        && crate::spell::cast::wheel_adjacent_monsters(runtime, entry.actor)
            .ok_or(Reason::PositionUnavailable)?
            == 0
    {
        // Crystal player_wheel.cpp:3009-3017: the no-adjacent-monster branch adds 3 distance.
        skills.attack = skills
            .attack
            .checked_add(3)
            .ok_or(Reason::SkillUnavailable)?;
    }
    let mut facts = target_facts(runtime, room, entry.actor, entry.session, target, now)
        .map_err(|_| Reason::PositionUnavailable)?;
    // Held-target loss is settled by the actual owner before the swing is selected.
    if let Some(ranged) = &weapon.ranged
        && facts.present_and_visible
        && facts.attackable_kind
        && facts.alive
    {
        if character_facts.level < u32::from(ranged.projectile_min_level) {
            return Err(Reason::ProjectileLevel);
        }
        ranged
            .ready(
                facts.distance,
                facts.present_and_visible,
                player.vitals().mana,
            )
            .map_err(Reason::Ranged)?;
        // Range was checked with the qualified launcher range. All other target gates and
        // the timer remain the existing attack owner's rules.
        facts.distance = facts.distance.min(1);
    }
    let swing = match entry
        .state
        .poll_swing(now, constants.attack_interval_micros(), &facts)
    {
        SwingPoll::Swing(swing) => swing,
        SwingPoll::Cleared(reason) => {
            entry.target_ref = None;
            return Err(Reason::Cleared(reason));
        }
        SwingPoll::NoTarget => return Err(Reason::NoTarget),
        SwingPoll::Waiting(reason) => return Err(Reason::Waiting(reason)),
        SwingPoll::NotDue { .. } => return Err(Reason::Cooldown),
    };
    // The ordinal advances on every swing, a zero draw included, so every swing has its
    // own RNG occurrence; the lineage ends at the last ordinal.
    let ordinal = entry.next_ordinal;
    match ordinal.checked_add(1) {
        Some(next) => entry.next_ordinal = next,
        None => entry.clear_target(),
    }
    Ok(SelectedSwing {
        target,
        character_facts,
        skills,
        weapon,
        swing,
        ordinal,
    })
}

fn player_melee_after_defence(
    damage: i64,
    protection: impl IntoIterator<Item = crate::content::ReferenceRationalPercent>,
    armor: impl FnOnce(i64) -> Option<i64>,
) -> Option<i64> {
    let protected = protection.into_iter().try_fold(damage, |damage, percent| {
        percent.validate().ok()?;
        let denominator = 100 * i128::from(percent.denominator);
        let reduction = i128::from(percent.numerator).clamp(-denominator, denominator);
        let remaining = i128::from(damage).checked_mul(denominator - reduction)? / denominator;
        i64::try_from(remaining).ok()
    })?;
    armor(protected)
}

/// Training observes the defence or armor block before the creature's mitigation.
pub(super) fn creature_melee_damage(
    policy: &oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicy,
    damage: i64,
    blocked: bool,
    armor: u32,
    reduce: impl Fn(i64, bool, u32) -> Option<(i64, HitBlock)>,
) -> Option<(HitBlock, i64)> {
    let (defended, defence_block) = reduce(damage, blocked, 0)?;
    if defended == 0 {
        return Some((defence_block, 0));
    }
    let resisted = creature_physical_resistance(policy, defended)?;
    let (armored, armor_block) = reduce(resisted, false, armor)?;
    let landed = creature_melee_mitigation(policy, armored)?;
    Some((armor_block, landed))
}

fn melee_swing_formula(
    constants: &AttackConstants,
    vocation: crate::spell::Vocation,
    weapon: SwingWeapon,
) -> (crate::spell::formula::Formula, u32, &'static str) {
    let (mut formula, revision) = if matches!(
        vocation,
        crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
    ) {
        (player_monk_formula(constants), "formula:player-monk")
    } else {
        match weapon {
            SwingWeapon::Fists => (player_fist_formula(constants), "formula:player-fist"),
            SwingWeapon::Melee { .. } => (player_melee_formula(constants), "formula:player-melee"),
        }
    };
    if matches!(
        weapon,
        SwingWeapon::Melee {
            attack: 0,
            elemental: Some(_),
            ..
        }
    ) {
        formula.minimum = crate::spell::formula::Expression::Const(0.0);
    }
    (formula, weapon.attack(constants.fist.attack), revision)
}

pub(super) struct SwingDamageContext<'a> {
    pub(super) root: &'a GameplayDecisionRoot,
    pub(super) offence: &'a EquippedOffence,
    pub(super) pure_elemental_with_attack_points: bool,
    pub(super) area: bool,
}

pub(super) fn draw_swing_damage(
    entry: &mut ActorAttack,
    runtime: &ChannelRuntimeV1,
    selected: &SelectedSwing,
    constants: &AttackConstants,
    context: SwingDamageContext<'_>,
) -> Option<(i64, &'static str)> {
    let SwingDamageContext {
        root,
        offence,
        pure_elemental_with_attack_points,
        area,
    } = context;
    let SelectedSwing {
        target,
        character_facts,
        skills,
        swing,
        ordinal,
        ..
    } = *selected;
    let creature = runtime.contains_live_creature(target);
    if selected.weapon.ranged.is_some() && creature {
        entry.record_fight(swing.at, constants);
    }
    let mut scripted = None;
    let (formula, attack_value, revision) = if let Some(ranged) = &selected.weapon.ranged {
        if !area {
            let from = runtime.read_actor_position(entry.actor).ok()?.position();
            let to = runtime.read_actor_position(target).ok()?.position();
            if !ranged.hits_target(entry, selected, from, to, root, offence)? {
                return Some((-1, "formula:player-distance"));
            }
        }
        scripted = ranged.scripted_arrow();
        ranged.formula()?
    } else {
        melee_swing_formula(constants, character_facts.vocation, selected.weapon.weapon)
    };
    let inputs = FormulaInputs {
        level: character_facts.level,
        magic_level: character_facts.magic_level,
        base_power: None,
        attack_skill: skills.attack,
        attack_value,
        attack_factor: AttackConstants::PLAYER_ATTACK_FACTOR,
        shielding_skill: skills.shielding,
        shield_defense: None,
    };
    if let Some(script) = scripted {
        return script.damage(
            &inputs,
            root,
            swing_occurrence(
                entry.actor,
                swing.lineage,
                ordinal,
                b"scripted-arrow-damage",
            ),
        );
    }
    let (mut minimum, mut maximum) = if let Some(ranged) = &selected.weapon.ranged {
        ranged.roll_bounds(&formula, &inputs, creature)?
    } else {
        formula.bounds(&inputs).ok()?
    };
    if pure_elemental_with_attack_points {
        minimum = i64::from(character_facts.level / 5);
        maximum = maximum.max(minimum);
    }
    let damage = swing_draw(
        root,
        entry.actor,
        swing.lineage,
        ordinal,
        b"damage-draw",
        "attack.damage",
        minimum,
        maximum,
    )?;
    if creature {
        entry.record_fight(swing.at, constants);
    }
    swing_lands(damage).then_some((damage, revision))
}

/// `Game::combatBlockHit`: a 0 swing still meets the target's defence and armor (it spends a
/// block and trains as a blocked hit), at a creature and, since PVP-DEFENCE-1, at a player.
const fn swing_lands(damage: i64) -> bool {
    damage >= 0
}

fn record_hit_activity(
    entry: &mut ActorAttack,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    target: ExactActorRef,
    now: SemanticTimeMicros,
    result: &crate::foundation::OwnerDamageResult,
    activity_cells: &mut Vec<SharedExperienceActivity>,
) {
    if result.applied
        && result.health_after < result.health_before
        && aggressive_monster(runtime, content, target)
    {
        entry.record_shared_experience_activity(runtime, now);
        if let Some(cell) = entry.shared_experience_activity {
            if let Some(old) = activity_cells
                .iter_mut()
                .find(|old| old.character == cell.character)
            {
                *old = cell;
            } else {
                activity_cells.push(cell);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn settle_kill(
    entry: &mut ActorAttack,
    runtime: &mut ChannelRuntimeV1,
    queue: &mut KillSettlementQueue,
    rewards: &crate::content::creature_reward::CreatureRewardTable,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    activity: &[SharedExperienceActivity],
    states: &super::super::actor_spell::ChannelSpellStates,
    target: ExactActorRef,
    lethal: crate::combat::CapturedRewardPrincipal,
    now: SemanticTimeMicros,
    clear: bool,
) {
    crate::gameplay_transport::kill_reward::record_creature_kill(
        runtime,
        crate::gameplay_transport::kill_reward::KillSink {
            prey: Some(states),
            queue,
            rewards,
            activity,
            charms: Some(charms),
        },
        target,
        lethal,
        now.get() / 1_000,
        Some(now),
    );
    // The shooter may have chosen another target while its shot was being paid.
    if clear && entry.state.target().is_none_or(|held| held == target) {
        entry.finish_primary();
    }
}

fn scale_outgoing(value: i64, retained: i32) -> Option<i64> {
    value
        .checked_mul(i64::from(retained))
        .map(|value| value / 100)
        .filter(|value| *value >= 0)
}

fn pvp_swing_components(
    (physical, secondary, element): (i64, i64, crate::content::ProjectV2RangedElement),
    black: bool,
    retained: i32,
) -> Option<(i64, i64, crate::content::ProjectV2RangedElement)> {
    let scale = |value| {
        let half = oteryn_gameplay_combat_rules::pvp::pvp_damage(u32::try_from(value).ok()?, black);
        scale_outgoing(i64::from(half), retained)
    };
    Some((scale(physical)?, scale(secondary)?, element))
}

fn ranged_player_damage(
    ranged: &ranged::RangedLoadout,
    hit: &PvpSwing,
    (physical, elemental, element): (i64, i64, crate::content::ProjectV2RangedElement),
    constants: &AttackConstants,
    root: &GameplayDecisionRoot,
    armor: u32,
    protection: impl IntoIterator<Item = crate::content::ReferenceRationalPercent>,
) -> Option<crate::spell::cast::WheelAttackComponents> {
    use crate::content::ProjectV2RangedElement as Element;
    let physical = if physical > 0 {
        player_melee_after_defence(physical, protection, |protected| {
            swing_mitigated(
                root,
                constants,
                hit.actor.placement_identity(),
                (
                    *hit.lineage.game_session_id().as_bytes(),
                    hit.lineage.command_id().get(),
                ),
                hit.ordinal,
                protected,
                None,
                armor,
            )
        })?
    } else {
        0
    };
    let element = match element {
        Element::Physical => crate::player_lethal::PlayerHitKind::Physical,
        Element::Death => crate::player_lethal::PlayerHitKind::Death,
        Element::Earth => crate::player_lethal::PlayerHitKind::Earth,
        Element::Energy => crate::player_lethal::PlayerHitKind::Energy,
        Element::Fire => crate::player_lethal::PlayerHitKind::Fire,
        Element::Ice => crate::player_lethal::PlayerHitKind::Ice,
    };
    let physical = u32::try_from(physical).ok()?;
    // A storm arrow's elemental primary meets armor too (Crystal BLOCKARMOR).
    let elemental = if ranged.elemental_primary()
        && !matches!(ranged.damage, ranged::RangedDamage::Magic { .. })
    {
        swing_mitigated(
            root,
            constants,
            hit.actor.placement_identity(),
            (
                *hit.lineage.game_session_id().as_bytes(),
                hit.lineage.command_id().get(),
            ),
            hit.ordinal,
            elemental,
            None,
            armor,
        )?
    } else {
        elemental
    };
    let elemental = u32::try_from(elemental).ok()?;
    let components = if ranged.elemental_primary() {
        crate::spell::cast::WheelAttackComponents {
            primary: (elemental, element),
            secondary: (0, element),
        }
    } else {
        crate::spell::cast::WheelAttackComponents {
            primary: (physical, crate::player_lethal::PlayerHitKind::Physical),
            secondary: (elemental, element),
        }
    };
    Some(components)
}

/// Canary weapons.cpp:23-33, player.cpp:11959-12053 (99902524): weapon
/// sounds originate at the wielder; the hit cue precedes the attack cue.
fn publish_hit_sound(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    actor: ExactActorRef,
    weapon: &WeaponFacts,
) {
    let Ok(position) = runtime.read_actor_position(actor) else {
        return;
    };
    let (cue, secondary) = if let Some(ranged) = &weapon.ranged {
        use crate::content::{ProjectV2RangedWeapon, ReferenceAmmoType};
        let Some(profile) = content
            .item_policy(
                &ranged.weapon.definition.production_key,
                &ranged.weapon.definition.revision_ref,
            )
            .and_then(|policy| policy.record().authoring.ranged.as_ref())
        else {
            return;
        };
        match profile {
            ProjectV2RangedWeapon::Distance {
                ammunition: ReferenceAmmoType::Arrow,
                ..
            } => (13, 6),
            ProjectV2RangedWeapon::Distance {
                ammunition: ReferenceAmmoType::Bolt,
                ..
            } => (14, 7),
            ProjectV2RangedWeapon::Wand(_) | ProjectV2RangedWeapon::Rod(_) => (17, 9),
            _ => (15, 8),
        }
    } else {
        let skill = match weapon.weapon {
            SwingWeapon::Fists => 0,
            SwingWeapon::Melee { skill, .. } => skill.index(),
        };
        (
            match skill {
                1 => 4,
                2 => 3,
                3 => 5,
                _ => 1,
            },
            0,
        )
    };
    if let Some(owner) = states.presentations.as_mut() {
        let _ = states.sounds.capture(owner, runtime);
    }
    states
        .sounds
        .record(runtime, actor, position.position(), cue, secondary);
}

// Native health callbacks change only primary; Cruelty scales each component
// before the shared Wheel owner. Keep both results through elemental conversion.
fn finish_melee_components(
    parts: [i64; 2],
    health_primary: impl FnOnce(i64) -> Option<i64>,
    cruelty_drain: Option<u64>,
    finish: impl FnOnce(i64, i64) -> Option<(i64, i64)>,
) -> Option<[i64; 2]> {
    let primary = super::cruelty_health_component(health_primary(parts[0])?, cruelty_drain)?;
    let secondary = super::cruelty_health_component(parts[1], cruelty_drain)?;
    // A zero Cruelty result exits Game's HP path before Wheel can add damage.
    if cruelty_drain.is_some() && primary == 0 && secondary == 0 {
        return None;
    }
    let (primary, secondary) = finish(primary, secondary)?;
    Some([primary, secondary])
}

fn boost_attack_components(parts: [i64; 2], prey: u8, talisman: u16) -> [i64; 2] {
    parts.map(|part| crate::spell::magnitude_owner::boost_creature_damage(part, prey, talisman))
}

fn elite_attack_components(parts: [i64; 2], elite: bool) -> [i64; 2] {
    if elite {
        parts.map(elite_bounty::outgoing_component)
    } else {
        parts
    }
}

// Creature health is consumed in component order on a lethal hit.
fn reported_primary(primary: i64, committed: u32) -> u32 {
    u32::try_from(primary.clamp(0, i64::from(committed))).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::charm_combat::tests::assigned_auto_attack_outcomes;
    use super::{AutoAttackTarget, EquippedOffence, charm_combat};
    use super::{melee_swing_formula, swing_lands};

    #[test]
    fn cleave_extension_hit_triggers_no_charms() {
        let target = AutoAttackTarget::classify(true, false);
        let triggered: Vec<_> = ["low_blow", "savage_blow", "wound"]
            .into_iter()
            .filter(|name| {
                let (damage, hit) = assigned_auto_attack_outcomes(target, name);
                !damage.is_empty() || !hit.is_empty()
            })
            .collect();
        assert!(triggered.is_empty(), "Cleave triggered {triggered:?}");
    }

    #[test]
    fn cleave_primary_hit_keeps_charms_and_leech() {
        let primary = AutoAttackTarget::classify(false, false);
        for name in ["low_blow", "savage_blow"] {
            let (outcomes, _) = assigned_auto_attack_outcomes(primary, name);
            let mut offence = EquippedOffence::default();
            charm_combat::bonuses(&mut offence, &outcomes);
            assert!(
                offence.critical_chance > 0 || offence.critical_damage > 0,
                "{name}"
            );
        }
        let equipment = EquippedOffence::from_sums(0, 0, 1600, 800);
        for (name, life) in [("vampiric_embrace", true), ("voids_call", false)] {
            let (_, outcomes) = assigned_auto_attack_outcomes(primary, name);
            let mut offence = equipment.clone();
            charm_combat::committed_hit_bonuses(&mut offence, &outcomes, false);
            if life {
                assert!(offence.life_leech > equipment.life_leech);
                assert_eq!(offence.mana_leech, equipment.mana_leech);
            } else {
                assert_eq!(offence.life_leech, equipment.life_leech);
                assert!(offence.mana_leech > equipment.mana_leech);
            }
        }
    }

    #[test]
    fn global_parity_wiki_200_damage_with_zaoan_helmet_protection_amulet_and_armor_9()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::ReferenceRationalPercent;
        use oteryn_gameplay_combat_rules::resolution::player_armor_mitigated;

        let constants = super::AttackConstants::checked_in().ok_or("attack constants")?;
        let helmet = ReferenceRationalPercent::new(5, 1)?;
        let amulet = ReferenceRationalPercent::new(6, 1)?;
        let equipped_total = ReferenceRationalPercent::new(11, 1)?;
        let helmet_only = super::player_melee_after_defence(200, [helmet], Some);
        assert_eq!(helmet_only, Some(190));
        for (draw, expected) in (0..4).zip([174, 173, 172, 171]) {
            let armor = |protected| {
                assert_eq!(protected, 178);
                let protected = u32::try_from(protected).ok()?;
                Some(i64::from(player_armor_mitigated(
                    constants, protected, 9, draw,
                )))
            };
            assert_eq!(
                super::player_melee_after_defence(200, [helmet, amulet], armor),
                Some(expected)
            );
            // The current equipment snapshot supplies one summed physical protection.
            assert_eq!(
                super::player_melee_after_defence(200, Some(equipped_total), armor),
                Some(expected)
            );
        }
        Ok(())
    }

    #[test]
    fn t174_converted_melee_wheel_preserves_both_mitigated_components()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_gameplay_progression::{
            wheel::{WHEEL_SLOTS, WheelAllocation, WheelSlots},
            wheel_effects::derive_runtime_effects,
            wheel_gem_data::WheelGemData,
        };
        let data = WheelGemData::embedded()?;
        let mut points = [0; WHEEL_SLOTS];
        let mut remaining = 250u16;
        for (index, slot) in data.wheel()["topology"]
            .as_array()
            .ok_or("topology")?
            .iter()
            .enumerate()
        {
            if slot["domain"] == "green" {
                let capacity = u16::try_from(slot["capacity"].as_u64().ok_or("capacity")?)?;
                points[index] = capacity.min(remaining);
                remaining -= points[index];
            }
        }
        assert_eq!(remaining, 0);
        let allocation = WheelAllocation {
            wheel_ruleset_revision: Some(data.revision().to_owned()),
            wheel_revision: 1,
            slots: WheelSlots::new(points).map_err(|_| "wheel slots")?,
            current: true,
        };
        let effects = derive_runtime_effects(data.wheel(), &allocation, "knight", 1000, true, true)
            .ok_or("effects")?;
        assert_eq!(effects.flat_damage_bonus(), Some(4));
        let parts = super::finish_melee_components([50, 50], Some, None, |primary, secondary| {
            effects.finish_damage_pair(primary, secondary, 1000, 1000, false)
        });
        assert_eq!(parts, Some([54, 54]));
        assert_eq!(parts.map(|parts| parts[0] + parts[1]), Some(108));
        Ok(())
    }

    #[test]
    fn t174_converted_melee_native_health_and_cruelty_precede_wheel() {
        let parts = super::finish_melee_components(
            [50, 50],
            |primary| {
                assert_eq!(primary, 50);
                Some(primary + 10)
            },
            Some(50),
            |primary, secondary| {
                assert_eq!((primary, secondary), (30, 25));
                Some((primary + 4, secondary + 4))
            },
        );
        assert_eq!(parts, Some([34, 29]));
        let mut wheel_called = false;
        assert_eq!(
            super::finish_melee_components([50, 50], Some, Some(100), |_, _| {
                wheel_called = true;
                None
            }),
            None
        );
        assert!(!wheel_called, "fully drained health must not reach Wheel");
    }

    #[test]
    fn t174_converted_melee_analyser_uses_final_scaled_components() {
        let boosted = super::boost_attack_components([50, 50], 20, 2500);
        assert_eq!(boosted, [75, 75]);
        assert_eq!(super::boost_attack_components([50, 50], 25, 0), [63, 63]);
        assert_eq!(super::reported_primary(boosted[0], 150), 75);
        // Lethal clipping uses all of the available primary before spending secondary.
        assert_eq!(super::reported_primary(boosted[0], 120), 75);
        assert_eq!(super::reported_primary(boosted[0], 0), 0);
    }

    #[test]
    fn crystal_equipment_zero_talisman_contribution_preserves_prey_rounding() {
        assert_eq!(
            super::boost_attack_components([1, 1], 25, 300),
            super::boost_attack_components([1, 1], 25, 0),
        );
    }

    #[test]
    fn t174_elite_bounty_converted_melee_scales_each_component() -> Result<(), &'static str> {
        use crate::content::ProjectV2RangedElement as E;
        use crate::durability::task_board::BountyTalismanSnapshot;
        use oteryn_gameplay_quests::quest::task_board::full::{
            BountyStatus, BountyTask, TaskBoardData,
        };
        let mut board = TaskBoardData::default();
        board.bounty.state = BountyStatus::Active;
        board.bounty.active = Some(BountyTask {
            content_generation: None,
            rarity_bonus_raised_grade: None,
            elite: true,
            dust: 0,
            race: "oteryn:creature.rat".into(),
            required: 25,
            current: 0,
            experience: 1850,
            points: 25,
            grade: 0,
            difficulty: 0,
            slot: 0,
        });
        let talisman = BountyTalismanSnapshot::from_board(&board, &Default::default(), true);
        let offence = oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
            elemental_conversion: Some((E::Fire, 50)),
            ..Default::default()
        };
        let (physical, elemental, element) = offence
            .convert_physical(100, 0, E::Physical)
            .ok_or("conversion")?;
        let boosted = super::boost_attack_components([physical, elemental], 20, 2500);
        let parts = super::elite_attack_components(boosted, talisman.elite("oteryn:creature.rat"));
        // 50 -> 60 after Prey -> 75 after Talisman -> 56 per component.
        assert_eq!(parts, [56, 56]);
        let landed = u32::try_from(parts[0] + parts[1]).map_err(|_| "landed")?;
        let reported_physical = super::reported_primary(parts[0], landed);
        let reported_elemental = landed - reported_physical;
        assert_eq!(
            (reported_physical, reported_elemental, landed),
            (56, 56, 112)
        );
        assert_eq!(
            super::ranged::analyser_element(element),
            oteryn_protocol_oteryn::damage_element::DamageElement::Fire
        );
        assert_eq!(
            super::elite_attack_components(boosted, talisman.elite("oteryn:creature.cave_rat")),
            [75, 75]
        );
        Ok(())
    }

    #[test]
    fn crystal_equipment_pvp_swing_halves_loaded_battleaxe_components_individually()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::ProjectV2RangedElement;
        use crate::content::native_gameplay::{
            NativeGameplayInput, compile_native_gameplay, decode,
        };
        use oteryn_gameplay_combat_rules::resolution::swing_weapon;

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let state =
            decode(&compile_native_gameplay(room.compiled(), &input)?.server_artifact)?.state;
        let weapon = swing_weapon(&state, |slot| {
            (slot == 5).then_some(("oteryn:item.tibia.i49523", "definition-r1"))
        })
        .ok_or("Inferniarch Battleaxe")?;
        let (physical, elemental, element) = weapon.split_damage(107).ok_or("weapon components")?;
        assert_eq!(element, ProjectV2RangedElement::Fire);
        assert_eq!(
            super::pvp_swing_components((physical, elemental, element), false, 100),
            Some((physical / 2, elemental / 2, element)),
        );
        Ok(())
    }

    #[test]
    fn crystal_equipment_amber_slayer_uses_intrinsic_attack_for_swing()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::combat_attack::AttackConstants;
        use crate::content::native_gameplay::{
            NativeGameplayInput, compile_native_gameplay, decode,
        };
        use oteryn_gameplay_combat_rules::resolution::swing_weapon;

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let artifact = compile_native_gameplay(room.compiled(), &input)?;
        let state = decode(&artifact.server_artifact)?.state;
        let weapon = swing_weapon(&state, |slot| {
            (slot == 5).then_some(("oteryn:item.tibia.i47368", "definition-r1"))
        })
        .ok_or("Amber slayer")?;
        let constants = AttackConstants::checked_in().ok_or("attack constants")?;
        let (_, attack, _) = melee_swing_formula(constants, crate::spell::Vocation::Knight, weapon);
        assert_eq!(attack, 50);
        assert_eq!(
            weapon.split_damage(100),
            Some((0, 100, crate::content::ProjectV2RangedElement::Death))
        );
        Ok(())
    }

    #[test]
    fn crystal_equipment_pure_elemental_swing_formula_can_roll_zero()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::combat_attack::AttackConstants;
        use crate::content::native_gameplay::{
            NativeGameplayInput, compile_native_gameplay, decode,
        };
        use crate::spell::formula::FormulaInputs;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let state =
            decode(&compile_native_gameplay(room.compiled(), &input)?.server_artifact)?.state;
        let constants = AttackConstants::checked_in().ok_or("attack constants")?;
        for id in [47368, 47369, 47370, 47374, 47375, 47376] {
            let key = format!("oteryn:item.tibia.i{id}");
            let weapon = oteryn_gameplay_combat_rules::resolution::swing_weapon(&state, |slot| {
                (slot == 5).then_some((key.as_str(), "definition-r1"))
            })
            .ok_or("pure elemental weapon")?;
            let (formula, attack_value, _) =
                melee_swing_formula(constants, crate::spell::Vocation::Knight, weapon);
            let (minimum, maximum) = formula.bounds(&FormulaInputs {
                level: 330,
                magic_level: 0,
                base_power: None,
                attack_skill: 100,
                attack_value,
                attack_factor: 1.0,
                shielding_skill: 0,
                shield_defense: None,
            })?;
            assert_eq!(minimum, 0, "{id}");
            assert!(maximum > 0, "{id}");
        }
        Ok(())
    }

    #[test]
    fn autoatk_monk_and_knight_select_their_own_formula() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::combat_attack::AttackConstants;
        use crate::gameplay_transport::attack::SwingWeapon;
        use crate::spell::Vocation;
        use crate::spell::formula::FormulaInputs;

        let constants = AttackConstants::checked_in().ok_or("checked-in constants parse")?;
        for (vocation, expected, unarmed, revision) in [
            (
                Vocation::Monk,
                (293, 872),
                (129, 218),
                "formula:player-monk",
            ),
            (
                Vocation::ExaltedMonk,
                (293, 872),
                (129, 218),
                "formula:player-monk",
            ),
            (
                Vocation::Knight,
                (196, 486),
                (114, 159),
                "formula:player-melee",
            ),
            (
                Vocation::EliteKnight,
                (196, 486),
                (114, 159),
                "formula:player-melee",
            ),
        ] {
            let (formula, attack_value, actual_revision) = melee_swing_formula(
                constants,
                vocation,
                SwingWeapon::Melee {
                    attack: 44,
                    elemental: None,
                    skill: oteryn_gameplay_combat_rules::resolution::MeleeSkill::Fist,
                },
            );
            let inputs = FormulaInputs {
                level: 500,
                magic_level: 0,
                base_power: None,
                attack_skill: 100,
                attack_value,
                attack_factor: 1.0,
                shielding_skill: 0,
                shield_defense: None,
            };
            assert_eq!(formula.bounds(&inputs), Ok(expected), "{vocation:?}");
            assert_eq!(actual_revision, revision);
            let (formula, attack_value, actual_revision) =
                melee_swing_formula(constants, vocation, SwingWeapon::Fists);
            assert_eq!(
                formula.bounds(&FormulaInputs {
                    attack_value,
                    ..inputs
                }),
                Ok(unarmed)
            );
            assert_eq!(
                actual_revision,
                if revision == "formula:player-monk" {
                    revision
                } else {
                    "formula:player-fist"
                }
            );
        }
        Ok(())
    }

    #[test]
    fn a_zero_swing_meets_the_targets_defence() {
        assert!(
            swing_lands(0),
            "a 0 swing at a creature or a player is blocked"
        );
        assert!(swing_lands(5));
        assert!(!swing_lands(-1));
    }
}
