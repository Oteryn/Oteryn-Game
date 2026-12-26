//! A spell without items, or the charge of a carried rune, cast from the memory of the Channel
//! (channel memory save design 8.3).
//!
//! The caster is what its last stored cast or a read in the background found
//! ([`OwnerCopies::caster`]), brought to this command; the Ground, the parties and the taints are
//! the copy that monster turns decide from. Soul, mana, cooldowns, conditions and training change
//! in the memory that every other action of the Character already plays from, so the cast makes no
//! holder pass, takes no lane and writes no receipt. A repeated command finds the receipt of the runtime.
//!
//! The rune is the one item a cast may take here. Its charge is one entry of the list, recorded
//! under the same guards as the last step before the cast is installed ([`CarriedRune`]).
//!
//! Only a cast whose whole result is known here is answered. A cast that needs another item, harms a
//! player, starts a delayed strike or a field, summons, stores training, or asks for a fact that
//! no copy holds changes nothing here and is cast by its transaction, as every cast is while the
//! list of the Channel is off.
//!
//! [`OwnerCopies::caster`]: crate::gameplay_transport::owner_copy::OwnerCopies::caster
use super::super::super::ComposedFreshAdmission;
use super::super::SpellCastOutcome;
use super::*;
use crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::from_memory::{CarriedRune, CastGuards, MemoryCast, casts_from_the_bag, ground_in_memory};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn casts_from_memory(&self) -> bool {
        self.combat().casts_from_memory()
    }

    pub(in crate::gameplay_transport) fn may_cast_from_memory(
        &self,
        session: GameSessionId,
        intent: &SpellCastIntent,
    ) -> bool {
        self.combat().may_cast_from_memory(session, intent)
    }

    pub(in crate::gameplay_transport) fn may_use_rune_from_memory(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.combat().may_use_rune_from_memory(session)
    }

    pub(in crate::gameplay_transport) async fn cast_carried_rune<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        arg1: (ExactActorRef, CommandRef, &SpellDefinition),
        access: &A,
        guards: CastGuards<'_>,
        objects: &LocalObjectRuntime,
        rune: CarriedRune<'_>,
    ) -> MemoryCast {
        self.combat()
            .cast_carried_rune(arg1, access, guards, objects, rune)
            .await
    }

    pub(in crate::gameplay_transport) async fn cast_from_memory<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
    ) -> Option<SpellCastOutcome> {
        self.combat()
            .cast_from_memory(actor, session, command_id, intent, access)
            .await
    }

    pub(super) fn record_installed_cast(
        &self,
        arg1: CastGuards<'_>,
        spell: &SpellDefinition,
        prepared: &PreparedNativeCombatCast,
        batch: &CombatBatchReceipt,
    ) {
        self.combat()
            .record_installed_cast(arg1, spell, prepared, batch);
    }
}
