//! World PvP cleanup under the same current Channel scope as party expiry.

use crate::durability::pvp_state::PvpCleanup;
use crate::durability::spell_item_transaction::SpellItemError;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::{Part, Whose};

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn drain_source_pvp_expiry(&self) -> Option<PvpCleanup> {
        // Most sweeps find nothing, and those must not keep the Channel's casts waiting.
        let sampled = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().ok()?;
            runtime.binding()
        };
        if !self
            .root
            .may_have_expired_pvp(
                self.character,
                self.holder,
                sampled.runtime_scope(),
                sampled.scope_generation().get(),
            )
            .await
        {
            return Some(PvpCleanup::default());
        }
        let permit = self.optional_spell_lane_permit().await?;
        // The sweep proves this scope generation itself; the runtime is not held over it.
        let binding = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().ok()?;
            runtime.binding()
        };
        let cleaned = self
            .root
            .drain_pvp_expiry(
                &permit,
                self.character,
                self.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await;
        // The sweep covers the whole World and does not name the Characters it changed.
        let unchanged = match &cleaned {
            Ok(cleaned) => cleaned.skulls == 0,
            Err(SpellItemError::Durability(error)) => error.is_holder_unavailable(),
            Err(_) => false,
        };
        if !unchanged {
            self.states
                .owner_copies
                .drop_part(Whose::Everyone, Part::Pvp);
        }
        cleaned.ok()
    }
}
