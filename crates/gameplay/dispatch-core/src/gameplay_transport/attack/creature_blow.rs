//! What the creatures of players read and use of the attack owner.

use super::*;
use crate::player_lethal::PlayerHitKind;
use oteryn_gameplay_progression::hit_training::HitBlock;

/// One hit of a creature, before its target's defence.
pub struct CreatureBlow {
    pub attacker: ExactActorRef,
    pub sequence: u64,
    pub entry: u16,
    pub damage: u32,
    /// The hit of a spell or a ranged attack; absent for melee.
    pub spell: Option<SpellBlow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellBlow {
    /// Absent where the spell brings conditions and no damage.
    pub kind: Option<PlayerHitKind>,
    pub armor: bool,
    /// In tiles; 0 has no limit but sight.
    pub range: u16,
}

impl CreatureBlow {
    pub fn only_conditions(&self) -> bool {
        self.spell.is_some_and(|spell| spell.kind.is_none())
    }

    pub fn kind(&self) -> PlayerHitKind {
        self.spell.map_or(PlayerHitKind::Physical, |spell| {
            spell.kind.unwrap_or(PlayerHitKind::Mitigated)
        })
    }
}

/// The worn element protection that a player's equipment sets against a hit of `kind`, as Crystal
/// `Player::blockHit` reads it. The physical one is part of the melee formula, and an undefined
/// hit meets none; neither makes the hit disappear.
pub(super) const fn worn_resistance(
    kind: PlayerHitKind,
) -> Option<crate::content::ReferenceResistanceKind> {
    use crate::content::ReferenceResistanceKind as Kind;
    match kind {
        PlayerHitKind::Death => Some(Kind::Death),
        PlayerHitKind::Earth => Some(Kind::Earth),
        PlayerHitKind::Energy => Some(Kind::Energy),
        PlayerHitKind::Fire => Some(Kind::Fire),
        PlayerHitKind::Ice => Some(Kind::Ice),
        PlayerHitKind::Holy => Some(Kind::Holy),
        PlayerHitKind::LifeDrain => Some(Kind::LifeDrain),
        PlayerHitKind::ManaDrain => Some(Kind::ManaDrain),
        PlayerHitKind::Drowning => Some(Kind::Drown),
        PlayerHitKind::Physical | PlayerHitKind::Undefined | PlayerHitKind::Mitigated => None,
    }
}

/// The worn element protection that a player's equipment sets against a hit of `kind`, as Crystal
/// `Player::blockHit` reads it. The physical one is part of the melee formula, and an undefined
/// hit meets none; neither makes the hit disappear.
pub(super) const fn worn_resistance(
    kind: PlayerHitKind,
) -> Option<crate::content::ReferenceResistanceKind> {
    use crate::content::ReferenceResistanceKind as Kind;
    match kind {
        PlayerHitKind::Death => Some(Kind::Death),
        PlayerHitKind::Earth => Some(Kind::Earth),
        PlayerHitKind::Energy => Some(Kind::Energy),
        PlayerHitKind::Fire => Some(Kind::Fire),
        PlayerHitKind::Ice => Some(Kind::Ice),
        PlayerHitKind::Holy => Some(Kind::Holy),
        PlayerHitKind::LifeDrain => Some(Kind::LifeDrain),
        PlayerHitKind::ManaDrain => Some(Kind::ManaDrain),
        PlayerHitKind::Drowning => Some(Kind::Drown),
        PlayerHitKind::Physical | PlayerHitKind::Undefined | PlayerHitKind::Mitigated => None,
    }
}

/// Crystal `Creature::blockHit` for a hit that no shield stops: a physical one meets the armour
/// where the spell says so, any other only the creature's mitigation and resistance.
pub fn unblocked_damage(
    policy: &oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicy,
    damage: i64,
    kind: PlayerHitKind,
    armor: bool,
    reduce: impl Fn(i64, bool, u32) -> Option<(i64, HitBlock)>,
) -> Option<(HitBlock, i64)> {
    if armor && kind == PlayerHitKind::Physical {
        return drain::creature_melee_damage(
            policy,
            damage,
            false,
            policy.armor.unwrap_or(0),
            reduce,
        );
    }
    let element = element_key(kind);
    if policy.damage_immunities.iter().any(|key| key == element) {
        return Some((HitBlock::Immunity, 0));
    }
    let landed = oteryn_gameplay_combat_rules::resolution::creature_damage_response(
        policy, damage, element,
    )?;
    Some((HitBlock::Unblocked, landed))
}

const fn element_key(kind: PlayerHitKind) -> &'static str {
    match kind {
        PlayerHitKind::Physical => "physical",
        PlayerHitKind::Energy => "energy",
        PlayerHitKind::Fire => "fire",
        PlayerHitKind::Earth => "earth",
        PlayerHitKind::Ice => "ice",
        PlayerHitKind::Holy => "holy",
        PlayerHitKind::Death => "death",
        PlayerHitKind::LifeDrain => "life_drain",
        PlayerHitKind::ManaDrain => "mana_drain",
        PlayerHitKind::Drowning => "drowning",
        PlayerHitKind::Undefined | PlayerHitKind::Mitigated => "undefined",
    }
}

impl ChannelAttackStates {
    /// The creature or player this player attacks now.
    pub fn held_target(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<ExactActorRef> {
        self.entries[self.index(actor, session)?].state.target()
    }

    /// What `blow` leaves of its damage on `target`, by the same block budget, defence, armour
    /// and resistance a player's swing meets. `None` where these cannot be read.
    pub fn creature_blow(
        &mut self,
        runtime: &ChannelRuntimeV1,
        root: &GameplayDecisionRoot,
        blow: &CreatureBlow,
        target: &oteryn_gameplay_entities::CompanionSnapshot,
        now: SemanticTimeMicros,
    ) -> Option<(HitBlock, i64)> {
        let constants = AttackConstants::checked_in()?;
        let policy = &target.state.policy;
        if let Some(spell) = blow.spell {
            return unblocked_damage(
                policy,
                i64::from(blow.damage),
                spell.kind?,
                spell.armor,
                |damage, _, armor| {
                    oteryn_gameplay_combat_rules::resolution::swing_mitigated_with_block(
                        root,
                        constants,
                        blow.attacker.placement_identity(),
                        (target.actor.placement_identity(), blow.sequence),
                        blow.entry,
                        damage,
                        None,
                        armor,
                    )
                },
            );
        }
        if oteryn_gameplay_combat_rules::resolution::creature_physically_immune(policy) {
            return Some((HitBlock::Immunity, 0));
        }
        let defense = match policy.defense {
            Some(_) => runtime.effective_creature_defense(target).ok()?,
            None => 0,
        };
        let index = match self
            .blocks
            .iter()
            .position(|(creature, _)| *creature == target.actor)
        {
            Some(index) => index,
            None => {
                if self.blocks.len() >= runtime.actor_slot_capacity() {
                    return None;
                }
                self.blocks
                    .push((target.actor, BlockBudget::settled(&constants.block, now)));
                self.blocks.len() - 1
            }
        };
        let blocked = self.blocks[index].1.try_block(&constants.block, now);
        drain::creature_melee_damage(
            policy,
            i64::from(blow.damage),
            blocked,
            policy.armor.unwrap_or(0),
            |damage, blocked, armor| {
                oteryn_gameplay_combat_rules::resolution::swing_mitigated_with_block(
                    root,
                    constants,
                    blow.attacker.placement_identity(),
                    (target.actor.placement_identity(), blow.sequence),
                    blow.entry,
                    damage,
                    blocked.then_some((defense / 2, defense)),
                    armor,
                )
            },
        )
    }
}
