//! Atomic spell mutations of cloned physical carrier slots. No independent HP engine.
//! Player vitals/conditions remain in their existing owner; its sealed preflight is joined by
//! the gameplay composition while both owners are locked, before any physical replacement.

#[path = "runtime_actor_spell/mirror.rs"]
mod mirror;
#[path = "runtime_actor_spell/staging.rs"]
mod staging;
use mirror::MirrorBatchDelta;

use super::runtime_actor_spell_types::{
    AvatarState, CombatBatchReceipt, EffectReceipt, Error, MAX_BINDING_BYTES, MAX_COMMAND_RECEIPTS,
    MAX_EFFECTS, MonsterAiState, OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect,
    PlayerBatchProof,
};
use super::*;
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Data in the actual actor slot, never a parallel reservation/health map.
#[derive(Debug, Clone)]
pub struct OwnerSpellReservation {
    caster: ExactActorRef,
    command: CommandRef,
    key: BatchReplayKey,
    canonical: Arc<[u8]>,
    destination: Option<(ExactActorRef, MovementLocalPosition)>,
    deferred: Option<super::runtime_actor_spell_types::DeferredCommitAuthority>,
    // Retain the sealed source successor while SQL outcome is unknown. A reserved
    // native spare is no longer on the free list, so rebuilding would change birth.
    source_successor: Option<Box<StagedSpellBatch>>,
}
impl OwnerSpellReservation {
    pub(super) fn native_death_events(
        &self,
    ) -> &[super::native_source_death::SourceCreatureDeathNotice] {
        self.source_successor
            .as_ref()
            .map_or(&[], |batch| batch.native_deaths.as_slice())
    }
    pub(super) fn cloak_blood_events(
        &self,
    ) -> &[super::soul_war_native_health_events::CommittedCloakBloodEvent] {
        self.source_successor
            .as_ref()
            .map_or(&[], |batch| batch.cloak_blood.as_slice())
    }
}
impl PartialEq for OwnerSpellReservation {
    fn eq(&self, other: &Self) -> bool {
        self.caster == other.caster
            && self.command == other.command
            && self.key == other.key
            && self.canonical == other.canonical
            && self.destination == other.destination
            && self.deferred == other.deferred
    }
}
impl Eq for OwnerSpellReservation {}
impl OwnerSpellReservation {
    pub(super) fn destination(&self) -> Option<(ExactActorRef, MovementLocalPosition)> {
        self.destination
    }
    fn matches(&self, batch: &OwnerCombatBatch, binding: &[u8]) -> bool {
        self.caster == batch.caster
            && self.command == batch.command
            && self.canonical.as_ref() == binding
            && self.deferred == batch.deferred
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatchReplayKey {
    Spell(u16),
    PvpSwing { ordinal: u16, target: ExactActorRef },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BatchRecord {
    character: CharacterId,
    lease: u64,
    command: CommandRef,
    key: BatchReplayKey,
    original_batch: OwnerCombatBatch,
    charm_children: Option<[u8; 32]>,
    receipt: CombatBatchReceipt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PvpSwingProgress {
    lease: u64,
    command: CommandRef,
    ordinal: u16,
    targets: Vec<ExactActorRef>,
}

impl PvpSwingProgress {
    fn check(
        &self,
        batch: &OwnerCombatBatch,
        ordinal: u16,
        target: ExactActorRef,
    ) -> Result<(), Error> {
        if batch.current_lease_generation < self.lease {
            return Err(Error::SupersededSession);
        }
        if batch.current_lease_generation != self.lease {
            return Ok(());
        }
        if batch.command.game_session_id() != self.command.game_session_id() {
            return Err(Error::SupersededSession);
        }
        let order = (batch.command.command_id().get(), ordinal)
            .cmp(&(self.command.command_id().get(), self.ordinal));
        match order {
            std::cmp::Ordering::Less => Err(Error::StaleCommand),
            std::cmp::Ordering::Equal if self.targets.contains(&target) => Err(Error::StaleCommand),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActorCombatState {
    /// Queued native onDeath completed; SQL drop settlement may still retain this slot.
    pub(super) source_death_completed: bool,
    pub(super) source_death_begin: Option<Arc<super::native_source_death::SourceCreatureDeathSeal>>,
    /// Exact pre-BEGIN Lesser restoration retains its original queued death.
    pub(super) restored_splinter_death: Option<Arc<super::native_xml_spawns::RestoredSplinterDeath>>,
    /// Offset into the task's copied event vector, advanced only on known completion.
    pub(super) source_death_event_cursor: u8,
    /// Immutable current-type registrations; the deferred phase copies them at BEGIN.
    pub(super) native_death_events: Option<Arc<oteryn_gameplay_content::content::native_creature_death_events::QualifiedNativeDeathEvents>>,
    pub(super) native_callback_move_locked: bool,
    pub tibiadrome: bool,
    pub(super) tibiadrome_wave: u32,
    pub(super) tibiadrome_modifiers: Option<super::tibiadrome_modifiers::DromeActorModifiers>,
    pub(super) tibiadrome_scale: u64,
    pub(super) tibiadrome_escalation: bool,
    pub(super) tibiadrome_origin: Option<MovementLocalPosition>,
    /// Actual same-session recovery window, set only after committed reentry.
    pub(super) reentry: Option<(u64, u64)>,
    /// S15a: inclusive end of the fresh-login monster target protection.
    pub(super) fresh_login_until: Option<u64>,
    pub(super) pending_owner: Option<Arc<OwnerSpellReservation>>,
    pub(super) pending_source:
        Option<Arc<super::runtime_actor_source_reservation::SourceReservationIdentity>>,
    pub(super) party: super::runtime_actor_party::PartyActorState,
    /// Only creature slots use this field; player maxima belong to PlayerSpellState.
    pub maximum_health: i64,
    pub echo: Option<oteryn_gameplay_domain::domain::echo_warden::EchoVariant>,
    pub soulpit: Option<super::soulpit::SoulpitCreatureTag>,
    pub(super) encounter_move_locked: bool,
    pub(super) encounter_damage_rule: Option<super::encounter_damage::EncounterDamageRule>,
    pub(super) encounter_rebirth: Option<super::encounter_access::RebirthGuard>,
    pub(super) linked_wave_parent: Option<(ExactActorRef, [u8; 32])>,
    pub(super) linked_waves: Option<super::native_encounter_waves::LinkedWaves>,
    /// Minimum HP this exact creature can reach through native damage.
    pub(super) encounter_damage_floor: Option<i64>,
    pub(super) encounter_reflection_percent: u32,
    pub(super) encounter_health_floor: i64,
    pub(super) encounter_hits: u64,
    pub(super) encounter_hit_range: Option<(MovementLocalPosition, u8)>,
    pub(super) activity_boss_forms: Option<super::activity_boss_forms::ActivityBossForms>,
    /// None for ordinary creatures, an empty range while an encounter shield is raised.
    pub(super) encounter_vulnerability_ms: Option<std::ops::Range<u64>>,
    pub(super) arbaziloth_shields: Option<super::arbaziloth::ShieldSequence>,
    /// The Characters that can hurt this creature; without it everybody can.
    pub(super) harm_ward: Option<super::harm_ward::HarmWard>,
    pub(super) mimar_shield: Option<super::mimar::MimarShield>,
    pub(super) moonsnow: super::moonsnow::Revival,
    pub(super) thalassara_fanatic_armed: bool,
    pub(super) phosphorus_hall: Option<super::phosphorus::PhosphorusHall>,
    pub(super) phosphorus_difficulty: Option<([u8; 16], u8)>,
    pub(super) mimar_soul_charges: u8,
    /// Additive source reflection on the exact Soul War monster incarnation.
    pub soul_war_reflection: u32,
    /// Source Hatred empowerment on this exact Instance boss incarnation.
    pub(super) soul_war_hatred_percent: u32,
    /// Crystal Monster::m_defense; a mutable actor fact independent of native type.
    pub(super) soul_war_defense_delta: u32,
    /// Set only by the closed Greed/Malice source immunity stat owner.
    pub(super) soul_war_source_immunity: bool,
    pub(super) herald_fire_field_map: Option<oteryn_gameplay_content::content::native_cell_lookup::BundleCollisionIndex>,
    pub(super) herald_uncredited_death_at: Option<i64>,
    pub(super) herald_uncredited_defeat_settled: bool,
    pub(super) herald_periodic_kill_queued: bool,
    pub(super) herald_periodic_party_at_death: Option<Vec<super::runtime_actor_party::PartySnapshot>>,
    /// Literal absent-KV state differs from an explicitly reduced zero.
    pub(super) soul_war_cruelty_drain: Option<u64>,
    pub(super) soul_war_player_source: Option<Arc<super::soul_war_player_source::CurrentPlayerSource>>,
    /// Loader-sealed native event data; never an independent HP/Quest owner.
    pub(super) soul_war_health: Option<Arc<oteryn_gameplay_content::content::native_soul_war_callbacks::QualifiedSoulWarHealthPolicy>>,
    pub(super) mirror_births: Option<Arc<super::soul_war_health::MirrorBirthCatalogue>>,
    pub(super) echo_death_recorded: bool,
    pub forge: Option<oteryn_gameplay_domain::domain::forge_creature::ForgeCreature>,
    pub monster_ai: Option<MonsterAiState>,
    pub(super) hazard: Option<(GameSessionId, u16)>,
    /// Session-bound qualification of unshifted world-bundle donor coordinates.
    pub(super) hazard_native_frame: Option<GameSessionId>,
    /// Incoming Hazard critical cooldown shared by monster melee and spell owners.
    pub(super) hazard_critical: Option<(GameSessionId, u64)>,
    pub paralysed: bool,
    records: Vec<BatchRecord>,
    pvp_swing_records: Vec<BatchRecord>,
    pvp_swing_progress: Option<PvpSwingProgress>,
    high_water: Option<(CharacterId, u64, GameSessionId, u64, u16)>,
    deferred_high_water: u64,
}

impl ActorCombatState {
    /// Session/actor references and replay watermarks belong to the source scope;
    /// gameplay conditions/vitals remain with their existing physical owners.
    pub(super) fn reset_for_scope_handoff(&mut self) {
        self.reentry = None;
        self.activity_boss_forms = None;
        self.arbaziloth_shields = None;
        self.encounter_damage_rule = None;
        self.encounter_move_locked = false;
        self.harm_ward = None;
        self.mimar_shield = None;
        self.encounter_health_floor = 0;
        self.encounter_hits = 0;
        self.encounter_hit_range = None;
        self.encounter_rebirth = None;
        self.encounter_vulnerability_ms = None;
        self.pending_owner = None;
        self.pending_source = None;
        self.party = super::runtime_actor_party::PartyActorState::default();
        self.hazard = None;
        self.records.clear();
        self.pvp_swing_records.clear();
        self.pvp_swing_progress = None;
        self.high_water = None;
        self.deferred_high_water = 0;
    }

    pub fn creature(maximum_health: i64) -> Self {
        Self {
            maximum_health,
            ..Self::default()
        }
    }

    fn replay_records(&self, key: BatchReplayKey) -> &[BatchRecord] {
        match key {
            BatchReplayKey::Spell(_) => &self.records,
            BatchReplayKey::PvpSwing { .. } => &self.pvp_swing_records,
        }
    }

    fn replay_records_mut(&mut self, key: BatchReplayKey) -> &mut Vec<BatchRecord> {
        match key {
            BatchReplayKey::Spell(_) => &mut self.records,
            BatchReplayKey::PvpSwing { .. } => &mut self.pvp_swing_records,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StagedSpellBatch {
    reservation: Option<Arc<OwnerSpellReservation>>,
    batch: OwnerCombatBatch,
    key: BatchReplayKey,
    originals: Vec<(usize, Slot)>,
    replacements: Vec<(usize, Slot)>,
    companion_touch_indices: Vec<usize>,
    mirror: MirrorBatchDelta,
    cloak_blood: Vec<super::soul_war_native_health_events::CommittedCloakBloodEvent>,
    native_deaths: Vec<super::native_source_death::SourceCreatureDeathNotice>,
    relocation: Option<QualifiedSpellRelocation>,
    player_effects: Vec<OwnerCombatEffect>,
    player_preflight_bound: bool,
    receipt: CombatBatchReceipt,
}

/// Full source relocation decision captured only from the world owner's sealed proof.
#[derive(Debug, Clone)]
pub struct QualifiedSpellRelocation {
    actor: ExactActorRef,
    expected: MovementPositionSnapshot,
    destination: MovementLocalPosition,
    binding: String,
}
impl QualifiedSpellRelocation {
    pub fn bind<P: SpellRelocationProof>(
        batch: &mut OwnerCombatBatch,
        proof: P,
    ) -> Result<Self, Error> {
        let (actor, expected, destination) = proof.parts();
        if actor.0 != expected.0.actor_ref {
            return Err(Error::InvalidBatch);
        }
        let binding = format!("source-relocation-r21:{actor:?}:{expected:?}:{destination:?}");
        let mut value: serde_json::Value =
            serde_json::from_slice(&batch.binding).map_err(|_| Error::InvalidBatch)?;
        let object = value.as_object_mut().ok_or(Error::InvalidBatch)?;
        if object.contains_key("source_relocation") {
            return Err(Error::InvalidBatch);
        }
        object.insert(
            "source_relocation".into(),
            serde_json::Value::String(binding.clone()),
        );
        let bytes = serde_json::to_vec(&value).map_err(|_| Error::InvalidBatch)?;
        if bytes.len() > MAX_BINDING_BYTES {
            return Err(Error::BindingTooLarge);
        }
        batch.binding = bytes;
        Ok(Self {
            actor,
            expected,
            destination,
            binding,
        })
    }
}

/// Explicit source owner touches carry no damage/heal. Their full immutable snapshots
/// are part of the original command identity; actual slots are compared independently.
#[derive(Debug, Clone)]
pub struct QualifiedCompanionTouches {
    snapshots: Vec<super::runtime_actor_companion::CompanionSnapshot>,
    binding: String,
}
impl QualifiedCompanionTouches {
    pub fn bind(
        batch: &mut OwnerCombatBatch,
        snapshots: &[super::runtime_actor_companion::CompanionSnapshot],
    ) -> Result<Self, Error> {
        if snapshots.len() > MAX_EFFECTS {
            return Err(Error::TooManyEffects);
        }
        for (index, snapshot) in snapshots.iter().enumerate() {
            if snapshots[..index]
                .iter()
                .any(|prior| prior.actor == snapshot.actor)
            {
                return Err(Error::InvalidBatch);
            }
        }
        let binding = format!("companion-owner-touches-r21:{snapshots:?}");
        let mut value: serde_json::Value =
            serde_json::from_slice(&batch.binding).map_err(|_| Error::InvalidBatch)?;
        let object = value.as_object_mut().ok_or(Error::InvalidBatch)?;
        if object.contains_key("source_companion_touches") {
            return Err(Error::InvalidBatch);
        }
        object.insert(
            "source_companion_touches".into(),
            serde_json::Value::String(binding.clone()),
        );
        let next = serde_json::to_vec(&value).map_err(|_| Error::InvalidBatch)?;
        if next.len() > MAX_BINDING_BYTES {
            return Err(Error::BindingTooLarge);
        }
        batch.binding = next;
        Ok(Self {
            snapshots: snapshots.to_vec(),
            binding,
        })
    }
}

/// Requests are immutable values; the physical condition owner supplies all state authority.
#[derive(Debug, Clone)]
pub enum SpellCharmChild {
    Damage(OwnerCombatEffect),
    Paralysis {
        target: ExactActorRef,
        root: [u8; 32],
        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId,
    },
}

/// A bounded internal leaf sequence retained by the original cast. The source
/// batch, child values and ordinals are sealed together before any owner reservation.
#[derive(Debug, Clone)]
pub struct QualifiedSpellChildren {
    child_binding: [u8; 32],
    damage_preimages: Vec<super::runtime_actor_companion::CompanionSnapshot>,
    children: Vec<SpellCharmChild>,
    paralysis: Vec<(
        usize,
        super::runtime_actor_conditions::SpellParalysisPreimage,
    )>,
    batch: OwnerCombatBatch,
}
impl QualifiedSpellChildren {
    pub fn bind(
        runtime: &ChannelRuntimeV1,
        batch: &mut OwnerCombatBatch,
        children: Vec<SpellCharmChild>,
    ) -> Result<Self, Error> {
        if (batch.deferred.is_some() && !runtime.qualified_deferred_batch(batch))
            || children.len() > MAX_EFFECTS
            || children
                .iter()
                .enumerate()
                .any(|(index, child)| match child {
                    SpellCharmChild::Damage(child) => {
                        usize::from(child.sub_ordinal) != MAX_EFFECTS + index
                            || !matches!(
                                child.change,
                                OwnerCombatChange::Damage { magnitude: 1.., .. }
                            )
                    }
                    SpellCharmChild::Paralysis { .. } => false,
                })
        {
            return Err(Error::InvalidBatch);
        }
        let mut damage_preimages = Vec::new();
        for child in &children {
            if let SpellCharmChild::Damage(effect) = child
                && !damage_preimages.iter().any(
                    |before: &super::runtime_actor_companion::CompanionSnapshot| {
                        before.actor == effect.target
                    },
                )
            {
                damage_preimages.push(runtime.companion_snapshot(effect.target)?);
            }
        }
        let mut paralysis = Vec::new();
        let mut projection = None;
        for (index, child) in children.iter().enumerate() {
            if let SpellCharmChild::Paralysis {
                target,
                root,
                occurrence,
            } = child
            {
                let preimage = runtime
                    .stage_spell_charm_paralysis(
                        projection.get_or_insert_with(|| runtime.carrier.clone()),
                        batch,
                        *target,
                        &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(*root),
                        *occurrence,
                        None,
                    )
                    .map_err(|_| Error::InvalidCondition)?;
                paralysis.push((index, preimage));
            }
        }
        let mut value: serde_json::Value =
            serde_json::from_slice(&batch.binding).map_err(|_| Error::InvalidBatch)?;
        let object = value.as_object_mut().ok_or(Error::InvalidBatch)?;
        if object.contains_key("source_charm_children") {
            return Err(Error::InvalidBatch);
        }
        object.insert(
            "source_charm_children".into(),
            serde_json::Value::String(format!("spell-charm-leaves-v1:{children:?}")),
        );
        let binding = serde_json::to_vec(&value).map_err(|_| Error::InvalidBatch)?;
        if binding.len() > MAX_BINDING_BYTES {
            return Err(Error::BindingTooLarge);
        }
        if batch.deferred.is_none() {
            batch.binding.clone_from(&binding);
        }
        Ok(Self {
            child_binding: Sha256::digest(&binding).into(),
            damage_preimages,
            children,
            paralysis,
            batch: batch.clone(),
        })
    }
}

impl StagedSpellBatch {
    /// Read-only staged physical HP transitions, before the common atomic install.
    pub fn preview_effect_receipts(&self) -> &[super::runtime_actor_spell_types::EffectReceipt] {
        &self.receipt.effects
    }

    pub fn batch(&self) -> &OwnerCombatBatch {
        &self.batch
    }
    /// Slots whose reservation [`ChannelRuntimeV1::install_companion_touch_release`] releases.
    pub fn companion_touch_indices(&self) -> &[usize] {
        &self.companion_touch_indices
    }
    pub fn player_effects(&self) -> &[OwnerCombatEffect] {
        &self.player_effects
    }
    /// Internal source callback data, not an alternate casting or HP authority.
    pub fn has_source_native_reaction(&self) -> bool {
        self.mirror.changed()
    }
    /// Whether committing this batch must first reserve source work: a Mirror Image
    /// reaction, a Cloak of Terror blood event or a native death. Without the
    /// reservation a blood event keeps no owner stamp and its drain rejects it.
    pub fn needs_source_reservation(&self) -> bool {
        self.mirror.changed() || !self.cloak_blood.is_empty() || !self.native_deaths.is_empty()
    }
    pub fn check_source_native_reservations(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<(), Error> {
        self.mirror.require_reserved(runtime)
    }
    pub fn will_apply(&self) -> bool {
        self.receipt.applied
    }

    /// Binding evidence alone is not current authority. The real composition must first call
    /// preflight.validate_current(runtime, states) under the same held owner locks, and install
    /// its already-staged states infallibly only after an applied physical receipt.
    pub fn bind_player_preflight(
        &mut self,
        preflight: &impl PlayerBatchProof,
    ) -> Result<(), Error> {
        if !preflight.matches_batch(&self.batch) {
            return Err(Error::CommandConflict);
        }
        // Fill actual player heal and qualified PvP damage transitions. The sealed owner staged each
        // transition against the independently validated live player state.
        for effect in &self.player_effects {
            let Some(health) = preflight.health_receipt(effect.target, effect.sub_ordinal) else {
                continue;
            };
            if !matches!(
                effect.change,
                OwnerCombatChange::Heal { .. } | OwnerCombatChange::Damage { .. }
            ) {
                return Err(Error::InvalidBatch);
            }
            let receipt = self
                .receipt
                .effects
                .iter_mut()
                .find(|receipt| {
                    receipt.target == effect.target && receipt.sub_ordinal == effect.sub_ordinal
                })
                .ok_or(Error::InvalidBatch)?;
            receipt.health = Some(health);
            // Preserve the same HP facts on native command replay, without granting
            // another activity event (the whole replay receipt remains unapplied).
            for (_, slot) in &mut self.replacements {
                let state = state_mut(slot)?;
                if let Some(record) = state
                    .replay_records_mut(self.key)
                    .iter_mut()
                    .find(|record| record.original_batch == self.batch)
                {
                    let retained = record
                        .receipt
                        .effects
                        .iter_mut()
                        .find(|receipt| {
                            receipt.target == effect.target
                                && receipt.sub_ordinal == effect.sub_ordinal
                        })
                        .ok_or(Error::InvalidBatch)?;
                    retained.health = Some(health);
                }
            }
        }
        self.player_preflight_bound = true;
        Ok(())
    }
}

fn state(slot: &Slot) -> Result<&ActorCombatState, Error> {
    match slot {
        Slot::Occupied { spell_combat, .. } | Slot::CreatureOccupied { spell_combat, .. } => {
            Ok(spell_combat)
        }
        _ => Err(Error::Owner(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration,
        )),
    }
}
fn state_mut(slot: &mut Slot) -> Result<&mut ActorCombatState, Error> {
    match slot {
        Slot::Occupied { spell_combat, .. } | Slot::CreatureOccupied { spell_combat, .. } => {
            Ok(spell_combat)
        }
        _ => Err(Error::Owner(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration,
        )),
    }
}

struct Binding {
    bytes: Vec<u8>,
    scope: RuntimeScopeRefV1,
}
impl Binding {
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self
            .bytes
            .len()
            .checked_add(bytes.len())
            .is_none_or(|n| n > MAX_BINDING_BYTES)
        {
            return Err(Error::BindingTooLarge);
        }
        self.bytes
            .try_reserve(bytes.len())
            .map_err(|_| Error::AllocationFailed)?;
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
    fn number(&mut self, value: u64) -> Result<(), Error> {
        self.bytes(&value.to_be_bytes())
    }
    fn atom(&mut self, value: &[u8]) -> Result<(), Error> {
        self.number(u64::try_from(value.len()).map_err(|_| Error::BindingTooLarge)?)?;
        self.bytes(value)
    }
    fn actor(&mut self, actor: ExactActorRef) -> Result<(), Error> {
        let a = actor.0;
        if a.runtime_scope != self.scope {
            return Err(Error::Owner(CarrierError::WrongScope));
        }
        match a.runtime_scope {
            RuntimeScopeRefV1::Channel {
                world_id,
                channel_id,
            } => {
                // Preserve the accepted candidate-v1 Channel bytes exactly.
                self.bytes(world_id.as_bytes())?;
                self.bytes(channel_id.as_bytes())?;
            }
            RuntimeScopeRefV1::Instance {
                world_id,
                instance_id,
            } => {
                // This actor tag belongs to the separate Instance candidate domain.
                self.bytes(&[2])?;
                self.bytes(world_id.as_bytes())?;
                self.bytes(&instance_id)?;
            }
        }
        self.number(ExactActorRef(a).scope_generation().get())?;
        self.number(u64::from(a.actor_local_id.0))?;
        self.number(a.actor_local_generation.0)
    }
}

fn canonical_binding(batch: &OwnerCombatBatch) -> Result<Vec<u8>, Error> {
    let scope = batch.caster.runtime_scope();
    let mut out = Binding {
        bytes: Vec::new(),
        scope,
    };
    // Even identical world/local UUID bytes cannot alias a Channel candidate.
    // The outer domain and every actor retain the actual Instance namespace.
    let domain: &[u8] = match scope {
        RuntimeScopeRefV1::Channel { .. } => b"oteryn:physical-spell-batch:candidate-v1",
        RuntimeScopeRefV1::Instance { .. } => b"oteryn:physical-spell-batch:candidate-instance-v1",
    };
    out.atom(domain)?;
    out.actor(batch.caster)?;
    out.bytes(batch.attacker.as_bytes())?;
    out.number(batch.current_lease_generation)?;
    out.bytes(batch.command.game_session_id().as_bytes())?;
    out.number(batch.command.command_id().get())?;
    out.atom(batch.occurrence.id.as_bytes())?;
    for revision in &batch.occurrence.revisions {
        out.atom(revision.as_bytes())?;
    }
    out.atom(&batch.binding)?;
    out.number(batch.now_ms)?;
    match batch.now_us {
        Some(at) => {
            out.number(1)?;
            out.number(at.get())?;
        }
        None => out.number(0)?,
    }
    if let Some(anchor) = &batch.anchor {
        out.number(1)?;
        out.number(anchor.expected_revision)?;
        out.number(anchor.next_revision)?;
        out.number(u64::from(anchor.paid_mana))?;
        out.number(u64::from(anchor.paid_soul))?;
        out.number(anchor.cooldown_deadlines.len() as u64)?;
        for (key, deadline) in &anchor.cooldown_deadlines {
            out.atom(key.as_bytes())?;
            out.number(*deadline)?;
        }
    } else {
        out.number(0)?;
    }
    out.number(batch.effects.len() as u64)?;
    for effect in &batch.effects {
        out.actor(effect.target)?;
        out.number(u64::from(effect.sub_ordinal))?;
        match &effect.change {
            OwnerCombatChange::Damage {
                target_atom,
                magnitude,
            }
            | OwnerCombatChange::Heal {
                target_atom,
                magnitude,
            } => {
                out.number(
                    if matches!(effect.change, OwnerCombatChange::Damage { .. }) {
                        1
                    } else {
                        2
                    },
                )?;
                out.atom(target_atom.as_bytes())?;
                out.bytes(&magnitude.to_be_bytes())?;
            }
            OwnerCombatChange::DamageWithHealing {
                target_atom,
                damage,
                healing,
            } => {
                out.number(13)?;
                out.atom(target_atom.as_bytes())?;
                out.bytes(&damage.to_be_bytes())?;
                out.bytes(&healing.to_be_bytes())?;
            }
            OwnerCombatChange::Avatar(AvatarState {
                expires_ms,
                outfit_look_type,
                incoming_reduction_percent,
                critical_chance_percent,
                critical_extra_percentage_points,
            }) => {
                out.number(3)?;
                for value in [
                    *expires_ms,
                    u64::from(*outfit_look_type),
                    u64::from(*incoming_reduction_percent),
                    u64::from(*critical_chance_percent),
                    u64::from(*critical_extra_percentage_points),
                ] {
                    out.number(value)?;
                }
            }
            OwnerCombatChange::ManaShield(shield) => {
                out.number(4)?;
                out.number(u64::from(shield.capacity))?;
                out.number(shield.expires_ms)?;
            }
            OwnerCombatChange::ConsumeManaShield {
                expected_capacity,
                amount,
            } => {
                out.number(5)?;
                out.number(u64::from(*expected_capacity))?;
                out.number(u64::from(*amount))?;
            }
            OwnerCombatChange::MonsterAi(ai) => {
                out.number(6)?;
                if let Some((distance, expires)) = ai.forced_distance {
                    out.number(1)?;
                    out.number(u64::from(distance))?;
                    out.number(expires)?;
                } else {
                    out.number(0)?;
                }
                if let Some((actor, expires)) = ai.challenged_to {
                    out.number(1)?;
                    out.actor(actor)?;
                    out.number(expires)?;
                } else {
                    out.number(0)?;
                }
            }
            OwnerCombatChange::PlayerConditions { expected, next } => {
                out.number(9)?;
                out.atom(b"player-condition-owner-debug-r21")?;
                out.atom(format!("{expected:?}").as_bytes())?;
                out.atom(format!("{next:?}").as_bytes())?;
            }
            OwnerCombatChange::DispelParalysis => {
                out.number(7)?;
            }
            OwnerCombatChange::CompanionMaster(assignment) => {
                out.number(10)?;
                out.atom(b"companion-master-owner-debug-r21")?;
                out.atom(format!("{assignment:?}").as_bytes())?;
            }
            OwnerCombatChange::CompanionConditions(update) => {
                out.number(8)?;
                // Versioned deterministic receipt capture of typed actual owner data;
                // never a Lua body or an executable authoring payload.
                out.atom(b"companion-condition-owner-debug-r21")?;
                out.atom(format!("{:?}", update.expected).as_bytes())?;
                out.atom(format!("{:?}", update.next).as_bytes())?;
            }
        }
    }
    Ok(out.bytes)
}

/// Internal leaves extend physical replay evidence without changing the source
/// identity captured by magnitude and timer owners. The full record still seals
/// every child; this projection is accepted only as an unapplied historical replay.
fn source_spell_batch(batch: &OwnerCombatBatch) -> Result<OwnerCombatBatch, Error> {
    let mut source = batch.clone();
    if let Ok(serde_json::Value::Object(mut binding)) = serde_json::from_slice(&source.binding)
        && binding.remove("source_charm_children").is_some()
    {
        source.binding = serde_json::to_vec(&binding).map_err(|_| Error::InvalidBatch)?;
    }
    Ok(source)
}

fn validate_batch(batch: &OwnerCombatBatch) -> Result<(), Error> {
    if batch
        .now_us
        .is_some_and(|at| at.get() / 1000 != batch.now_ms)
        || batch.current_lease_generation == 0
        || batch.binding.is_empty()
        // A real timer may execute Combat over an empty area. Its deferred token
        // is checked against the current scope below, and installation still
        // requires the canonical player owner's sealed preflight.
        || (batch.effects.is_empty() && batch.anchor.is_none() && batch.deferred.is_none())
    {
        return Err(Error::InvalidBatch);
    }
    if batch.effects.len() > MAX_EFFECTS {
        return Err(Error::TooManyEffects);
    }
    if batch.binding.len() > MAX_BINDING_BYTES {
        return Err(Error::BindingTooLarge);
    }
    if batch
        .effects
        .iter()
        .any(|e| usize::from(e.sub_ordinal) >= MAX_EFFECTS)
        || batch
            .effects
            .windows(2)
            .any(|w| w[0].sub_ordinal >= w[1].sub_ordinal)
    {
        return Err(Error::InvalidBatch);
    }
    if let Some(anchor) = &batch.anchor
        && (anchor.expected_revision.checked_add(1) != Some(anchor.next_revision)
            || anchor.cooldown_deadlines.len() > 256
            || anchor
                .cooldown_deadlines
                .iter()
                .any(|(key, _)| key.is_empty() || key.contains('\0'))
            || anchor
                .cooldown_deadlines
                .windows(2)
                .any(|w| w[0].0 >= w[1].0))
    {
        return Err(Error::InvalidAnchor);
    }
    Ok(())
}

impl ChannelRuntimeV1 {
    /// Every actual actor mutation outside the owning pending batch checks this guard.
    pub fn assert_actor_spell_unreserved(&self, actor: ExactActorRef) -> Result<(), CarrierError> {
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        if !matches!(&self.carrier.slots[index],Slot::Occupied{generation,..}|Slot::CreatureOccupied{generation,..}
            if *generation==actor.0.actor_local_generation.0)
        {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration,
            );
        }
        if self.carrier.encounter_slot_reserved(index) {
            return Err(CarrierError::PlanConflict);
        }
        if state(&self.carrier.slots[index])
            .map_err(|_| {
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration
            })?
            .pending_source
            .is_some()
            || state(&self.carrier.slots[index])
                .map_err(|_| {
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration
                })?
                .pending_owner
                .is_some()
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        Ok(())
    }
    /// Invalid/stale actor references never advertise an available mutation lane.
    pub fn actor_spell_reserved(&self, actor: ExactActorRef) -> bool {
        self.assert_actor_spell_unreserved(actor).is_err()
    }
    /// What refuses [`Self::assert_actor_spell_unreserved`] for `actor`, as a closed word for the
    /// log. `None` when nothing does.
    pub fn actor_reservation_holder(&self, actor: ExactActorRef) -> Option<&'static str> {
        let Ok(index) = self.carrier.validate_ref(&self.continuity, actor.0) else {
            return Some("actor_gone");
        };
        if self.carrier.encounter_slot_reserved(index) {
            return Some("encounter_access");
        }
        match state(&self.carrier.slots[index]) {
            Ok(state) if state.pending_owner.is_some() => Some("spell_batch"),
            Ok(state) if state.pending_source.is_some() => Some("source_action"),
            Ok(_) => None,
            Err(_) => Some("actor_gone"),
        }
    }
    /// Whether an unresolved spell or PvP batch holds `actor`. Its install replaces exactly the
    /// state it staged, so no other writer may replace that state before the batch resolves.
    pub fn spell_batch_pending(&self, actor: ExactActorRef) -> bool {
        self.carrier
            .validate_ref(&self.continuity, actor.0)
            .ok()
            .and_then(|index| state(&self.carrier.slots[index]).ok())
            .is_some_and(|state| state.pending_owner.is_some())
    }
    /// Reserve the actual touched slots after all owner seals/capacity have been staged,
    /// before SQL may COMMIT. Existing identical reservation is retained across retries.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    pub fn reserve_spell_batch(&mut self, staged: &mut StagedSpellBatch) -> Result<(), Error> {
        self.validate_staged_spell_batch(staged)?;
        if !staged.will_apply() {
            return Ok(());
        }
        self.carrier
            .reserve_cloak_blood_capacity(&staged.cloak_blood)?;
        self.carrier
            .reserve_native_death_capacity(&staged.native_deaths)?;
        for event in &mut staged.cloak_blood {
            if event.stamp.is_none() {
                event.stamp = Some(self.issue_owner_work()?);
            }
        }
        let binding = canonical_binding(&staged.batch)?;
        let reservation = match &staged.reservation {
            Some(existing)
                if existing.key == staged.key && existing.matches(&staged.batch, &binding) =>
            {
                existing.clone()
            }
            Some(_) => return Err(Error::CommandConflict),
            None => Arc::new(OwnerSpellReservation {
                caster: staged.batch.caster,
                command: staged.batch.command,
                key: staged.key,
                canonical: Arc::from(binding),
                destination: staged.relocation.as_ref().map(|r| (r.actor, r.destination)),
                deferred: staged.batch.deferred.clone(),
                source_successor: (staged.mirror.changed()
                    || !staged.cloak_blood.is_empty()
                    || !staged.native_deaths.is_empty())
                .then(|| Box::new(staged.clone())),
            }),
        };
        for (_, original) in &staged.originals {
            if state(original)?.pending_source.is_some() {
                return Err(Error::SnapshotChanged);
            }
            if state(original)?
                .pending_owner
                .as_ref()
                .is_some_and(|r| r != &reservation)
            {
                return Err(Error::SnapshotChanged);
            }
        }
        let released = staged
            .originals
            .iter()
            .map(|(index, _)| *index)
            .collect::<Vec<_>>();
        staged.mirror.validate(
            self,
            &released,
            staged
                .relocation
                .as_ref()
                .is_some_and(|r| r.expected.position() != r.destination),
        )?;
        staged.mirror.reserve(self);
        // All references and states were validated above. This installs reservation data
        // only, no HP/condition/payment changes and no fallible work after the first slot.
        for (index, original) in &mut staged.originals {
            state_mut(&mut self.carrier.slots[*index])
                .expect("validated touched actual slot")
                .pending_owner = Some(reservation.clone());
            state_mut(original)
                .expect("validated original slot")
                .pending_owner = Some(reservation.clone());
        }
        staged.reservation = Some(reservation);
        Ok(())
    }
    /// Caller must have independently proven the source transaction did not COMMIT.
    /// Unknown outcomes retain reservations; dropping a staged data object never releases.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    pub fn release_definitely_uncommitted_spell_batch(
        &mut self,
        staged: &StagedSpellBatch,
    ) -> Result<(), Error> {
        self.validate_staged_spell_batch(staged)?;
        let reservation = staged.reservation.as_ref().ok_or(Error::InvalidBatch)?;
        for (_, original) in &staged.originals {
            if state(original)?.pending_owner.as_ref() != Some(reservation) {
                return Err(Error::SnapshotChanged);
            }
        }
        staged.mirror.require_reserved(self)?;
        staged.mirror.release(self);
        for (index, _) in &staged.originals {
            state_mut(&mut self.carrier.slots[*index])
                .expect("validated reserved actor")
                .pending_owner = None;
        }
        Ok(())
    }

    /// Exact existing physical target identity; never infer a spawn's atom from its prototype.
    pub fn creature_spell_target_atom(&self, actor: ExactActorRef) -> Result<String, Error> {
        let index = self.carrier.current_slot_index(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied {
            target_identity, ..
        } = &self.carrier.slots[index]
        else {
            return Err(Error::InvalidBatch);
        };
        String::from_utf8(target_identity.to_vec()).map_err(|_| Error::InvalidBatch)
    }
    /// Original semantic clock of this exact retained committed effect group, including
    /// deferred phases. A replay never obtains a new clock and ambiguous records refuse.
    pub fn committed_spell_batch_time(
        &self,
        receipt: &CombatBatchReceipt,
    ) -> Result<Option<oteryn_simulation_determinism::SemanticTimeMicros>, Error> {
        self.player_control_facts(receipt.caster, receipt.command.game_session_id())?;
        let index = self
            .carrier
            .validate_ref(&self.continuity, receipt.caster.0)?;
        let mut observed = None;
        for record in &state(&self.carrier.slots[index])?.records {
            if record.command != receipt.command
                || record.receipt.caster != receipt.caster
                || record.receipt.effects != receipt.effects
            {
                continue;
            }
            let Some(at) = record.original_batch.now_us else {
                return Ok(None);
            };
            if observed.is_some_and(|old| old != at) {
                return Err(Error::CommandConflict);
            }
            observed = Some(at);
        }
        Ok(observed)
    }

    /// Resolve retained normalized input before a caller reads a new clock or draws RNG.
    /// The existing bounded caster ledger is the sole retention owner, not a second cache.
    pub fn retained_spell_batch(
        &self,
        caster: ExactActorRef,
        character: CharacterId,
        lease_generation: u64,
        command: CommandRef,
    ) -> Result<Option<OwnerCombatBatch>, Error> {
        // Historical input is readable while control is lost. This read grants no
        // mutation authority; fresh commands and deferred commits retain their
        // separate control and sealed-timer qualification below.
        self.player_control_facts(caster, command.game_session_id())?;
        if lease_generation == 0 {
            return Err(Error::InvalidBatch);
        }
        let index = self.carrier.validate_ref(&self.continuity, caster.0)?;
        let owner = state(&self.carrier.slots[index])?;
        if let Some(record) = owner
            .records
            .iter()
            .find(|r| r.command == command && r.key == BatchReplayKey::Spell(0))
        {
            if record.character != character || record.lease != lease_generation {
                return Err(Error::CommandConflict);
            }
            return Ok(Some(source_spell_batch(&record.original_batch)?));
        }
        if let Some((before_character, before_lease, before_session, sequence, _)) =
            owner.high_water
        {
            if before_character != character
                || lease_generation < before_lease
                || (lease_generation == before_lease && before_session != command.game_session_id())
            {
                return Err(Error::SupersededSession);
            }
            if lease_generation == before_lease && command.command_id().get() <= sequence {
                return Err(Error::StaleCommand);
            }
        }
        Ok(None)
    }

    /// The sealed source touch list reserves actual companion metadata in the same
    /// physical batch, without inventing an execution effect or a second entity map.
    pub fn stage_spell_batch_with_companion_touches(
        &self,
        batch: &OwnerCombatBatch,
        touches: &QualifiedCompanionTouches,
    ) -> Result<StagedSpellBatch, Error> {
        let value: serde_json::Value =
            serde_json::from_slice(&batch.binding).map_err(|_| Error::InvalidBatch)?;
        if value
            .get("source_companion_touches")
            .and_then(|v| v.as_str())
            != Some(touches.binding.as_str())
        {
            return Err(Error::CommandConflict);
        }
        let mut staged = self.stage_spell_batch(batch)?;
        if !staged.will_apply() {
            return Ok(staged);
        }
        let canonical = canonical_binding(batch)?;
        for snapshot in &touches.snapshots {
            self.validate_companion_snapshot(snapshot)?;
            let index = self
                .carrier
                .validate_ref(&self.continuity, snapshot.actor.0)?;
            let original = &self.carrier.slots[index];
            if state(original)?.pending_source.is_some() {
                return Err(Error::SnapshotChanged);
            }
            if state(original)?
                .pending_owner
                .as_ref()
                .is_some_and(|p| !p.matches(batch, &canonical))
            {
                return Err(Error::SnapshotChanged);
            }
            if !staged.originals.iter().any(|(i, _)| *i == index) {
                staged.companion_touch_indices.push(index);
                staged.originals.push((index, original.clone()));
                let mut replacement = original.clone();
                state_mut(&mut replacement)?.pending_owner = None;
                staged.replacements.push((index, replacement));
            }
        }
        staged.originals.sort_unstable_by_key(|(index, _)| *index);
        staged
            .replacements
            .sort_unstable_by_key(|(index, _)| *index);
        Ok(staged)
    }

    /// Used only by the source composition after a genuine source COMMIT and full
    /// source successor preflight, with uninterrupted runtime/player owner locks.
    /// Releases metadata-only touches for immediate source party/despawn installation;
    /// retains the caster/payment reservation and the full original command identity.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    pub fn release_companion_touches_for_source_commit(
        &mut self,
        staged: &mut StagedSpellBatch,
    ) -> Result<(), Error> {
        self.check_companion_touch_release(staged)?;
        self.install_companion_touch_release(staged);
        Ok(())
    }

    /// The borrowing check of [`Self::release_companion_touches_for_source_commit`]
    /// (ARCH-SPELL-LOCK-2 §1.6): it changes no slot and no staged field.
    pub fn check_companion_touch_release(&self, staged: &StagedSpellBatch) -> Result<(), Error> {
        self.validate_staged_spell_batch(staged)?;
        let reservation = staged.reservation.as_ref().ok_or(Error::InvalidBatch)?;
        for index in &staged.companion_touch_indices {
            if state(&self.carrier.slots[*index])?.pending_owner.as_ref() != Some(reservation) {
                return Err(Error::SnapshotChanged);
            }
        }
        Ok(())
    }

    /// The infallible release, only after [`Self::check_companion_touch_release`] passed under
    /// the same held guards.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    pub fn install_companion_touch_release(&mut self, staged: &mut StagedSpellBatch) {
        // All fallible checks precede the first actual reservation change. The source
        // composition installs its preallocated metadata successors in this owner turn.
        for index in &staged.companion_touch_indices {
            state_mut(&mut self.carrier.slots[*index])
                .expect("validated touched slot")
                .pending_owner = None;
        }
        staged
            .originals
            .retain(|(index, _)| !staged.companion_touch_indices.contains(index));
        staged
            .replacements
            .retain(|(index, _)| !staged.companion_touch_indices.contains(index));
        staged.companion_touch_indices.clear();
    }

    /// The borrowing check of the familiar physical apply (ARCH-SPELL-LOCK-2 §1.6): party
    /// protection for `marks`, the `dead` despawn and the reserved `spawn` install. It changes
    /// nothing and reads every `released` slot (the companion touches of a batch whose
    /// [`Self::install_companion_touch_release`] runs first in the same owner turn) as released.
    pub fn check_familiar_companion_apply(
        &self,
        released: &[usize],
        owner: ExactActorRef,
        session: GameSessionId,
        marks: &[super::runtime_actor_companion::CompanionSnapshot],
        dead: Option<&super::runtime_actor_companion::CompanionSnapshot>,
        spawn: Option<&super::runtime_actor_companion::PreparedCompanionSpawn>,
    ) -> Result<(), CarrierError> {
        let unreserved = |actor: ExactActorRef| -> Result<(), CarrierError> {
            let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
            let spell =
                match &self.carrier.slots[index] {
                    Slot::Occupied {
                        generation,
                        spell_combat,
                        ..
                    }
                    | Slot::CreatureOccupied {
                        generation,
                        spell_combat,
                        ..
                    } if *generation == actor.0.actor_local_generation.0 => spell_combat,
                    _ => return Err(
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration,
                    ),
                };
            if spell.pending_source.is_some()
                || (spell.pending_owner.is_some() && !released.contains(&index))
            {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                );
            }
            Ok(())
        };
        for (at, snapshot) in marks.iter().enumerate() {
            // Each mark changes its own snapshot; a repeated or despawned one would conflict.
            if marks[..at].iter().any(|v| v.actor == snapshot.actor)
                || dead.is_some_and(|v| v.actor == snapshot.actor)
            {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                );
            }
            unreserved(snapshot.actor)?;
            self.validate_companion_snapshot(snapshot)?;
        }
        if let Some(dead) = dead {
            unreserved(dead.actor)?;
            self.carrier
                .player_slot_index(&self.continuity, owner.0, session)?;
            if dead.state.master
                != Some(super::runtime_actor_companion::CompanionMaster {
                    actor: owner,
                    session,
                })
            {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                );
            }
            self.validate_companion_snapshot(dead)?;
            self.carrier
                .check_remove(&self.continuity, dead.actor.0, released)?;
        }
        if let Some(spawn) = spawn {
            self.validate_companion_spawn(spawn)?;
            let index = self
                .carrier
                .validate_ref(&self.continuity, spawn.actor().0)?;
            // Only the already reserved slot stays valid across the despawn above.
            if !matches!(&self.carrier.slots[index], Slot::CreatureReserved { .. }) {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                );
            }
        }
        Ok(())
    }

    pub fn stage_spell_batch_with_relocation(
        &self,
        batch: &OwnerCombatBatch,
        relocation: &QualifiedSpellRelocation,
    ) -> Result<StagedSpellBatch, Error> {
        let value: serde_json::Value =
            serde_json::from_slice(&batch.binding).map_err(|_| Error::InvalidBatch)?;
        if value.get("source_relocation").and_then(|v| v.as_str())
            != Some(relocation.binding.as_str())
        {
            return Err(Error::CommandConflict);
        }
        let mut staged = self.stage_spell_batch_inner(batch)?;
        if !staged.will_apply() {
            return Ok(staged);
        }
        let index = self
            .carrier
            .validate_ref(&self.continuity, relocation.actor.0)?;
        if self.read_actor_position(relocation.actor)? != relocation.expected {
            return Err(Error::SnapshotChanged);
        }
        if self.position_occupied_by_other(relocation.actor, relocation.destination)? {
            return Err(Error::SnapshotChanged);
        }
        let original = &self.carrier.slots[index];
        let Slot::Occupied {
            committed: true,
            lifecycle,
            ..
        } = original
        else {
            return Err(Error::InvalidBatch);
        };
        if lifecycle.control_loss.is_some() {
            return Err(Error::InvalidBatch);
        }
        let original_state = state(original)?;
        let canonical = canonical_binding(batch)?;
        if original_state.pending_source.is_some()
            || original_state
                .pending_owner
                .as_ref()
                .is_some_and(|p| !p.matches(batch, &canonical))
        {
            return Err(Error::SnapshotChanged);
        }
        if !staged.originals.iter().any(|(i, _)| *i == index) {
            staged.originals.push((index, original.clone()));
            let mut replacement = original.clone();
            state_mut(&mut replacement)?.pending_owner = None;
            staged.replacements.push((index, replacement));
        }
        let (_, slot) = staged
            .replacements
            .iter_mut()
            .find(|(i, _)| *i == index)
            .ok_or(Error::InvalidBatch)?;
        let Slot::Occupied {
            position: Some(position),
            ..
        } = slot
        else {
            return Err(Error::InvalidBatch);
        };
        if *position != relocation.expected.0.version {
            return Err(Error::SnapshotChanged);
        }
        position.revision = position
            .revision
            .checked_add(1)
            .ok_or(Error::InvalidBatch)?;
        let destination = LocalPosition {
            x: relocation.destination.x,
            y: relocation.destination.y,
            floor: relocation.destination.floor,
        };
        if self
            .carrier
            .jail_cell(relocation.actor.0)
            .is_some_and(|jail| jail != destination)
        {
            return Err(Error::SnapshotChanged);
        }
        if position.position != destination {
            position.last_translation_revision = position.revision;
        }
        position.position = destination;
        // Facing is the genuine current facing; vertical/rope casts do not invent a turn.
        staged.relocation = Some(relocation.clone());
        Ok(staged)
    }

    pub fn stage_spell_batch(&self, batch: &OwnerCombatBatch) -> Result<StagedSpellBatch, Error> {
        let staged = self.stage_spell_batch_inner(batch)?;
        if staged.will_apply()
            && serde_json::from_slice::<serde_json::Value>(&batch.binding)
                .ok()
                .is_some_and(|v| {
                    v.get("source_relocation").is_some() || v.get("source_charm_children").is_some()
                })
        {
            return Err(Error::InvalidBatch);
        }
        Ok(staged)
    }

    /// A held ATTACK owns multiple independent swings. Each target may be hit once per ordinal.
    pub fn stage_pvp_swing_batch(
        &self,
        batch: &OwnerCombatBatch,
        ordinal: u16,
    ) -> Result<StagedSpellBatch, Error> {
        let [effect] = batch.effects.as_slice() else {
            return Err(Error::InvalidBatch);
        };
        if batch.anchor.is_some()
            || batch.deferred.is_some()
            || effect.sub_ordinal != 0
            || effect.target == batch.caster
            || !matches!(effect.change, OwnerCombatChange::Damage { .. })
            || self.contains_live_creature(effect.target)
        {
            return Err(Error::InvalidBatch);
        }
        let lease = self.bound_attacker_lease(batch.caster, batch.command.game_session_id())?;
        if batch.attacker != lease.character_id()
            || batch.current_lease_generation != lease.generation()
        {
            return Err(Error::SupersededSession);
        }
        self.stage_combat_batch(
            batch,
            BatchReplayKey::PvpSwing {
                ordinal,
                target: effect.target,
            },
        )
    }
    /// Read-only comparison for the joined player owner. Only the actual deferred
    /// token for this scope and exact batch retains admitted work after control loss.
    pub fn qualified_deferred_batch(&self, batch: &OwnerCombatBatch) -> bool {
        batch.deferred.as_ref().is_some_and(|authority| {
            authority.phase_ordinal() != 0
                && authority.matches(
                    batch,
                    self.binding.runtime_scope,
                    self.binding.scope_generation,
                )
        })
    }

    fn stage_spell_batch_inner(&self, batch: &OwnerCombatBatch) -> Result<StagedSpellBatch, Error> {
        let phase = batch.deferred.as_ref().map_or(0, |p| p.phase_ordinal());
        self.stage_combat_batch(batch, BatchReplayKey::Spell(phase))
    }

    fn stage_combat_batch(
        &self,
        batch: &OwnerCombatBatch,
        key: BatchReplayKey,
    ) -> Result<StagedSpellBatch, Error> {
        validate_batch(batch)?;
        let caster_facts =
            self.player_control_facts(batch.caster, batch.command.game_session_id())?;
        // Loss rejects fresh input, while a timer phase already admitted after
        // its original committed cast remains prospective history. The actual
        // scheduler is the sole producer of this token; merely setting a phase
        // or retaining a description is insufficient. All ordinary current
        // actor/session, reservation and deferred replay checks still follow.
        let qualified_deferred = self.qualified_deferred_batch(batch);
        if caster_facts.control_loss.is_some() && !qualified_deferred {
            return Err(Error::InvalidBatch);
        }
        let caster_index = self
            .carrier
            .validate_ref(&self.continuity, batch.caster.0)?;
        let binding = canonical_binding(batch)?;
        let caster_state = state(&self.carrier.slots[caster_index])?;
        if caster_state.pending_source.is_some() {
            return Err(Error::SnapshotChanged);
        }
        if caster_state
            .pending_owner
            .as_ref()
            .is_some_and(|r| r.key != key || !r.matches(batch, &binding))
        {
            return Err(Error::SnapshotChanged);
        }
        if let Some(prior) = caster_state
            .replay_records(key)
            .iter()
            .find(|r| r.command == batch.command && r.key == key)
        {
            if prior.character != batch.attacker
                || prior.lease != batch.current_lease_generation
                || (canonical_binding(&prior.original_batch)? != binding
                    && canonical_binding(&source_spell_batch(&prior.original_batch)?)? != binding)
                || prior.original_batch.deferred != batch.deferred
            {
                return Err(Error::CommandConflict);
            }
            let mut receipt = prior.receipt.clone();
            receipt.applied = false;
            return Ok(StagedSpellBatch {
                reservation: None,
                batch: batch.clone(),
                key,
                originals: vec![(caster_index, self.carrier.slots[caster_index].clone())],
                replacements: vec![],
                companion_touch_indices: vec![],
                mirror: MirrorBatchDelta::default(),
                cloak_blood: vec![],
                native_deaths: vec![],
                relocation: None,
                player_effects: vec![],
                player_preflight_bound: true,
                receipt,
            });
        }
        if let Some(reservation) = caster_state.pending_owner.as_ref()
            && let Some(successor) = reservation.source_successor.as_ref()
        {
            let mut retained = successor.as_ref().clone();
            for (_, original) in &mut retained.originals {
                state_mut(original)?.pending_owner = Some(reservation.clone());
            }
            retained.reservation = Some(reservation.clone());
            // The existing player owner must bind its independently current seal again.
            retained.player_preflight_bound = retained.player_effects.is_empty();
            self.validate_staged_spell_batch(&retained)?;
            return Ok(retained);
        }
        let deferred = if let Some(authority) = &batch.deferred {
            if authority.phase_ordinal() == 0
                || !authority.matches(
                    batch,
                    self.binding.runtime_scope,
                    self.binding.scope_generation,
                )
                || authority.admission_sequence() <= caster_state.deferred_high_water
            {
                return Err(Error::StaleCommand);
            }
            true
        } else {
            false
        };
        if let Some((character, lease, session, sequence, ordinal)) = caster_state.high_water {
            if character != batch.attacker
                || batch.current_lease_generation < lease
                || (batch.current_lease_generation == lease
                    && batch.command.game_session_id() != session)
            {
                return Err(Error::SupersededSession);
            }
            if let BatchReplayKey::Spell(phase) = key
                && !deferred
                && batch.current_lease_generation == lease
                && (batch.command.command_id().get(), phase) <= (sequence, ordinal)
            {
                return Err(Error::StaleCommand);
            }
        }
        if let BatchReplayKey::PvpSwing { ordinal, target } = key
            && let Some(progress) = &caster_state.pvp_swing_progress
        {
            progress.check(batch, ordinal, target)?;
        }
        self.stage_spell_successor(batch, caster_index, &binding, key, caster_state)
    }

    pub fn commit_spell_batch(
        &mut self,
        mut staged: StagedSpellBatch,
    ) -> Result<CombatBatchReceipt, Error> {
        self.validate_staged_spell_batch(&staged)?;
        if !staged.player_preflight_bound {
            return Err(Error::PlayerVitalsOwnerRequired);
        }
        if staged.needs_source_reservation() {
            self.reserve_spell_batch(&mut staged)?;
        }
        self.check_spell_batch_commit(&staged)?;
        Ok(self.install_spell_batch(staged))
    }

    /// The borrowing check of [`Self::commit_spell_batch`] (ARCH-SPELL-LOCK-2 §1.6).
    pub fn check_spell_batch_commit(&self, staged: &StagedSpellBatch) -> Result<(), Error> {
        self.validate_staged_spell_batch(staged)?;
        if !staged.player_preflight_bound {
            return Err(Error::PlayerVitalsOwnerRequired);
        }
        staged.mirror.require_reserved(self)?;
        if self
            .carrier
            .native_deaths
            .capacity()
            .saturating_sub(self.carrier.native_deaths.len())
            < staged.native_deaths.len()
        {
            return Err(Error::AllocationFailed);
        }
        if staged
            .cloak_blood
            .iter()
            .any(|event| !event.current_for(self))
        {
            return Err(Error::SnapshotChanged);
        }
        if self
            .carrier
            .cloak_blood_events
            .capacity()
            .saturating_sub(self.carrier.cloak_blood_events.len())
            < staged.cloak_blood.len()
        {
            return Err(Error::AllocationFailed);
        }
        Ok(())
    }

    /// The infallible write, only after [`Self::check_spell_batch_commit`] passed under the
    /// same held guards.
    pub fn install_spell_batch(&mut self, staged: StagedSpellBatch) -> CombatBatchReceipt {
        // Physical tile entry bookkeeping only; casting and replay decisions remain
        // with their existing owner. Same-cell relocations never insert again.
        let entered = staged
            .relocation
            .as_ref()
            .filter(|relocation| relocation.expected.position() != relocation.destination)
            .map(|relocation| relocation.actor.actor_local_id() as usize - 1);
        // No fallible calculation, allocation or callbacks follow the first replacement.
        for (index, replacement) in staged.replacements {
            self.carrier.slots[index] = replacement;
        }
        staged.mirror.install(&mut self.carrier);
        self.carrier.install_cloak_blood_events(staged.cloak_blood);
        self.carrier
            .install_native_death_events(staged.native_deaths);
        if let Some(index) = entered {
            self.carrier.install_next_tile_entry_order(index);
        }
        staged.receipt
    }

    /// Borrow-only compare of the already allocated real slots, also used before consuming
    /// a receipt-qualified training successor. This check grants no detached authority.
    pub fn validate_staged_spell_batch(&self, staged: &StagedSpellBatch) -> Result<(), Error> {
        // Independent current continuity and actual player session are checked again here.
        self.carrier.validate_current_continuity(&self.continuity)?;
        let facts =
            self.player_control_facts(staged.batch.caster, staged.batch.command.game_session_id())?;
        if facts.control_loss.is_some() && !self.qualified_deferred_batch(&staged.batch) {
            return Err(Error::InvalidBatch);
        }
        for (index, original) in &staged.originals {
            if self.carrier.encounter_slot_reserved(*index)
                || self.carrier.slots.get(*index) != Some(original)
            {
                return Err(Error::SnapshotChanged);
            }
        }
        let released = staged
            .originals
            .iter()
            .map(|(index, _)| *index)
            .collect::<Vec<_>>();
        staged.mirror.validate(
            self,
            &released,
            staged
                .relocation
                .as_ref()
                .is_some_and(|r| r.expected.position() != r.destination),
        )?;
        if staged
            .relocation
            .as_ref()
            .is_some_and(|relocation| relocation.expected.position() != relocation.destination)
        {
            self.carrier.next_tile_entry_order()?;
        }
        Ok(())
    }

    pub fn creature_combat_facts(
        &self,
        actor: ExactActorRef,
        now_ms: u64,
    ) -> Result<CreatureCombatFacts, Error> {
        let index = self.carrier.current_slot_index(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            ..
        } = &self.carrier.slots[index]
        else {
            return Err(Error::Owner(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature,
            ));
        };
        let mut ai = spell_combat.monster_ai.clone();
        if let Some(ai) = &mut ai {
            if ai
                .forced_distance
                .is_some_and(|(_, expiry)| now_ms >= expiry)
            {
                ai.forced_distance = None;
            }
            if ai.challenged_to.is_some_and(|(_, expiry)| now_ms >= expiry) {
                ai.challenged_to = None;
            }
        }
        Ok(CreatureCombatFacts {
            health: *health,
            maximum_health: spell_combat.maximum_health,
            monster_ai: ai,
            paralysed: spell_combat.paralysed,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatureCombatFacts {
    pub health: i64,
    pub maximum_health: i64,
    pub monster_ai: Option<MonsterAiState>,
    pub paralysed: bool,
}

#[cfg(test)]
#[path = "runtime_actor_spell_tests.rs"]
mod tests;
