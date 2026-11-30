//! Forge Momentum advances the live spell owner's deadlines on its periodic turn.
use super::ChannelSpellStates;
use crate::content::NativeEntryMovementCells;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::attack::ChannelAttackStates;
use crate::gameplay_transport::combat_lock_fact::{CombatLockFact, PvpLockSource};
use crate::spell::SpellBook;
use oteryn_simulation_determinism::SemanticTimeMicros;

impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn tick_momentum(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        attack: &ChannelAttackStates,
        book: &SpellBook,
        (actor, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
    ) -> Option<()> {
        if !self.spell_idle(runtime, actor, session)
            || self
                .get(runtime, actor, session)?
                .equipped_offence()
                .helmet_tier
                == 0
        {
            return None;
        }
        let combat = CombatLockFact::read(self, attack, actor, session, now);
        let in_pz = super::qualified_protection_zone(runtime, cells, actor);
        self.tick_helmet_momentum(
            runtime,
            (actor, session),
            now,
            in_pz,
            combat.pve_in_fight_until.is_some() || combat.pvp == PvpLockSource::LiveBlocked,
            Some(book),
        )
    }
}
