//! Source combat trait bridge into the existing native DEATH-2 player vitals owner.
//! Only ChannelSpellStates commits these receipts; attack consumers retain their own
//! bounded occurrence ordering ledger. A receipt is provenance, never current authority.
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
    RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerLethalReceipt {
    actor: ExactActorRef,
    session: GameSessionId,
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    occurrence: [u8; 16],
    revision: u64,
    position: MovementLocalPosition,
}
impl PlayerLethalReceipt {
    /// Metadata from the SAME committed native DEATH-2 hit. No alternate mint/queue.
    /// Caller is the sole ChannelSpellStates bridge; this receipt is never authority.
    pub fn from_native_commit(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        revision: u64,
        occurrence: [u8; 16],
        position: MovementLocalPosition,
    ) -> Self {
        let binding = runtime.binding();
        Self {
            actor,
            session,
            scope: binding.runtime_scope(),
            generation: binding.scope_generation(),
            occurrence,
            revision,
            position,
        }
    }
    pub const fn actor(self) -> ExactActorRef {
        self.actor
    }
    pub const fn session(self) -> GameSessionId {
        self.session
    }
    pub const fn world(self) -> WorldId {
        self.scope.world_id()
    }
    pub const fn channel(self) -> Option<ChannelId> {
        self.scope.channel_id()
    }
    pub const fn runtime_scope(self) -> RuntimeScopeRefV1 {
        self.scope
    }
    pub const fn generation(self) -> ScopeOwnershipGeneration {
        self.generation
    }
    pub const fn occurrence_bytes(self) -> [u8; 16] {
        self.occurrence
    }
    pub const fn revision(self) -> u64 {
        self.revision
    }
    pub const fn position(self) -> MovementLocalPosition {
        self.position
    }
    /// Independently current carrier facts; never reconstruct current authority from receipt.
    pub fn current(self, runtime: &ChannelRuntimeV1) -> bool {
        let binding = runtime.binding();
        binding.runtime_scope() == self.scope
            && binding.scope_generation() == self.generation
            && runtime
                .player_control_facts(self.actor, self.session)
                .is_ok_and(|facts| facts.control_loss.is_none())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerDamageReceipt {
    pub applied: u32,
    pub health_after: u32,
    pub vitals_revision: u64,
    pub death: Option<PlayerLethalReceipt>,
}
/// An MP-only owner commit; carries no HP mutation or player-death authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerManaDrainReceipt {
    pub applied: u32,
    pub mana_before: u32,
    pub mana_after: u32,
    pub vitals_revision: u64,
}
/// Native transient source heal, no mana/death/cooldown/condition mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerHealReceipt {
    pub applied: u32,
    pub health_before: u32,
    pub health_after: u32,
    pub max_health: u32,
    pub vitals_revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceAppearanceReceipt {
    pub actor: ExactActorRef,
    pub applied: bool,
}
pub struct SourceAppearanceTarget<'a> {
    pub actor: ExactActorRef,
    pub session: Option<GameSessionId>,
    pub facts: crate::foundation::ApplicationFacts<'a>,
    pub immunities: Vec<crate::foundation::ConditionType>,
}
/// Crystal creature.cpp:842-845 excludes life drain from baseline mitigation.
/// Mana drain has its own mana owner and agony has its own staged condition path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerHitKind {
    /// Existing source without a qualified element; grants no elemental resistance.
    Mitigated,
    /// Crystal src/game/game.cpp:8142: a real Undefined hit retains mitigation but
    /// bypasses mana shield. It is distinct from an absent/unqualified element.
    Undefined,
    Physical,
    Energy,
    Fire,
    Earth,
    Ice,
    Holy,
    Death,
    LifeDrain,
    ManaDrain,
}
impl PlayerHitKind {
    pub fn from_element(element: Option<&str>) -> Self {
        match element {
            Some("undefined") => Self::Undefined,
            Some("physical") => Self::Physical,
            Some("energy") => Self::Energy,
            Some("fire") => Self::Fire,
            Some("earth") => Self::Earth,
            Some("ice") => Self::Ice,
            Some("holy") => Self::Holy,
            Some("death") => Self::Death,
            Some("life_drain") => Self::LifeDrain,
            Some("mana_drain") => Self::ManaDrain,
            _ => Self::Mitigated,
        }
    }
    pub fn from_dot(element: oteryn_gameplay_domain::domain::condition::DotElement) -> Self {
        use oteryn_gameplay_domain::domain::condition::DotElement;
        match element {
            DotElement::Poison => Self::Earth,
            DotElement::Fire => Self::Fire,
            DotElement::Energy => Self::Energy,
            DotElement::Bleeding => Self::Physical,
            DotElement::Freezing => Self::Ice,
            DotElement::Dazzled => Self::Holy,
            DotElement::Cursed => Self::Death,
            DotElement::Drown => Self::Mitigated,
        }
    }
    pub const fn resistance_key(self) -> Option<&'static str> {
        match self {
            Self::Physical => Some("Physical Resistance"),
            Self::Energy => Some("Energy Resistance"),
            Self::Fire => Some("Fire Resistance"),
            Self::Earth => Some("Earth Resistance"),
            Self::Ice => Some("Ice Resistance"),
            Self::Holy => Some("Holy Resistance"),
            Self::Death => Some("Death Resistance"),
            Self::LifeDrain => Some("Life Drain Resistance"),
            Self::ManaDrain => Some("Mana Drain Resistance"),
            Self::Mitigated | Self::Undefined => None,
        }
    }
}

/// Existing source-owned secondary admission, carried into the single incoming commit.
pub struct SourceHitConditions<'a> {
    pub definitions: &'a [crate::foundation::ConditionDefinition],
    pub facts: &'a crate::foundation::ApplicationFacts<'a>,
    pub immunities: &'a [crate::foundation::ConditionType],
    pub fence: Option<&'a crate::foundation::ScopeRuntimeFence>,
    pub stamp: crate::foundation::RuntimeWorkStamp,
}

/// Native reflection metadata; keeps source-none and physical-only equipment rules intact.
pub struct SourceHitEquipment<'a> {
    /// Native bites reflect Parry first and retain the elite source damage response.
    pub native_bite: bool,
    pub magnitude: u32,
    pub element: Option<&'a str>,
    pub stream: &'a [u8],
}

pub trait PlayerLethalVitals {
    /// Read-only post-mitigation gate for components of one admitted source occurrence.
    #[allow(clippy::too_many_arguments)]
    fn source_hit_gate(
        &self,
        _runtime: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        magnitude: u32,
        _kind: PlayerHitKind,
        _now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<bool> {
        Some(magnitude > 0)
    }

    /// Source's original health roll and admitted magnitude meet at the existing player owner.
    #[allow(clippy::too_many_arguments)]
    fn apply_source_incoming_hit(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        _base_damage: u32,
        _charm_occurrence: Option<oteryn_simulation_determinism::DecisionOccurrenceId>,
        kind: PlayerHitKind,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
        conditions: Option<SourceHitConditions<'_>>,
        equipment: Option<SourceHitEquipment<'_>>,
    ) -> Option<PlayerDamageReceipt> {
        if let Some(equipment) = equipment
            && !self.reflect_equipment_damage(
                runtime,
                source,
                target,
                session,
                equipment.element,
                equipment.magnitude,
                equipment.stream,
                now,
            )
        {
            return None;
        }
        if let Some(c) = conditions {
            match c.fence {
                Some(fence) => self.apply_typed_composite_attack_damage(
                    runtime,
                    target,
                    session,
                    magnitude,
                    kind,
                    occurrence,
                    source,
                    c.definitions,
                    c.facts,
                    c.immunities,
                    fence,
                    c.stamp,
                ),
                None => self.apply_typed_composite_attack_damage_current(
                    runtime,
                    target,
                    session,
                    magnitude,
                    kind,
                    occurrence,
                    source,
                    c.definitions,
                    c.facts,
                    c.immunities,
                    c.stamp,
                ),
            }
        } else {
            self.apply_source_typed_attack_damage(
                runtime, source, target, session, magnitude, kind, occurrence, now,
            )
        }
    }

    /// Read-only defensive selection after independent source/target admission.
    /// The source owner retains its cancellation in the occurrence receipt before
    /// returning; no synthetic zero-damage HP/MP receipt is manufactured.
    /// A successful Dodge cancels the whole attack, including attached conditions.
    /// Worn armor Ruse applies to health damage.
    fn dodge_source_attack(
        &self,
        runtime: &ChannelRuntimeV1,
        _source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        occurrence: &str,
        health_damage: bool,
    ) -> bool {
        health_damage && self.dodge_source_ruse(runtime, target, session, occurrence)
    }

    /// Worn armor Ruse can cancel a primary health hit while a separate raw
    /// health callback still runs.
    fn dodge_source_ruse(
        &self,
        _runtime: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _occurrence: &str,
    ) -> bool {
        false
    }

    /// EQMOD2: the incoming source calls once after blocking and before HP/mana shield.
    /// The source stream's clock is strictly increasing; extension hits never enter here.
    #[allow(clippy::too_many_arguments)]
    fn reflect_equipment_damage(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _source: ExactActorRef,
        _target: ExactActorRef,
        _session: GameSessionId,
        _element: Option<&str>,
        _magnitude: u32,
        _stream: &[u8],
        _now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> bool {
        true
    }

    /// A retained native callback keeps its exact replay sequence independently
    /// of the real attribution clock. Owners without that receipt port refuse.
    #[allow(
        clippy::too_many_arguments,
        reason = "source occurrence identity and actual execution time are independent"
    )]
    fn reflect_equipment_damage_at_occurrence(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _source: ExactActorRef,
        _target: ExactActorRef,
        _session: GameSessionId,
        _element: Option<&str>,
        _magnitude: u32,
        _stream: &[u8],
        _sequence: u64,
        _now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> bool {
        false
    }

    /// Source cast owns occurrence/replay and independently current tile/Combat admission.
    /// The actual Player and physical Creature stores are staged together or all refuse.
    fn apply_source_appearance_batch(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _fence: &crate::foundation::ScopeRuntimeFence,
        _stamp: crate::foundation::RuntimeWorkStamp,
        _source: ExactActorRef,
        _definitions: &[crate::foundation::ConditionDefinition],
        _targets: &[SourceAppearanceTarget<'_>],
    ) -> Option<Vec<SourceAppearanceReceipt>> {
        None
    }

    /// Current-owner counterpart of the same atomic Player/Creature appearance batch.
    /// Implementations without the shared appearance transaction explicitly refuse.
    fn apply_source_appearance_batch_current(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _stamp: crate::foundation::RuntimeWorkStamp,
        _source: ExactActorRef,
        _definitions: &[crate::foundation::ConditionDefinition],
        _targets: &[SourceAppearanceTarget<'_>],
    ) -> Option<Vec<SourceAppearanceReceipt>> {
        None
    }

    /// Independently current actor/session HP view for composed source preflight.
    /// No caller-supplied maximum or HP field becomes current authority.
    fn source_player_health(
        &self,
        _runtime: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
    ) -> Option<(u32, u32, u64)> {
        None
    }

    /// A registered HP0 Player can still be a native callback target. This read
    /// grants no hit: the source owner must publish a known no-hit for that state.
    fn source_player_health_including_dead(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u32, u32, u64)> {
        self.source_player_health(runtime, target, session)
    }

    /// Private source-qualified caller seam. Unsupported owners refuse, never synthesize HP.
    fn apply_source_player_heal(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _magnitude: u32,
        _occurrence: &str,
        _now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerHealReceipt> {
        None
    }

    /// Secondary-only source-qualified area dispel. Caller owns cast replay/Combat admission.
    /// Unsupported owners refuse; this creates no HP/MP receipt.
    // Keep remove_attack_invisibility ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    fn remove_attack_invisibility(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _source: ExactActorRef,
        _now: u64,
        _fence: &crate::foundation::ScopeRuntimeFence,
        _stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        false
    }

    fn apply_attack_mana_drain(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _magnitude: u32,
        _occurrence: &str,
        _now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerManaDrainReceipt> {
        None
    }

    /// Retain the independently admitted creature source for race-specific mana inversion.
    #[allow(
        clippy::too_many_arguments,
        reason = "source and current target/session remain independent owner inputs"
    )]
    fn apply_source_mana_drain(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        _source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerManaDrainReceipt> {
        self.apply_attack_mana_drain(runtime, target, session, magnitude, occurrence, now)
    }

    /// An admitted secondary-only effect, with no primary HP receipt or synthetic hit.
    /// Owners without a condition store explicitly refuse.
    // Keep apply_attack_conditions ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    fn apply_attack_conditions(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _occurrence: &str,
        _source: ExactActorRef,
        _definitions: &[crate::foundation::ConditionDefinition],
        _facts: &crate::foundation::ApplicationFacts<'_>,
        _immunities: &[crate::foundation::ConditionType],
        _fence: &crate::foundation::ScopeRuntimeFence,
        _stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        false
    }

    /// Secondary definitions require independently current admission facts. Owners which do
    /// not implement atomic conditions must refuse before committing primary damage.
    // Keep apply_composite_attack_damage ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    fn apply_composite_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        _source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        _facts: &crate::foundation::ApplicationFacts<'_>,
        _immunities: &[crate::foundation::ConditionType],
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<PlayerDamageReceipt> {
        let binding = runtime.binding();
        if !fence.is_current_for_scope(binding.runtime_scope(), binding.scope_generation())
            || !fence.accepts_stamp(stamp)
        {
            return None;
        }

        if definitions.is_empty() {
            self.apply_attack_damage(
                runtime,
                target,
                session,
                magnitude,
                occurrence,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(_facts.now),
            )
        } else {
            None
        }
    }

    /// Preserve the admitted creature identity for the lethal hit's Bless selection.
    #[allow(
        clippy::too_many_arguments,
        reason = "source identity is separate from target/session authority"
    )]
    fn apply_source_typed_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        _source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: PlayerHitKind,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_typed_attack_damage(runtime, target, session, magnitude, kind, occurrence, now)
    }

    /// Element-aware forwarding through the same damage/receipt owner.
    #[allow(clippy::too_many_arguments)]
    fn apply_typed_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        _kind: PlayerHitKind,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_attack_damage(runtime, target, session, magnitude, occurrence, now)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_typed_composite_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        _kind: PlayerHitKind,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_composite_attack_damage(
            runtime,
            target,
            session,
            magnitude,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            fence,
            stamp,
        )
    }

    /// Current-owner typed commit keeps each source, policy and work-stamp input explicit.
    #[allow(clippy::too_many_arguments)]
    fn apply_typed_composite_attack_damage_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        _kind: PlayerHitKind,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_composite_attack_damage_current(
            runtime,
            target,
            session,
            magnitude,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            stamp,
        )
    }

    /// Current-cycle counterpart; the owning implementation independently reads the
    /// runtime's live fence before its atomic condition admission and commit.
    #[allow(clippy::too_many_arguments)]
    fn apply_attack_conditions_current(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _occurrence: &str,
        _source: ExactActorRef,
        _definitions: &[crate::foundation::ConditionDefinition],
        _facts: &crate::foundation::ApplicationFacts<'_>,
        _immunities: &[crate::foundation::ConditionType],
        _stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        false
    }

    /// Current-cycle atomic HP plus secondary-condition commit. An owner that does
    /// not implement that transaction refuses without applying primary damage.
    #[allow(clippy::too_many_arguments)]
    fn apply_composite_attack_damage_current(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _magnitude: u32,
        _occurrence: &str,
        _source: ExactActorRef,
        _definitions: &[crate::foundation::ConditionDefinition],
        _facts: &crate::foundation::ApplicationFacts<'_>,
        _immunities: &[crate::foundation::ConditionType],
        _stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<PlayerDamageReceipt> {
        None
    }

    /// Current-cycle invisibility removal; unsupported owners refuse.
    #[allow(clippy::too_many_arguments)]
    fn remove_attack_invisibility_current(
        &mut self,
        _runtime: &mut ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _source: ExactActorRef,
        _now: u64,
        _stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        false
    }

    fn apply_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerDamageReceipt>;
}
