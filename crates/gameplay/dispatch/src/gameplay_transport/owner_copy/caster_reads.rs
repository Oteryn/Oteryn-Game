//! The background reads of what a cast asks about its caster.
//!
//! Without them only a stored cast filled that copy, so the first cast after a login waited for
//! the holder, and so did the first one after each write that drops the copy. A session is
//! expected to cast from the end of its admission and from each of its casts on. While it is, its
//! caster is read as soon as it is missing, and again before it is too old. A cast that comes
//! before the read still takes its stored route.
//!
//! One Channel makes one of these reads at a time, on a read connection. Without read connections
//! it takes only an idle holder. [`OwnerCopies::next_caster`] gives a session its [`Note`], so a
//! read that a write of the Character overtook is not kept.
use super::*;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_access_facts::{cast_wheel_ruleset, draws_from_a_quiver};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::caster_reads::{
    APART, CASTS_WITHIN, RENEW_AFTER,
};

const LOOK_EVERY: Duration = Duration::from_millis(200);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Reads the caster of every session that wants it, one after another. Never ends.
    pub(super) async fn keep_casters_read(&self) {
        loop {
            while self.read_next_caster().await {}
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// Reads the caster of one session. False when none wants it now. A failed read keeps
    /// nothing and is made again later; until then a cast is stored.
    pub(in crate::gameplay_transport) async fn read_next_caster(&self) -> bool {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .filter(|_| self.casts_from_memory())
        else {
            return false;
        };
        let copies = &self.states.owner_copies;
        let Some((session, note)) = copies.next_caster(self.premium_coordinator.is_some()) else {
            return false;
        };
        let ruleset = cast_wheel_ruleset();
        let read = self
            .root
            .observe_caster(
                self.character,
                self.holder,
                session,
                &NativeItemWeights(native),
                |equipment| draws_from_a_quiver(native, equipment),
                ruleset.as_deref(),
            )
            .await;
        if let Ok(read) = read {
            copies.install_caster(note, read, ruleset);
        }
        true
    }
}
