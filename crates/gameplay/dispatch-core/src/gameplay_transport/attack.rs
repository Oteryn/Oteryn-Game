//! Core part of `gameplay_transport::attack`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod activity_transfer;
pub mod attack_chase_search;
pub mod charm_combat;
pub mod creature_blow;
pub mod drain;
pub mod entries;
pub mod equipped_offence;
pub mod house_transfer;
pub mod momentum;
pub mod player_block;
pub mod ranged;
pub mod shared_experience;
pub mod transcendence;

use crate::combat_attack::AttackConstants;
use crate::combat_attack::AttackState;
use crate::combat_attack::BlockBudget;
use crate::combat_attack::CREATURE_COST;
use crate::combat_attack::ChaseDecision;
use crate::combat_attack::ChaseSearchBudget;
use crate::combat_attack::ChaseState;
use crate::combat_attack::FightMode;
use crate::combat_attack::TargetFacts;
use crate::combat_attack::TargetRefusal;
use crate::combat_attack::chase_search_order;
use crate::content::LogicalCell;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquippedItem;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::CommandId;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::encode_state_delta;
use crate::movement::CardinalStep;
use crate::movement::interest::VisibilityPosition;
use crate::movement::interest::VisibilitySettings;
pub use activity_transfer::PreparedActivityAttackStates;
pub use equipped_offence::HitModifiers;
pub use oteryn_gameplay_combat_rules::charm_hook::run_charm_hook;
pub use oteryn_gameplay_combat_rules::dispatch_target::in_protection_zone as in_protection_zone_rule;
pub use oteryn_gameplay_combat_rules::resolution::SwingWeapon;
pub use oteryn_gameplay_combat_rules::resolution::WEAPON_REFRESH_MICROS;
use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity;
pub use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivityObservation;
use oteryn_protocol_oteryn::attack::ActorCombatState;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::attack::ChaseMode;
use oteryn_protocol_oteryn::attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1;
use oteryn_protocol_oteryn::attack::FightModes;
use oteryn_protocol_oteryn::attack::STATE_DOMAIN_ACTOR_COMBAT_STATE;
use oteryn_protocol_oteryn::attack::encode_actor_combat_state;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::DecisionOccurrenceId;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use oteryn_simulation_determinism::SemanticTimeMicros;
pub use player_block::PvpBlock;
use std::sync::Arc;
use std::sync::Weak;
use tokio::time::Duration;
use tokio::time::Instant;

/// `ATTACK0-RL-01` and `ATTACK0-RL-02`: intents per [`ATTACK_INTENT_WINDOW`].
pub const MAX_INTENTS_PER_WINDOW: usize = 25;

pub const ATTACK_INTENT_WINDOW: Duration = Duration::from_secs(1);

/// The sliding window of one intent limit: the instants of the last intents. `Copy` so it
/// travels with the session continuity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntentWindow(pub [Option<Instant>; MAX_INTENTS_PER_WINDOW]);

impl IntentWindow {
    pub const EMPTY: Self = Self([None; MAX_INTENTS_PER_WINDOW]);

    /// Whether one more intent fits the window ending at `now`; if so it is recorded.
    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < ATTACK_INTENT_WINDOW)
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

/// What one GameSession keeps of domain 10 across connections: the revision (monotonic per
/// GameSession), the last state sent and the two intent windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatContinuity {
    pub revision: u64,
    pub sent: Option<ActorCombatState>,
    pub target_intents: IntentWindow,
    pub mode_intents: IntentWindow,
    pub expert_revision: u64,
    pub expert_sent: Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes>,
    /// When the stored facts behind the sent expert modes are read again without a change here.
    expert_recheck: Option<Instant>,
}

/// How long the shown modes may miss a new black skull, which only restricts Red Fist.
pub const BLACK_SKULL_RECHECK: Duration = Duration::from_secs(5);

/// How long the shown modes may miss a new World PvP type.
pub const WORLD_TYPE_RECHECK: Duration = Duration::from_secs(60);

impl CombatContinuity {
    pub const FRESH: Self = Self {
        revision: 0,
        sent: None,
        target_intents: IntentWindow::EMPTY,
        mode_intents: IntentWindow::EMPTY,
        expert_revision: 0,
        expert_sent: None,
        expert_recheck: None,
    };

    /// Whether the expert modes need a new read of the World PvP type and the skull. `held` is
    /// the tuple this process keeps: a change of it that was not sent has not been checked yet.
    pub fn expert_read_due(
        &self,
        held: Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes>,
        now: Instant,
    ) -> bool {
        held.is_none()
            || held != self.expert_sent
            || self.expert_recheck.is_none_or(|due| now >= due)
    }

    /// `modes` were checked against the stored facts at `now`.
    pub fn expert_read(
        &mut self,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        now: Instant,
    ) {
        use oteryn_protocol_oteryn::pvp_expert::ExpertMode;
        self.expert_recheck = Some(
            now + if modes.expert == ExpertMode::RedFist {
                BLACK_SKULL_RECHECK
            } else {
                WORLD_TYPE_RECHECK
            },
        );
    }

    /// The domain 10 snapshot above every revision this session has seen; recorded only by
    /// [`Self::snapshot_sent`] once transmitted.
    pub fn snapshot(&self, state: &ActorCombatState) -> Option<(u64, Vec<u8>)> {
        let revision = self.revision.checked_add(1)?;
        Some((revision, encode_actor_combat_state(state).ok()?))
    }

    pub fn snapshot_sent(&mut self, revision: u64, state: ActorCombatState) {
        self.revision = revision;
        self.sent = Some(state);
    }

    /// The domain 10 delta frame to `state` at the sequence after `sequence` when it differs
    /// from the last state sent; `Some(None)` when unchanged, `None` on a fault. The revision
    /// advances before the write, so a revision that may have reached the client is never
    /// reused.
    pub fn delta(
        &mut self,
        generation: u64,
        sequence: u64,
        state: ActorCombatState,
    ) -> Option<Option<(u64, Vec<u8>)>> {
        if self.sent == Some(state) {
            return Some(None);
        }
        let from = self.revision;
        let to = from.checked_add(1)?;
        let delta_sequence = sequence.checked_add(1)?;
        let payload = encode_actor_combat_state(&state).ok()?;
        let frame = encode_state_delta(
            generation,
            delta_sequence,
            STATE_DOMAIN_ACTOR_COMBAT_STATE,
            from,
            to,
            DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
            &payload,
        )
        .ok()?;
        self.revision = to;
        self.sent = Some(state);
        Some(Some((delta_sequence, frame)))
    }
}

/// The swing weapon read from the equipment owner under `content_digest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponFacts {
    pub weapon: SwingWeapon,
    pub item_key: Option<String>,
    pub ranged: Option<Arc<ranged::RangedLoadout>>,
    pub content_digest: [u8; 32],
}

/// Where a held swing weapon comes from. It holds until this equipment moves, at any age.
#[derive(Debug, Clone, Copy)]
pub struct WeaponSource {
    pub gear: super::owner_copy::GearMark,
    /// The state of the owner copies it was taken from; absent for a read that no copy keeps.
    pub inputs: Option<super::owner_copy::Note>,
    pub read_at: SemanticTimeMicros,
}

impl WeaponFacts {
    // Levelling can unlock an earlier quiver entry even when the selected arrow remains legal.
    pub fn matches_level(&self, level: Option<u32>) -> bool {
        self.ranged
            .as_ref()
            .and_then(|ranged| ranged.ammunition_selection_level)
            .is_none_or(|selected| Some(selected) == level)
    }
}

/// The attack state of one player actor in one session.
#[derive(Debug, Clone)]
pub struct ActorAttack {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub state: AttackState<ExactActorRef, CommandRef>,
    pub modes: FightModes,
    pub expert_mode: oteryn_protocol_oteryn::pvp_expert::ExpertMode,
    /// The wire reference of the held target, as the client named it.
    pub target_ref: Option<EntityRef>,
    /// When the held target was set; a `pacified` applied since then clears it.
    pub target_set_at: SemanticTimeMicros,
    /// The swing ordinal of the next swing of the held target's lineage.
    pub next_ordinal: u16,
    target_selection_revision: u64,
    finished_primary: Option<(ExactActorRef, CommandRef)>,
    /// CHASE-1: the chase route towards the held target (runtime-only).
    pub chase: ChaseState,
    /// The last swing weapon read; a swing waits while it is missing.
    pub weapon: Option<WeaponFacts>,
    /// Bumped by every equipment move, so a read that raced one is not stored.
    pub weapon_epoch: u64,
    /// Absent only while no read has stored a swing weapon.
    pub weapon_source: Option<WeaponSource>,
    pub shared_experience_activity: Option<SharedExperienceActivity>,
    /// SHIELD-DEFENCE-1: the player's block budget, created at the first creature hit.
    pub defence_blocks: Option<BlockBudget>,
    momentum_tick_us: Option<u64>,
    last_offensive_action: Option<SemanticTimeMicros>,
    pub transcendence_tick_us: Option<u64>,
    imbuement_fight: Option<Arc<super::imbuement_clock::LiveImbuements>>,
    /// When a pass last took this entry's due swing; `None` for a target no pass has seen.
    pub visited_us: Option<u64>,
}

impl ActorAttack {
    pub fn forget_weapon(&mut self) {
        self.weapon = None;
        self.weapon_source = None;
        self.weapon_epoch = self.weapon_epoch.wrapping_add(1);
    }

    /// Forgets a swing weapon whose worn equipment or quiver moved: no swing uses it again.
    pub fn settle_weapon(&mut self, copies: &super::owner_copy::OwnerCopies) {
        if self.weapon_source.is_some_and(|source| {
            copies.gear_state(self.session, source.gear) == super::owner_copy::GearState::Moved
        }) {
            self.forget_weapon();
        }
    }

    pub fn settle_held_target(
        &mut self,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        now: SemanticTimeMicros,
    ) {
        if let Some(target) = self.state.target() {
            match target_facts(runtime, room, self.actor, self.session, target, now) {
                Ok(facts) if !facts.attackable_kind => {
                    self.clear_target_for(AttackTargetReason::NotAttackable);
                }
                Err(reason) if reason != AttackTargetReason::ObservationUnavailable => {
                    self.clear_target_for(reason);
                }
                _ => {}
            }
        }
    }

    pub fn clear_target_for(&mut self, reason: AttackTargetReason) {
        if let (Some((_, lineage)), Some(target)) =
            (self.state.held_target_lineage(), self.target_ref)
        {
            log_target_reason("clear", lineage.command_id().get(), target, reason);
        }
        self.clear_target();
    }

    pub fn record_fight(&mut self, at: SemanticTimeMicros, constants: &AttackConstants) {
        self.state.record_hit(at, constants.in_fight_micros());
        if let Some(live) = &self.imbuement_fight {
            live.transition(
                at.get(),
                super::imbuement_clock::FightSource::Pve,
                self.state
                    .in_fight_until()
                    .map_or(0, SemanticTimeMicros::get),
            );
        }
    }

    pub fn record_offensive_action(&mut self, now: SemanticTimeMicros) {
        self.last_offensive_action = self.last_offensive_action.max(Some(now));
    }

    pub fn clear_target(&mut self) {
        self.finished_primary = None;
        self.state.clear_target();
        self.target_ref = None;
        self.chase.reset();
    }
    pub fn finish_primary(&mut self) {
        let finished = self.state.held_target_lineage();
        self.clear_target();
        self.finished_primary = finished;
    }

    /// Gives back the swing of a shot whose payment was refused. A target chosen while the
    /// payment ran stays, and a hit taken meanwhile keeps its in-fight deadline.
    pub fn return_unpaid_swing(
        &mut self,
        (before, before_ordinal): (&AttackState<ExactActorRef, CommandRef>, u16),
        (taken, taken_ordinal): (&AttackState<ExactActorRef, CommandRef>, u16),
        interval_micros: u64,
    ) {
        if self.next_ordinal != taken_ordinal
            || self.state.held_target_lineage() != taken.held_target_lineage()
            || self.state.next_due(interval_micros) != taken.next_due(interval_micros)
        {
            return;
        }
        let in_fight_until = self.state.in_fight_until();
        self.state = before.clone();
        if let Some(until) = in_fight_until {
            self.state.record_hit(until, 0);
        }
        self.next_ordinal = before_ordinal;
    }
}

/// CHASE-1: how soon a step that found its actor's clock held by another connection's step in
/// flight asks again.
const STEP_IN_FLIGHT_RETRY: Duration = Duration::from_millis(50);

/// CHASE-1 (RANGED-0 §8): a player actor's pacing clock.
#[derive(Debug)]
pub enum StepClock {
    /// A claimed step is in flight. It holds the clock until its claimer records the step's
    /// end, or the claimer's connection is gone (its holder no longer upgrades), never by time.
    InFlight(Weak<()>),
    /// The next step is due at this instant.
    Due(Instant),
}

/// The Channel owner's attack entries. Locked after `runtime` and `spell_states`, never before.
#[derive(Debug, Default)]
pub struct ChannelAttackStates {
    pub entries: entries::AttackEntries,
    /// Drawn player impacts waiting for the spell lane to publish the exact swing.
    pub pending_pvp: std::collections::VecDeque<drain::PvpSwing>,
    /// At most one source-qualified Bless selection per pending player death.
    death_charms: Vec<charm_combat::DeathCharmSnapshot>,
    /// The block budget of each live creature a player has hit (ATTACK-0 §5), created at its
    /// first hit.
    pub blocks: Vec<(ExactActorRef, BlockBudget)>,
    /// The Channel's unsettled creature kills (ARCH-KILL-REWARD-LOGOUT-1 §1.3).
    pub kills: super::kill_reward::KillSettlementQueue,
    /// CHASE-1: the Channel's player chase searches in the current owner window
    /// (`RANGED0-RL-03`).
    chase_searches: ChaseSearchBudget,
    pub path_budget: crate::movement::path_budget::ChannelPathBudget,
    /// CHASE-1 (RANGED-0 §8): each player actor's pacing clock, owned by the actor rather than
    /// its connection, so a client step and a chase step share one clock and a replaced or
    /// resumed connection keeps it. Only held clocks are kept.
    step_clocks: Vec<(ExactActorRef, StepClock)>,
    /// The paid shot each player actor has in flight. The attempt owns the claim, so it ends
    /// with the attempt on every exit: installed, released, resolved after a park, or dropped.
    shots_in_flight: Vec<(ExactActorRef, Weak<()>)>,
    /// Swings that found the write connection busy, for the scope's owner.
    pub starved: Arc<drain::StarvedSwings>,
    /// Due swings that the passes left without a hit or a miss, to name the step that holds them.
    pub skips: Arc<drain::SwingSkips>,
}

impl ChannelAttackStates {
    /// Whether a shot of `actor` waits for its payment or for the lane to resolve it.
    pub fn shot_in_flight(&self, actor: ExactActorRef) -> bool {
        self.shots_in_flight
            .iter()
            .any(|(shooter, claim)| *shooter == actor && claim.strong_count() > 0)
    }

    /// Claims the one shot `actor` may have in flight, or `None` while an earlier one is.
    pub fn claim_shot(&mut self, actor: ExactActorRef) -> Option<Arc<()>> {
        self.shots_in_flight
            .retain(|(_, claim)| claim.strong_count() > 0);
        if self.shot_in_flight(actor) {
            return None;
        }
        let claim = Arc::new(());
        self.shots_in_flight.push((actor, Arc::downgrade(&claim)));
        Some(claim)
    }

    pub fn holds_swing(
        &self,
        (runtime, states): (&ChannelRuntimeV1, &super::actor_spell::ChannelSpellStates),
        actor: ExactActorRef,
        session: GameSessionId,
        target: ExactActorRef,
        lineage: CommandRef,
        secondary: bool,
    ) -> bool {
        self.index(actor, session).is_some_and(|index| {
            let entry = &self.entries[index];
            let swing = Some((target, lineage));
            (entry.state.held_target_lineage() == swing
                || (secondary && entry.finished_primary == swing))
                && !pacified_applied_since(runtime, states, actor, session, entry.target_set_at)
        })
    }

    pub fn target_selection_revision(&self, actor: ExactActorRef, session: GameSessionId) -> u64 {
        self.index(actor, session)
            .map_or(0, |index| self.entries[index].target_selection_revision)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pending_pvp_count(&self) -> usize {
        self.pending_pvp.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_creature_blocks(&self, actor: ExactActorRef) -> Option<u8> {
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
pub fn pacified_slot(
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
pub fn pacified_applied_since(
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttackTargetReason {
    Dead,
    OutOfVisibilityRange,
    OtherFloor,
    ProtectionZone,
    IdentityChanged,
    UnknownCreature,
    Invisible,
    NotAttackable,
    ReentryProtected,
    ObservationUnavailable,
}

impl AttackTargetReason {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Dead => "dead",
            Self::OutOfVisibilityRange => "out_of_visibility_range",
            Self::OtherFloor => "other_floor",
            Self::ProtectionZone => "protection_zone",
            Self::IdentityChanged => "identity_or_generation_changed",
            Self::UnknownCreature => "unknown_creature",
            Self::Invisible => "invisible",
            Self::NotAttackable => "not_attackable",
            Self::ReentryProtected => "reentry_protected",
            Self::ObservationUnavailable => "observation_unavailable",
        }
    }

    pub const fn disposition(self) -> AttackIntentDisposition {
        match self {
            Self::ProtectionZone => AttackIntentDisposition::ProtectionZone,
            Self::NotAttackable => AttackIntentDisposition::TargetNotACreature,
            Self::ReentryProtected => AttackIntentDisposition::ReentryProtected,
            Self::ObservationUnavailable => AttackIntentDisposition::Rejected,
            _ => AttackIntentDisposition::TargetNotVisible,
        }
    }
}

pub fn log_target_reason(
    action: &str,
    command_id: u64,
    target: EntityRef,
    reason: AttackTargetReason,
) {
    super::operator_event(&format!(
        "event=attack_target_resolution action={action} command_id={command_id} target_identity={:032x} target_generation={} reason={}",
        u128::from_be_bytes(target.identity),
        target.generation,
        reason.key(),
    ));
}

/// Why an `ATTACK_TARGET` intent was refused before any owner state changed.
pub fn refusal_reason(refusal: TargetRefusal) -> AttackTargetReason {
    match refusal {
        TargetRefusal::NotVisible => AttackTargetReason::OutOfVisibilityRange,
        TargetRefusal::Dead => AttackTargetReason::Dead,
        TargetRefusal::NotAttackableKind => AttackTargetReason::NotAttackable,
        TargetRefusal::TargetInProtectionZone | TargetRefusal::AttackerInProtectionZone => {
            AttackTargetReason::ProtectionZone
        }
        TargetRefusal::ReentryProtected | TargetRefusal::TargetReentryProtected => {
            AttackTargetReason::ReentryProtected
        }
    }
}

pub fn in_protection_zone(
    room: &QualifiedNativeEntryRoom,
    position: MovementLocalPosition,
) -> Option<bool> {
    in_protection_zone_rule(
        room,
        LogicalCell {
            x: position.x,
            y: position.y,
            z: i32::from(position.floor),
        },
    )
}

/// Whether an attacker at `from` sees `to` under the reference view. A source world's native
/// floor sees as the Tibia floor of its negation (`VisibilityPosition`).
pub fn sees(from: MovementLocalPosition, to: MovementLocalPosition) -> bool {
    match (
        VisibilityPosition::new(from.x, from.y, from.floor),
        VisibilityPosition::new(to.x, to.y, to.floor),
    ) {
        (Ok(observer), Ok(seen)) => VisibilitySettings::REFERENCE.can_see(observer, seen),
        _ => false,
    }
}

/// Current §3/§4 target facts under the runtime owner. An unreadable observation
/// defers a held attack. Only current evidence can establish loss of the target.
pub fn target_facts(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    attacker: ExactActorRef,
    session: GameSessionId,
    target: ExactActorRef,
    now: SemanticTimeMicros,
) -> Result<TargetFacts, AttackTargetReason> {
    use AttackTargetReason as Reason;
    use oteryn_gameplay_domain::domain::carrier_values::CarrierError;

    let attacker_snapshot = runtime
        .read_actor_position(attacker)
        .map_err(|_| Reason::ObservationUnavailable)?;
    let from = attacker_snapshot.position();
    let attacker_in_protection_zone =
        in_protection_zone(room, from).ok_or(Reason::ObservationUnavailable)?;
    let attacker_reentry_protected = runtime
        .current_player_reentry_protection(attacker, session, now.get())
        .map_err(|_| Reason::ObservationUnavailable)?;

    let creature = runtime.contains_live_creature(target);
    if !creature && runtime.knows_death_of(target) {
        return Err(Reason::Dead);
    }
    let snapshot = runtime
        .read_actor_position(target)
        .map_err(|error| match error {
            CarrierError::StaleActorGeneration | CarrierError::WrongScope => {
                Reason::IdentityChanged
            }
            CarrierError::InvalidActorIdentity => Reason::UnknownCreature,
            _ => Reason::ObservationUnavailable,
        })?;
    if snapshot.context() != attacker_snapshot.context()
        || runtime.is_tibiadrome(attacker) != runtime.is_tibiadrome(target)
    {
        return Err(Reason::IdentityChanged);
    }
    let to = snapshot.position();
    if !sees(from, to) {
        return Err(if to.floor != from.floor {
            Reason::OtherFloor
        } else {
            Reason::OutOfVisibilityRange
        });
    }
    let attackable_kind = if creature {
        let companion = runtime
            .companion_snapshot(target)
            .map_err(|_| Reason::ObservationUnavailable)?;
        companion.state.master.is_none() && !companion.state.policy.is_familiar
    } else {
        if !runtime
            .visible_players_and_npcs()
            .players
            .iter()
            .any(|p| p.actor == target)
        {
            return Err(Reason::UnknownCreature);
        }
        target != attacker
    };
    Ok(TargetFacts {
        present_and_visible: true,
        attackable_kind,
        alive: true,
        same_floor: to.floor == from.floor,
        distance: from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)),
        attacker_in_protection_zone,
        target_in_protection_zone: in_protection_zone(room, to)
            .ok_or(Reason::ObservationUnavailable)?,
        attacker_reentry_protected: creature && attacker_reentry_protected,
        target_reentry_protected: false,
    })
}

impl ChannelAttackStates {
    pub fn index(&self, actor: ExactActorRef, session: GameSessionId) -> Option<usize> {
        self.entries.position(actor, session)
    }

    /// Drop the entries whose actor is no longer controlled by its session's slot, and the
    /// block budgets of creatures no longer live.
    pub fn prune(&mut self, runtime: &ChannelRuntimeV1) {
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
    /// read under another digest or level, or taken from equipment that moved or from a copy
    /// that was dropped. Only a weapon that no proof watches is also read again after
    /// [`WEAPON_REFRESH_MICROS`]. `None` when no read is due.
    pub fn weapon_read_due(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        digest: &[u8; 32],
        level: Option<u32>,
        now: SemanticTimeMicros,
        copies: &super::owner_copy::OwnerCopies,
    ) -> Option<u64> {
        use super::owner_copy::GearState;
        let index = self.index(actor, session)?;
        let entry = &mut self.entries[index];
        entry.state.target()?;
        entry.settle_weapon(copies);
        let read = entry
            .weapon
            .as_ref()
            .is_some_and(|facts| &facts.content_digest == digest && facts.matches_level(level));
        let fresh = read
            && entry.weapon_source.is_some_and(|source| {
                source.inputs.is_none_or(|note| copies.unmoved(note))
                    && (copies.gear_state(session, source.gear) == GearState::Watched
                        || now
                            .elapsed_since(source.read_at)
                            .is_ok_and(|age| age < WEAPON_REFRESH_MICROS))
            });
        (!fresh).then_some(entry.weapon_epoch)
    }

    /// Store a swing weapon read that began at `epoch`; dropped when a move came since. A read
    /// that fails stores nothing: the last weapon stays while its equipment has not moved.
    pub fn store_weapon(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        epoch: u64,
        facts: WeaponFacts,
        source: WeaponSource,
    ) {
        if let Some(index) = self.index(actor, session) {
            let entry = &mut self.entries[index];
            if entry.weapon_epoch == epoch {
                entry.weapon = Some(facts);
                entry.weapon_source = Some(source);
            }
        }
    }

    /// An equipment move of `actor`: its swing weapon must be read again.
    pub fn forget_weapon(&mut self, actor: ExactActorRef, session: GameSessionId) {
        if let Some(index) = self.index(actor, session) {
            self.entries[index].forget_weapon();
        }
    }

    /// The entry of a currently placed `actor` in `session`, created on first use.
    pub fn entry(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&mut ActorAttack> {
        runtime.player_control_facts(actor, session).ok()?;
        self.current_entry(runtime, actor, session)
    }

    fn current_entry(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&mut ActorAttack> {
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
                    target_selection_revision: 0,
                    finished_primary: None,
                    chase: ChaseState::default(),
                    weapon: None,
                    weapon_epoch: 0,
                    weapon_source: None,
                    shared_experience_activity: None,
                    defence_blocks: None,
                    momentum_tick_us: None,
                    last_offensive_action: None,
                    transcendence_tick_us: None,
                    imbuement_fight: None,
                    visited_us: None,
                });
                self.entries.len() - 1
            }
        };
        self.entries.get_mut(index)
    }

    /// Restore only the deadline; fresh admission carries no target or swing.
    pub fn restore_in_fight(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
        remaining_us: u64,
    ) -> bool {
        if runtime.player_control_facts(actor, session).is_err()
            && runtime.house_player_control_facts(actor, session).is_err()
        {
            return false;
        }
        let Some(entry) = self.current_entry(runtime, actor, session) else {
            return false;
        };
        entry.state.record_hit(now, remaining_us);
        true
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
            entry.target_selection_revision = entry.target_selection_revision.wrapping_add(1);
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
        let visible = runtime.visible_entities_naming(actor, target_ref.identity);
        let named = |actor: ExactActorRef, generation: u64| {
            actor.placement_identity() == target_ref.identity && generation == target_ref.generation
        };
        // The named entity comes from anywhere on the Channel.
        let in_view = |other: ExactActorRef| {
            matches!(
                (runtime.read_actor_position(actor), runtime.read_movement_actor_position(other)),
                (Ok(from), Ok(to)) if sees(from.position(), to.position())
            )
        };
        if visible
            .players
            .iter()
            .any(|p| p.actor == actor && named(p.actor, p.generation))
            || visible
                .npcs
                .iter()
                .any(|npc| named(npc.actor, npc.generation) && in_view(npc.actor))
        {
            return AttackIntentDisposition::TargetNotACreature;
        }
        let candidate = visible
            .creatures
            .iter()
            .chain(&visible.players)
            .find(|row| row.actor.placement_identity() == target_ref.identity);
        let refuse = |reason: AttackTargetReason| {
            log_target_reason("refuse", command_id, target_ref, reason);
            reason.disposition()
        };
        let Some(candidate) = candidate else {
            return refuse(
                if runtime.knows_creature_death(target_ref.identity, target_ref.generation) {
                    AttackTargetReason::Dead
                } else {
                    AttackTargetReason::UnknownCreature
                },
            );
        };
        if candidate.generation != target_ref.generation {
            return refuse(AttackTargetReason::IdentityChanged);
        }
        let creature = candidate.actor;
        let facts = match target_facts(runtime, room, actor, session, creature, now) {
            Ok(facts) => facts,
            Err(reason) => return refuse(reason),
        };
        let previous = entry.state.target();
        match entry
            .state
            .set_target(creature, CommandRef::new(session, command), &facts)
        {
            Ok(()) => {
                entry.target_selection_revision = entry.target_selection_revision.wrapping_add(1);
                entry.finished_primary = None;
                entry.target_ref = Some(target_ref);
                entry.target_set_at = now;
                entry.next_ordinal = 0;
                entry.visited_us = None;
                // RANGED0-RL-08: only a target change clears the route and the refused cells;
                // reselecting the held target keeps them for their TTL.
                if previous != Some(creature) {
                    entry.chase.reset();
                }
                AttackIntentDisposition::Ok
            }
            Err(refusal) => refuse(refusal_reason(refusal)),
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

    pub fn expert_modes(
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

    pub fn set_expert_modes(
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

    pub fn party_attack_state(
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
    pub fn settle_invisible_target(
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
            self.entries[index].clear_target_for(AttackTargetReason::Invisible);
        }
    }

    pub fn settle_held_target(
        &mut self,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        if let Some(index) = self.index(actor, session) {
            self.entries[index].settle_held_target(runtime, room, now);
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

    /// Publish the same hit boundary to the Gift of Life clock while the two
    /// combat owners still hold the current player.
    pub fn record_player_hit_taken(
        &mut self,
        runtime: &ChannelRuntimeV1,
        players: &mut super::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        self.record_hit_taken(runtime, actor, session, now);
        if let Some(until) = self.in_fight_until(actor, session, now)
            && let Some(player) = players.get_mut(runtime, actor, session)
        {
            player.record_wheel_gift_battle(now.get(), until.get());
        }
    }

    pub fn bind_imbuement_fight(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
        live: &Arc<super::imbuement_clock::LiveImbuements>,
    ) {
        let Some(entry) = self.entry(runtime, actor, session) else {
            return;
        };
        if entry
            .imbuement_fight
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, live))
        {
            return;
        }
        live.transition(
            now.get(),
            super::imbuement_clock::FightSource::Pve,
            entry
                .state
                .in_fight_until()
                .map_or(0, SemanticTimeMicros::get),
        );
        entry.imbuement_fight = Some(live.clone());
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

    pub fn record_committed_pve_spell_hit(
        &mut self,
        runtime: &ChannelRuntimeV1,
        batch: &crate::spell::combat_batch::OwnerCombatBatch,
        receipt: &crate::spell::combat_batch::CombatBatchReceipt,
        resisted_pve_hit: bool,
    ) {
        use crate::spell::combat_batch::OwnerCombatChange;

        if let Some(at) = batch.now_us
            && receipt.applied
            && (resisted_pve_hit
                || batch.effects.iter().any(|effect| {
                    matches!(
                        effect.change,
                        OwnerCombatChange::Damage { .. }
                            | OwnerCombatChange::DamageWithHealing { .. }
                    ) && receipt.effects.iter().any(|result| {
                        result.target == effect.target
                            && result.sub_ordinal == effect.sub_ordinal
                            && result.health.is_some()
                    }) && runtime
                        .companion_snapshot_including_dead(effect.target)
                        .is_ok_and(|target| {
                            target.state.master.is_none() && !target.state.policy.is_familiar
                        })
                }))
        {
            self.record_in_fight(runtime, batch.caster, batch.command.game_session_id(), at);
        }
    }

    /// Credit the live source of each accepted creature condition hit, including
    /// contact reduced to zero damage by resistance.
    pub fn record_committed_creature_periodic_hits(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        receipt: &crate::foundation::CreaturePeriodicReceipt,
        at: SemanticTimeMicros,
    ) {
        if !receipt.impacts.is_empty()
            && runtime
                .companion_snapshot_including_dead(receipt.actor)
                .is_ok_and(|target| {
                    target.state.master.is_none()
                        && !target.state.policy.is_familiar
                        && target.state.policy.flags.attackable
                })
        {
            for impact in &receipt.impacts {
                if let Some(source) = impact.source
                    && let Some((_, session, state)) =
                        states.actors.iter().find(|(actor, _, _)| *actor == source)
                    && state.vitals().health > 0
                    && !states.is_dead(source)
                    && runtime
                        .player_control_facts(source, *session)
                        .is_ok_and(|facts| facts.control_loss.is_none())
                    && let Some(tick) = receipt.ticks.get(impact.tick_index)
                    && runtime
                        .bound_attacker_lease(source, *session)
                        .is_ok_and(|lease| {
                            tick.provenance.lineage.as_ref().is_none_or(|lineage| {
                                lineage.source_session == *session.as_bytes()
                                    && lineage.source_lease_generation == lease.generation()
                                    && lineage.source_character == *lease.character_id().as_bytes()
                            })
                        })
                {
                    self.record_in_fight(runtime, source, *session, at);
                }
            }
        }
    }

    pub fn record_aggressive_spell(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) {
        self.record_in_fight(runtime, actor, session, now);
        if let Some(entry) = self.entry(runtime, actor, session) {
            entry.record_offensive_action(now);
        }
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
            entry.record_fight(now, constants);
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
/// CHASE-1: where the chase of `actor` towards `target` runs from and to, while it may run: the
/// target alive, visible and on the attacker's floor, and, like the swing (ATTACK-0 §4), neither
/// side in a protection zone and no re-entry protection on the attacker. It never walks the
/// player out of a protection zone, nor toward a creature that became a companion.
fn chase_ends(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    actor: ExactActorRef,
    session: GameSessionId,
    target: ExactActorRef,
    now: SemanticTimeMicros,
) -> Option<(MovementLocalPosition, MovementLocalPosition)> {
    let from = runtime.read_actor_position(actor).ok()?.position();
    let to = runtime.read_actor_position(target).ok()?.position();
    let facts = target_facts(runtime, room, actor, session, target, now).ok()?;
    let runs = facts.present_and_visible
        && facts.attackable_kind
        && facts.alive
        && facts.same_floor
        && !facts.attacker_reentry_protected
        && !facts.attacker_in_protection_zone
        && !facts.target_in_protection_zone;
    runs.then_some((from, to))
}

pub const fn actor_order(actor: ExactActorRef) -> (u32, u64) {
    (actor.actor_local_id(), actor.actor_local_generation())
}

#[allow(clippy::too_many_arguments)]
pub fn swing_draw(
    root: &GameplayDecisionRoot,
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    tag: &[u8],
    key: &str,
    minimum: i64,
    maximum: i64,
) -> Option<i64> {
    oteryn_gameplay_combat_rules::resolution::swing_draw(
        root,
        attacker.placement_identity(),
        (
            *lineage.game_session_id().as_bytes(),
            lineage.command_id().get(),
        ),
        ordinal,
        tag,
        key,
        minimum,
        maximum,
    )
}
