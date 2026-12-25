//! What the creatures of players read and use of the attack owner.
use super::*;
use oteryn_gameplay_progression::hit_training::HitBlock;

/// One melee hit of a creature on a creature, before the target's defence.
pub(in crate::gameplay_transport) struct CreatureBlow {
    pub(in crate::gameplay_transport) attacker: ExactActorRef,
    pub(in crate::gameplay_transport) sequence: u64,
    pub(in crate::gameplay_transport) entry: u16,
    pub(in crate::gameplay_transport) damage: u32,
}

impl ChannelAttackStates {
    /// The creature or player this player attacks now.
    pub(in crate::gameplay_transport) fn held_target(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<ExactActorRef> {
        self.entries[self.index(actor, session)?].state.target()
    }

    /// What `blow` leaves of its damage on `target`, by the same block budget, defence, armour
    /// and resistance a player's swing meets. `None` where these cannot be read.
    pub(in crate::gameplay_transport) fn creature_blow(
        &mut self,
        runtime: &ChannelRuntimeV1,
        root: &GameplayDecisionRoot,
        blow: &CreatureBlow,
        target: &oteryn_gameplay_entities::CompanionSnapshot,
        now: SemanticTimeMicros,
    ) -> Option<(HitBlock, i64)> {
        let constants = AttackConstants::checked_in()?;
        let policy = &target.state.policy;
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
