//! AI-4 (`GAME-AI-01-ACTION-INTEGRATION-FIRST-CREATURE-SLICE-V1` §4.6, §4.7): one creature bite
//! through Ability, issued by a typed AI issuer.
//!
//! The issuer is the creature's `ExactActorRef` and the occurrence is its think occurrence
//! `(issuer, think sequence)` (§4.2). The Channel owner revalidates everything at commit: the
//! issuer is a live creature generation, the target is the committed player of its GameSession,
//! the two stand one tile apart on one floor, the target is outside the PvE re-entry protection
//! window and the bite interval has elapsed. The damage goes through an Ability `EffectPlan` with
//! `ProposalSource::Ai` and lowers the player's runtime-actor-local health (SPELL-D2). DEATH-2
//! retires D54's floor at 1 (Reference first player death decision §4.1): a hit that takes the
//! health to 0 is lethal, and the vitals owner mints the `PlayerDeathOccurrence` in the same write
//! and returns it in the bite's result (§4.2). A dead player is no longer a bite target. The
//! cooldown is written in the same owner step as the health.
//!
//! The first result of an occurrence is kept, accepted or rejected: a retry returns it and never
//! applies damage twice, and a rejected bite is never buffered for later. AI reads the result only
//! through its next snapshot.

use std::collections::BTreeMap;

use super::{AbilityIntent, AbilityOccurrence, CommitGroup, Effect, EffectPlan, ProposalSource};
use super::{RevisionSet, intent::AiAbilityAdapter};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use oteryn_gameplay_combat_rules::attack::AttackConstants;
use oteryn_gameplay_combat_rules::resolution::player_armor_mitigated;
use oteryn_gameplay_combat_rules::resolution::player_defence::player_defence_mitigated;
use oteryn_gameplay_content::content::ReferenceRationalPercent;
use oteryn_gameplay_items::equipment_effects::apply_protection;

/// Retained bite state per Channel owner: `CREATUREAI0-RL-04`, the creature actors one Channel
/// admits (Foundation's `CREATUREAI0_CREATURE_ACTORS_PER_CHANNEL_MAX`; a Foundation test holds the
/// two equal). SPAWN-CEILINGS-1 (Codex 4242381779): it replaced the D57 envelope of 16 spawn
/// sources x 4 creatures (64) this ledger was sized against.
pub const CREATURE_BITE_LEDGER_MAX: usize = 262_144;

/// The bite's content inputs (§4.8): the interval and the magnitude. Code never invents them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatureBiteDefinition {
    interval_micros: u64,
    magnitude: u32,
    native_schedule: Option<NativeBiteBinding>,
}

/// Made only from a resolved native source, and bound to the exact commit occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NativeBiteBinding {
    issuer: ExactActorRef,
    sequence: u64,
    target: ExactActorRef,
    session: GameSessionId,
    source_index: u16,
    content_digest: [u8; 32],
    critical_roll: u8,
}

impl CreatureBiteDefinition {
    /// `None` for a zero interval or a zero magnitude; content validation rejects
    /// such a definition before it reaches the owner.
    pub fn new(interval_micros: u64, magnitude: u32) -> Option<Self> {
        (interval_micros > 0 && magnitude > 0).then_some(Self {
            interval_micros,
            magnitude,
            native_schedule: None,
        })
    }

    /// The native AI owner has already selected this source in its shared attack window.
    /// Requiring the privately resolved MeleeSource prevents an arbitrary definition from
    /// disabling the legacy cooldown. This still grants no actor/session/effect authority.
    pub fn from_native_source(
        source: &crate::creature_auto_attack::MeleeSource,
        runtime: &ChannelRuntimeV1,
        intent: AiBiteIntent,
        definition: oteryn_gameplay_domain::domain::melee_definition::MeleeDefinition,
        magnitude: u32,
    ) -> Option<Self> {
        Self::from_native_source_with_roll(source, runtime, intent, definition, magnitude, 100)
    }
    pub fn from_native_source_with_roll(
        source: &crate::creature_auto_attack::MeleeSource,
        runtime: &ChannelRuntimeV1,
        intent: AiBiteIntent,
        definition: oteryn_gameplay_domain::domain::melee_definition::MeleeDefinition,
        magnitude: u32,
        critical_roll: u8,
    ) -> Option<Self> {
        if !(1..=100).contains(&critical_roll)
            || intent.think_sequence == 0
            || !source.admits_bite_definition(runtime, intent.issuer, definition)
            || magnitude < source.minimum
            || magnitude > source.maximum
        {
            return None;
        }
        let mut result = Self::new(definition.interval_us, magnitude)?;
        result.native_schedule = Some(NativeBiteBinding {
            issuer: intent.issuer,
            sequence: intent.think_sequence,
            target: intent.target,
            session: intent.target_session,
            source_index: definition.entry_index,
            content_digest: definition.content_digest,
            critical_roll,
        });
        Some(result)
    }
}

/// A typed AI bite proposal (§4.6). Built only by [`AiAbilityAdapter::bite`]; its origin grants no
/// authority, and the owner resolves both actors again at commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiBiteIntent {
    pub(super) issuer: ExactActorRef,
    pub(super) think_sequence: u64,
    pub(super) target: ExactActorRef,
    pub(super) target_session: GameSessionId,
    /// ARMOR-MITIGATION-1: the think occurrence's draw of the target's armor reduction.
    pub(super) armor_draw: u64,
    /// SHIELD-DEFENCE-1: the same occurrence's draw of the target's blocked-hit defence.
    pub(super) defence_draw: u64,
}

impl AiAbilityAdapter {
    /// The bite a think occurrence `(issuer, think_sequence)` proposes against `target`, with
    /// that occurrence's armor reduction and defence draws.
    pub fn bite(
        issuer: ExactActorRef,
        think_sequence: u64,
        target: ExactActorRef,
        target_session: GameSessionId,
        armor_draw: u64,
        defence_draw: u64,
    ) -> AiBiteIntent {
        AiBiteIntent {
            issuer,
            think_sequence,
            target,
            target_session,
            armor_draw,
            defence_draw,
        }
    }
}

/// The PvE re-entry protection fact of the target (`DISCONNECT_REENTRY_PVE_PROTECTION_OWNER_
/// DECISION.md`), which the owner reads from the protection owner in the same work item as the
/// commit: the end of the target's active window, or `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReentryProtection {
    pub protected_until: Option<SemanticTimeMicros>,
}

impl ReentryProtection {
    const fn protects_at(self, now: SemanticTimeMicros) -> bool {
        match self.protected_until {
            Some(until) => now.get() < until.get(),
            None => false,
        }
    }
}

/// The health a creature hit leaves: never below 0, where the hit is lethal (DEATH-2 retires
/// D54's floor at 1). `applied` is the clamped amount actually removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatureDamage {
    pub applied: u32,
    pub shield_mana_spent: u32,
    pub health_after: u32,
}

pub const fn creature_damage(health: u32, magnitude: u32) -> CreatureDamage {
    let health_after = health.saturating_sub(magnitude);
    CreatureDamage {
        applied: health - health_after,
        shield_mana_spent: 0,
        health_after,
    }
}

/// The D54 names `spell::cast` still imports; they carry no floor any more.
pub type FlooredDamage = CreatureDamage;
pub use creature_damage as floor_creature_damage;

/// One committed creature hit on a player's vitals: the applied damage, the resulting vitals
/// revision and, for a lethal hit, the UUIDv7 `PlayerDeathOccurrence` bytes the vitals owner
/// minted with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatureHit {
    pub damage: CreatureDamage,
    pub vitals_revision: u64,
    pub death: Option<[u8; 16]>,
}

/// A committed bite: the requested and applied (clamped) amounts, the target's resulting
/// vitals revision and, when the bite was lethal, its `PlayerDeathOccurrence` (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedBite {
    pub requested: u32,
    /// Damage removed by the defense block before worn armor is applied.
    pub block_reduction: u32,
    /// Damage removed by worn armor after the block and before other protections.
    pub armor_reduction: u32,
    pub damage: CreatureDamage,
    /// Armor absorbed a positive remainder after the defence stage.
    pub armor_blocked: bool,
    pub vitals_revision: u64,
    pub death: Option<[u8; 16]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BiteRejection {
    /// The issuer is not a live creature generation of this owner.
    StaleIssuer,
    /// The target is not the committed player of its GameSession, has no vitals or is dead.
    StaleTarget,
    /// The actors are not one tile apart on one floor under one position context.
    OutOfRange,
    /// The target is inside its PvE re-entry protection window.
    TargetProtected,
    CoolingDown,
    /// The Ability plan refused the bite.
    InvalidPlan,
    /// A retry named another target for the same think occurrence.
    OccurrenceConflict,
    /// An older think occurrence of the issuer after a newer one resolved.
    OccurrenceSuperseded,
    /// No retained entry could be made for a new issuer.
    LedgerFull,
}

/// The Channel owner's vitals of its present player actors (SPELL-D2). The vitals owner
/// implements it; a bite reaches the player's health only through this one method.
pub trait CreatureBiteVitals {
    /// Source event callbacks modify one raw component before victim blocking.
    /// Native production implements this from its independently current scene facts.
    fn source_combat_component_damage(
        &self,
        _runtime: &ChannelRuntimeV1,
        _issuer: ExactActorRef,
        _target: ExactActorRef,
        magnitude: u32,
        _now: u64,
    ) -> Option<u32> {
        Some(magnitude)
    }
    /// Called only for melee auto-attacks, after defence, armor and physical protection.
    fn melee_damage_taken(
        &self,
        _runtime: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        damage: u32,
    ) -> u32 {
        damage
    }

    /// Evaluate the incoming occurrence before spending blocks or committing damage. A true
    /// result cancels this hit, leaving the target's defence budget intact.
    fn dodge_creature_attack(
        &mut self,
        _runtime: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _session: GameSessionId,
        _base_damage: u32,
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

    /// Lower the committed, living player's health by one creature hit in one vitals write; a
    /// hit to 0 records the player's death with a newly minted occurrence in the same write.
    /// `None` changes nothing.
    fn apply_creature_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
        magnitude: u32,
        now: SemanticTimeMicros,
    ) -> Option<CreatureHit>;

    /// ARMOR-MITIGATION-1: the worn armor of the committed player the bite reaches
    /// (`Player::getArmor`); 0 when none is installed.
    fn target_armor(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
    ) -> u32;

    /// SHIELD-DEFENCE-1: the defence bounds of the committed player's blocked hit at `now`
    /// (`Creature::blockHit`), spending one of the player's blocks; `None` when the hit is not
    /// blocked or the player defends with nothing installed.
    fn target_defence(
        &mut self,
        _runtime: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _target_session: GameSessionId,
        _now: SemanticTimeMicros,
    ) -> Option<(u32, u32)> {
        None
    }

    /// EQUIP-PROTECTION-1: the summed physical protection the committed player's worn
    /// equipment grants (EQUIP-0 §3.3, `Player::blockHit`); `None` when nothing protects.
    fn target_physical_protection(
        &self,
        _runtime: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _target_session: GameSessionId,
    ) -> Option<ReferenceRationalPercent> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BiteEntry {
    issuer: ExactActorRef,
    ready_at: SemanticTimeMicros,
    /// The first result of the latest resolved think occurrence: (sequence, target, result).
    last: Option<(u64, ExactActorRef, Result<AppliedBite, BiteRejection>)>,
}

#[derive(Debug)]
struct ActorBites {
    issuer: ExactActorRef,
    legacy: BiteEntry,
    /// Same existing receipt owner, separated by the source-qualified authored index.
    /// MeleeSource admission bounds this map to the profile's 16 attack entries.
    native: BTreeMap<u16, BiteEntry>,
}

/// The Channel owner's bite cooldowns and occurrence results, beside `ChannelRuntimeV1` and used
/// only under its lock. Keyed by the issuer's exact generation (`placement_identity`), so a newer
/// generation in a reused slot never reads a dead one's cooldown or occurrence result.
#[derive(Debug, Default)]
pub struct CreatureBiteLedger {
    entries: BTreeMap<[u8; 16], ActorBites>,
}

impl CreatureBiteLedger {
    /// Drop the issuer's entry on its death or despawn. A no-op for an unknown issuer.
    pub fn retire(&mut self, issuer: ExactActorRef) {
        self.entries.remove(&issuer.placement_identity());
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(
        clippy::len_without_is_empty,
        reason = "test-only ledger cardinality probe"
    )]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The current issuer's entry, made on its first bite. A full ledger first drops
    /// retired incarnations, retaining a qualified Parry kill until its slot retires.
    /// The carrier bounds current incarnations by `CREATUREAI0-RL-04`.
    fn entry(
        &mut self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        source_index: Option<u16>,
    ) -> Result<&mut BiteEntry, BiteRejection> {
        let key = issuer.placement_identity();
        if !self.entries.contains_key(&key) && self.entries.len() >= CREATURE_BITE_LEDGER_MAX {
            self.entries.retain(|_, entry| {
                runtime.contains_live_creature(entry.issuer)
                    || runtime
                        .companion_snapshot_including_dead(entry.issuer)
                        .is_ok()
            });
            if self.entries.len() >= CREATURE_BITE_LEDGER_MAX {
                return Err(BiteRejection::LedgerFull);
            }
        }
        let fresh = BiteEntry {
            issuer,
            ready_at: SemanticTimeMicros::from_micros(0),
            last: None,
        };
        let actor = self.entries.entry(key).or_insert_with(|| ActorBites {
            issuer,
            legacy: fresh,
            native: BTreeMap::new(),
        });
        Ok(match source_index {
            Some(index) => actor.native.entry(index).or_insert(fresh),
            None => &mut actor.legacy,
        })
    }
}

/// One AI bite as one Channel-owner work item (§4.6, §4.7). A stale issuer is rejected before
/// anything is read or kept. Otherwise the first result of the think occurrence is kept and
/// returned for every retry of it.
#[allow(clippy::too_many_arguments)]
pub fn commit_ai_bite(
    ledger: &mut CreatureBiteLedger,
    runtime: &mut ChannelRuntimeV1,
    vitals: &mut dyn CreatureBiteVitals,
    intent: AiBiteIntent,
    definition: CreatureBiteDefinition,
    revisions: RevisionSet,
    protection: ReentryProtection,
    now: SemanticTimeMicros,
) -> Result<AppliedBite, BiteRejection> {
    let live = runtime.contains_live_creature(intent.issuer);
    if !live
        && runtime
            .companion_snapshot_including_dead(intent.issuer)
            .is_err()
    {
        return Err(BiteRejection::StaleIssuer);
    }
    if let Some(binding) = definition.native_schedule
        && (binding.issuer != intent.issuer
            || binding.sequence != intent.think_sequence
            || binding.target != intent.target
            || binding.session != intent.target_session
            || binding.content_digest != runtime.content_pin().server_artifact_digest())
    {
        return Err(BiteRejection::InvalidPlan);
    }
    let source_index = definition
        .native_schedule
        .map(|binding| binding.source_index);
    let entry = if live {
        *ledger.entry(runtime, intent.issuer, source_index)?
    } else {
        let actor = ledger
            .entries
            .get(&intent.issuer.placement_identity())
            .ok_or(BiteRejection::StaleIssuer)?;
        match source_index {
            Some(index) => *actor.native.get(&index).ok_or(BiteRejection::StaleIssuer)?,
            None => actor.legacy,
        }
    };
    if let Some((sequence, target, result)) = entry.last {
        if intent.think_sequence < sequence {
            return Err(BiteRejection::OccurrenceSuperseded);
        }
        if intent.think_sequence == sequence {
            return if intent.target == target {
                result
            } else {
                Err(BiteRejection::OccurrenceConflict)
            };
        }
    }
    if !runtime.contains_live_creature(intent.issuer) {
        return Err(BiteRejection::StaleIssuer);
    }
    let result = resolve_and_apply(
        runtime, vitals, &entry, intent, definition, revisions, protection, now,
    );
    let entry = ledger.entry(runtime, intent.issuer, source_index)?;
    if result.is_ok() && definition.native_schedule.is_none() {
        entry.ready_at = now.saturating_add_micros(definition.interval_micros);
    }
    entry.last = Some((intent.think_sequence, intent.target, result));
    result
}

#[allow(clippy::too_many_arguments)]
fn resolve_and_apply(
    runtime: &mut ChannelRuntimeV1,
    vitals: &mut dyn CreatureBiteVitals,
    entry: &BiteEntry,
    intent: AiBiteIntent,
    definition: CreatureBiteDefinition,
    revisions: RevisionSet,
    protection: ReentryProtection,
    now: SemanticTimeMicros,
) -> Result<AppliedBite, BiteRejection> {
    bite_reaches(runtime, intent, protection, now)?;
    if definition.native_schedule.is_none() && now < entry.ready_at {
        return Err(BiteRejection::CoolingDown);
    }
    let plan = bite_plan(intent, definition, revisions).ok_or(BiteRejection::InvalidPlan)?;
    let magnitude = match plan.effects() {
        [Effect::Damage { magnitude, .. }] => {
            u32::try_from(*magnitude).map_err(|_| BiteRejection::InvalidPlan)?
        }
        _ => return Err(BiteRejection::InvalidPlan),
    };
    let critical_roll = definition
        .native_schedule
        .map_or(100, |binding| binding.critical_roll);
    let (scaled, _) = runtime
        .encounter_source_damage(intent.issuer, u64::from(magnitude), critical_roll)
        .map_err(|_| BiteRejection::InvalidPlan)?;
    let magnitude = u32::try_from(scaled).map_err(|_| BiteRejection::InvalidPlan)?;
    let magnitude = vitals
        .source_combat_component_damage(runtime, intent.issuer, intent.target, magnitude, now.get())
        .ok_or(BiteRejection::InvalidPlan)?;
    if vitals.dodge_creature_attack(
        runtime,
        intent.target,
        intent.target_session,
        magnitude,
        plan.occurrence().id().as_str(),
    ) {
        let hit = vitals
            .apply_creature_damage(runtime, intent.target, intent.target_session, 0, now)
            .ok_or(BiteRejection::StaleTarget)?;
        return Ok(AppliedBite {
            requested: magnitude,
            block_reduction: 0,
            armor_reduction: 0,
            damage: hit.damage,
            armor_blocked: false,
            vitals_revision: hit.vitals_revision,
            death: hit.death,
        });
    }
    // ARMOR-MITIGATION-1 / SHIELD-DEFENCE-1: a blocked hit's defence, then worn armor, reduce
    // the hit before the vitals owner's reductions and mana shield (`game.cpp`
    // `combatBlockHit` precedes `combatChangeHealth`).
    let constants = AttackConstants::checked_in().ok_or(BiteRejection::InvalidPlan)?;
    let defended = vitals
        .target_defence(runtime, intent.target, intent.target_session, now)
        .map_or(magnitude, |bounds| {
            player_defence_mitigated(magnitude, bounds, intent.defence_draw)
        });
    let armor = vitals.target_armor(runtime, intent.target, intent.target_session);
    let armored = player_armor_mitigated(constants, defended, armor, intent.armor_draw);
    // EQUIP-PROTECTION-1: the worn physical protection, summed and applied once after armor
    // and defence (EQUIP-0 §3.3).
    let mitigated = protected(
        armored,
        vitals.target_physical_protection(runtime, intent.target, intent.target_session),
    );
    let mitigated =
        vitals.melee_damage_taken(runtime, intent.target, intent.target_session, mitigated);
    if !vitals.reflect_equipment_damage(
        runtime,
        intent.issuer,
        intent.target,
        intent.target_session,
        Some("physical"),
        mitigated,
        b"bite",
        now,
    ) {
        return Err(BiteRejection::InvalidPlan);
    }
    let hit = vitals
        .apply_creature_damage(
            runtime,
            intent.target,
            intent.target_session,
            mitigated,
            now,
        )
        .ok_or(BiteRejection::StaleTarget)?;
    Ok(AppliedBite {
        requested: magnitude,
        block_reduction: magnitude - defended,
        armor_reduction: defended - armored,
        damage: hit.damage,
        armor_blocked: defended > 0 && armored == 0,
        vitals_revision: hit.vitals_revision,
        death: hit.death,
    })
}

/// `damage` after the protection `sum` (EQUIP-0 §3.3, clamped to [-100, 100]); a negative
/// protection raises it. An unrepresentable result leaves `damage` as it is.
fn protected(damage: u32, sum: Option<ReferenceRationalPercent>) -> u32 {
    sum.and_then(|sum| apply_protection(i64::from(damage), sum))
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(damage)
}

/// Range 1 (§4.6): one tile apart, diagonals included, on one floor.
/// ZERO-BITE-BLOCK-1 (`Game::combatBlockHit`, `Creature::blockHit`): a bite that draws 0 still
/// meets the committed player's defence when it reaches them, spending one of the player's
/// blocks (and training shielding through `vitals`). Nothing reaches the player's health and no
/// bite cooldown is kept. `false` when the bite does not reach the player.
pub fn meet_zero_bite(
    runtime: &mut ChannelRuntimeV1,
    vitals: &mut dyn CreatureBiteVitals,
    intent: AiBiteIntent,
    protection: ReentryProtection,
    now: SemanticTimeMicros,
) -> bool {
    if bite_reaches(runtime, intent, protection, now).is_err() {
        return false;
    }
    let _ = vitals.target_defence(runtime, intent.target, intent.target_session, now);
    vitals.reflect_equipment_damage(
        runtime,
        intent.issuer,
        intent.target,
        intent.target_session,
        Some("physical"),
        0,
        b"bite",
        now,
    )
}

/// The bite reaches its target: a committed player, adjacent on the same context, unprotected.
fn bite_reaches(
    runtime: &ChannelRuntimeV1,
    intent: AiBiteIntent,
    protection: ReentryProtection,
    now: SemanticTimeMicros,
) -> Result<(), BiteRejection> {
    runtime
        .player_control_facts(intent.target, intent.target_session)
        .map_err(|_| BiteRejection::StaleTarget)?;
    let issuer_at = runtime
        .read_actor_position(intent.issuer)
        .map_err(|_| BiteRejection::OutOfRange)?;
    let target_at = runtime
        .read_actor_position(intent.target)
        .map_err(|_| BiteRejection::OutOfRange)?;
    if issuer_at.context() != target_at.context()
        || !adjacent(issuer_at.position(), target_at.position())
    {
        return Err(BiteRejection::OutOfRange);
    }
    if protection.protects_at(now) {
        return Err(BiteRejection::TargetProtected);
    }
    Ok(())
}

fn adjacent(from: MovementLocalPosition, to: MovementLocalPosition) -> bool {
    let dx = (i64::from(to.x) - i64::from(from.x)).abs();
    let dy = (i64::from(to.y) - i64::from(from.y)).abs();
    from.floor == to.floor && dx.max(dy) == 1
}

/// The bite as one Ability plan: an AI proposal of one damage effect on one resolved target,
/// committed atomically by the Channel owner under the think occurrence's identity.
fn bite_plan(
    intent: AiBiteIntent,
    definition: CreatureBiteDefinition,
    revisions: RevisionSet,
) -> Option<EffectPlan> {
    let issuer = format!("actor:{}", hex(&intent.issuer.placement_identity()));
    let target = format!("actor:{}", hex(&intent.target.placement_identity()));
    let mut occurrence_id = format!(
        "ai-bite:{}:{}",
        hex(&intent.issuer.placement_identity()),
        intent.think_sequence
    );
    if let Some(binding) = definition.native_schedule {
        occurrence_id.push_str(&format!(":{}", binding.source_index));
    }
    let occurrence = AbilityOccurrence::new(&occurrence_id, revisions).ok()?;
    let proposal =
        AbilityIntent::resolve(ProposalSource::Ai, &issuer, &[&target], &[&target]).ok()?;
    let effect = Effect::damage(&target, i64::from(definition.magnitude)).ok()?;
    let group = CommitGroup::atomic("channel-owner", &occurrence_id).ok()?;
    EffectPlan::immediate(occurrence, proposal, vec![effect], Vec::new(), group).ok()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creature_damage_takes_health_to_zero_and_never_below() {
        let cases = [
            (185, 10, 10, 175),
            (11, 10, 10, 1),
            (10, 10, 10, 0),
            (5, u32::MAX, 5, 0),
            (1, 7, 1, 0),
            (0, 7, 0, 0),
        ];
        for (health, magnitude, applied, health_after) in cases {
            assert_eq!(
                creature_damage(health, magnitude),
                CreatureDamage {
                    applied,
                    shield_mana_spent: 0,
                    health_after
                }
            );
        }
    }

    #[test]
    fn bite_definition_rejects_zero_inputs() {
        assert!(CreatureBiteDefinition::new(0, 5).is_none());
        assert!(CreatureBiteDefinition::new(2_000_000, 0).is_none());
        assert!(CreatureBiteDefinition::new(2_000_000, 5).is_some());
    }

    #[test]
    fn worn_physical_protection_scales_the_armored_bite_once() {
        let percent = |numerator| ReferenceRationalPercent {
            numerator,
            denominator: 1,
        };
        assert_eq!(protected(100, Some(percent(10))), 90);
        assert_eq!(protected(100, Some(percent(-50))), 150, "a weakness adds");
        assert_eq!(
            protected(99, Some(percent(10))),
            90,
            "the reduction truncates"
        );
        assert_eq!(
            protected(100, Some(percent(250))),
            0,
            "the sum clamps at 100"
        );
        assert_eq!(protected(0, Some(percent(-50))), 0);
        assert_eq!(protected(100, None), 100);
    }
}
