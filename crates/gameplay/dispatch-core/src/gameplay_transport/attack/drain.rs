//! Core part of `gameplay_transport::attack::drain`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod swing_skip;

use super::*;
use crate::foundation::CharacterId;
use crate::spell::cast::CharacterCastFacts;
use crate::spell::cast::SwingSkills;
use oteryn_gameplay_combat_rules::attack::target::Swing;
use oteryn_gameplay_combat_rules::resolution::creature_melee_mitigation;
use oteryn_gameplay_combat_rules::resolution::creature_physical_resistance;
use oteryn_gameplay_progression::hit_training::HitBlock;
pub use swing_skip::SwingSkips;

#[derive(Debug, Clone)]
pub struct SelectedSwing {
    pub target: ExactActorRef,
    pub character_facts: CharacterCastFacts,
    pub skills: SwingSkills,
    pub weapon: WeaponFacts,
    pub swing: Swing<ExactActorRef, CommandRef>,
    pub ordinal: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompanionHit {
    pub creature: ExactActorRef,
    think: u64,
    pub spell: Option<creature_blow::SpellBlow>,
}

/// A PvP swing the attacker's pass drew for a player target; its defence is met after
/// the pass (PVP-DEFENCE-1).
#[derive(Debug, Clone)]
pub struct PvpSwing {
    pub primary: ExactActorRef,
    /// The attacker's creature that dealt the hit, and the think it chose it in. Absent for a
    /// swing of the attacker itself.
    pub companion: Option<CompanionHit>,
    /// What the hit of the creature leaves on a player it hurt.
    pub conditions: Vec<crate::foundation::ConditionDefinition>,
    pub target_session: GameSessionId,
    pub leech: Option<crate::spell::delayed_execution::SpellLeechTarget>,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub extension: bool,
    pub train: bool,
    pub missed: bool,
    pub target: ExactActorRef,
    pub lineage: CommandRef,
    pub ordinal: u16,
    pub components: (i64, i64, crate::content::ProjectV2RangedElement),
    pub outgoing_percent: i32,
    pub modifiers: HitModifiers,
    /// The committed magnitude, the HP it took from the target, and the block it met.
    pub committed_impact: Option<(i64, Option<std::num::NonZeroU64>, Option<PvpBlock>)>,
    /// The swing's critical or fatal hit effect, shown once its damage commits.
    pub effect: Option<u16>,
    pub revision: &'static str,
    pub weapon: WeaponFacts,
    pub attacker: CharacterId,
    pub generation: u64,
}

/// Swings the combat tick could not make, reported to the owner of their scope.
#[derive(Debug, Default)]
pub struct StarvedSwings {
    /// The time of the reporting pass, when it had one of its own.
    pub now: std::sync::Mutex<Option<SemanticTimeMicros>>,
    wake: tokio::sync::Notify,
}

impl StarvedSwings {
    pub fn report(&self, now: Option<SemanticTimeMicros>) {
        *self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = now;
        self.wake.notify_one();
    }

    pub async fn reported(&self) -> Option<SemanticTimeMicros> {
        self.wake.notified().await;
        *self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl ChannelAttackStates {
    /// Queues one hit of `master`'s creature on `target`, the player the master attacks. It is a
    /// hit of the master in every way but its strength: the queue reads the master's right to hit
    /// that player just before the hit, and the damage, the skull and the frag are the master's.
    /// It takes the master's next swing ordinal, for a victim accepts one attacker's hits in order.
    pub fn queue_companion_hit(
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
            missed: false,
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

    pub fn reconcile_pvp_impact(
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

/// Training observes the defence or armor block before the creature's mitigation.
pub fn creature_melee_damage(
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
