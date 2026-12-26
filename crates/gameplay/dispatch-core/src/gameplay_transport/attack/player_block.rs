//! Core part of `gameplay_transport::attack::player_block`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_combat_rules::attack::formulas::DefenceSource;
use oteryn_gameplay_combat_rules::resolution::player_defence::HandDefence;
use oteryn_gameplay_combat_rules::resolution::player_defence::player_defence_bounds;

impl ChannelAttackStates {
    /// Spend one of `actor`'s blocks on a creature hit at `now`; the budget is created settled
    /// at the first hit, like a creature's (ATTACK-0 §5). `Some((fight mode, swung within the
    /// attack interval))` when the hit is blocked.
    pub fn take_player_block(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<(FightMode, bool)> {
        let constants = AttackConstants::checked_in()?;
        let entry = self.entry(runtime, actor, session)?;
        let budget = entry
            .defence_blocks
            .get_or_insert_with(|| BlockBudget::settled(&constants.block, now));
        if !budget.try_block(&constants.block, now) {
            return None;
        }
        Some((
            FightMode::Offensive,
            entry
                .state
                .swung_within_interval(now, constants.attack_interval_micros()),
        ))
    }
}

/// Defence is calculated before the harm transaction. Its debit belongs to the committed hit.
#[derive(Debug, Clone, Copy)]
pub struct PvpBlock {
    pub bounds: Option<(u32, u32)>,
    pub session: GameSessionId,
    before: Option<BlockBudget>,
    budget: BlockBudget,
    pub now: SemanticTimeMicros,
    pub shield: Option<bool>,
}

impl ChannelAttackStates {
    pub fn preview_pvp_block(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        target: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<PvpBlock> {
        let constants = AttackConstants::checked_in()?;
        let (hand, skill) = defence_inputs(states, runtime, target, session, now, constants)?;
        let entry = self.entry(runtime, target, session)?;
        let before = entry.defence_blocks;
        let mut budget = before.unwrap_or_else(|| BlockBudget::settled(&constants.block, now));
        let shield = budget
            .try_block(&constants.block, now)
            .then_some(hand.source == DefenceSource::Shield);
        let bounds = shield.and_then(|_| {
            player_defence_bounds(
                constants,
                hand,
                skill,
                FightMode::Offensive,
                entry
                    .state
                    .swung_within_interval(now, constants.attack_interval_micros()),
            )
        });
        Some(PvpBlock {
            bounds,
            session,
            before,
            budget,
            now,
            shield,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn player_blocks(&self, target: ExactActorRef, session: GameSessionId) -> Option<u8> {
        self.entries
            .get(self.index(target, session)?)?
            .defence_blocks
            .map(|budget| budget.blocks())
    }

    pub fn commit_pvp_block(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        block: PvpBlock,
    ) -> Option<(GameSessionId, bool)> {
        let constants = AttackConstants::checked_in()?;
        let entry = self.entry(runtime, target, block.session)?;
        if entry.defence_blocks == block.before {
            entry.defence_blocks = Some(block.budget);
        } else if block.shield.is_some()
            && let Some(budget) = &mut entry.defence_blocks
        {
            // A reconciled commit can follow another defence. Preserve that hit's budget.
            budget.try_block(&constants.block, block.now);
        }
        block.shield.map(|shield| (block.session, shield))
    }
}

pub fn defence_inputs(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    session: GameSessionId,
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Option<(HandDefence, u32)> {
    let state = states.get(runtime, target, session)?;
    let hand = state.blocking_defence()?;
    let skill = match hand.skill_index {
        Some(index) => state
            .swing_skills(index, now.get())?
            .map_or(constants.starting_skill, |skills| skills.attack),
        None => 0,
    };
    let bonus = state.wheel_battle_instinct(runtime, target, now.get())?;
    let skill = skill.checked_add(match hand.skill_index {
        Some(1..=3) => bonus.melee,
        Some(5) => bonus.shielding,
        _ => 0,
    })?;
    Some((hand, skill))
}
