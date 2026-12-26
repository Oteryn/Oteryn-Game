//! Core part of `gameplay_transport::soul_kill_live`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::promotion_login::PromotionSnapshot;
use crate::domain::CharacterId;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;
use crate::spell::soul_window::SoulWindowChange;
use oteryn_gameplay_characters::soul::SoulKillHook;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The latest unapplied soul hook of each Character.
#[derive(Default)]
pub struct SoulKills(Mutex<BTreeMap<CharacterId, SoulKillHook>>);

impl SoulKills {
    /// The current owner's last unapplied hook follows its Character. Publishing
    /// kill effects and transferring them are serialized by the same scope lane
    /// and Character revision; retry with no source hook leaves newer target work.
    pub fn transfer_activity(&self, destination: &Self, character: CharacterId) -> Result<(), ()> {
        if std::ptr::eq(self, destination) {
            return Ok(());
        }
        let mut source = self.0.lock().map_err(|_| ())?;
        let mut target = destination.0.lock().map_err(|_| ())?;
        if let Some(hook) = source.remove(&character) {
            target.insert(character, hook);
        }
        Ok(())
    }

    /// A `NoHook` award leaves an earlier hook in place.
    pub fn mark(&self, hooks: impl IntoIterator<Item = (CharacterId, SoulKillHook)>) {
        if let Ok(mut marked) = self.0.lock() {
            for (character, hook) in hooks {
                if hook != SoulKillHook::NoHook {
                    marked.insert(character, hook);
                }
            }
        }
    }

    pub fn pending_for(&self, character: CharacterId) -> bool {
        self.0
            .lock()
            .is_ok_and(|marked| marked.contains_key(&character))
    }

    /// An eligible open hook stays queued until promotion can be observed.
    pub fn take_change_with(
        &self,
        character: CharacterId,
        promotion: PromotionSnapshot,
        settle_unknown_open: impl FnOnce(u32) -> bool,
    ) -> Result<Option<SoulWindowChange>, ()> {
        let Ok(mut marked) = self.0.lock() else {
            return Ok(None);
        };
        let change = match marked.get(&character).copied() {
            Some(SoulKillHook::OpenWindow { seconds }) => match promotion {
                PromotionSnapshot::Known(promoted) => {
                    Some(SoulWindowChange::Open { seconds, promoted })
                }
                PromotionSnapshot::Unknown if settle_unknown_open(seconds) => None,
                PromotionSnapshot::Unknown => return Err(()),
            },
            Some(SoulKillHook::CloseWindow) => Some(SoulWindowChange::Close),
            Some(SoulKillHook::NoHook) | None => return Ok(None),
        };
        marked.remove(&character);
        Ok(change)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SoulKills {
    pub fn take_change(
        &self,
        character: CharacterId,
        promotion: PromotionSnapshot,
    ) -> Result<Option<SoulWindowChange>, ()> {
        self.take_change_with(character, promotion, |_| false)
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// Applies the Character's pending hook to its live actor at the owner's clock. The
    /// fast cadence needs a known promotion and live Premium.
    pub async fn apply_soul_kills(&self, actor: ExactActorRef, session: GameSessionId) {
        let mut promotion = self
            .states
            .premium_sessions
            .lock()
            .map_or(PromotionSnapshot::Unknown, |sessions| {
                sessions.promotion_snapshot(session)
            });
        loop {
            let (runtime, mut states) = self.runtime_with_spell_states().await;
            let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                return;
            };
            let Ok(character) = CharacterId::from_bytes(*lease.character_id().as_bytes()) else {
                return;
            };
            if !self.states.soul_kills.pending_for(character)
                || states.has_pending_spell_commit(actor, session)
            {
                return;
            }
            // A receipt parked by field damage can be newer than the live
            // state. Keep the hook queued until the lane can install it.
            let Some(lane) = self.spell_lane.try_acquire_unparked() else {
                return;
            };
            let Some(state) = states.get_mut(&runtime, actor, session) else {
                return;
            };
            let now = self.owner_now().get();
            if let Ok(change) =
                self.states
                    .soul_kills
                    .take_change_with(character, promotion, |seconds| {
                        state.resolve_soul_window_open(seconds, None, now)
                    })
            {
                if let Some(change) = change {
                    state.change_soul_window(change, now);
                }
                return;
            }

            // Admission may have missed the snapshot. On a busy read, leave the hook for
            // the next tick. On success, recheck the live binding before taking the hook.
            drop(states);
            drop(runtime);
            drop(lane);
            let Ok(promoted) = self
                .root
                .read_character_promotion(self.character, character)
                .await
            else {
                return;
            };
            promotion = PromotionSnapshot::Known(promoted);
        }
    }
}
