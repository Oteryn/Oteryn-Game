//! VITALS-SOUL-1: install a settled kill's soul hook into the killer's live actor.
//!
//! The kill settlement records the `SoulKillHook` of each committed XP award (applied
//! experience against the level before the award). The actor's own vitals cadence then opens,
//! replaces or closes its soul window (Canary `Player::onGainExperience` adding
//! `CONDITION_SOUL`). The last hook of a Character wins, as sequential kills would leave it.
use std::collections::BTreeMap;
use std::sync::Mutex;

use oteryn_gameplay_characters::soul::{AppliedKillSoulFacts, SoulKillHook, soul_kill_participant};

use super::ComposedFreshAdmission;
use super::promotion_login::PromotionSnapshot;
use crate::domain::CharacterId;
use crate::durability::character_progression::ExperienceCommitOutcome;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::spell::soul_window::SoulWindowChange;

/// The latest unapplied soul hook of each Character.
#[derive(Default)]
pub struct SoulKills(Mutex<BTreeMap<CharacterId, SoulKillHook>>);

impl SoulKills {
    /// The current owner's last unapplied hook follows its Character. Publishing
    /// kill effects and transferring them are serialized by the same scope lane
    /// and Character revision; retry with no source hook leaves newer target work.
    pub(super) fn transfer_activity(
        &self,
        destination: &Self,
        character: CharacterId,
    ) -> Result<(), ()> {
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
    pub(super) fn mark(&self, hooks: impl IntoIterator<Item = (CharacterId, SoulKillHook)>) {
        if let Ok(mut marked) = self.0.lock() {
            for (character, hook) in hooks {
                if hook != SoulKillHook::NoHook {
                    marked.insert(character, hook);
                }
            }
        }
    }

    fn pending_for(&self, character: CharacterId) -> bool {
        self.0
            .lock()
            .is_ok_and(|marked| marked.contains_key(&character))
    }

    /// An eligible open hook stays queued until promotion can be observed.
    fn take_change_with(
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

/// The hook of a newly committed award. A replayed award already opened its window.
pub(super) fn soul_hook(outcome: &ExperienceCommitOutcome) -> Option<(CharacterId, SoulKillHook)> {
    let ExperienceCommitOutcome::Committed(award) = outcome else {
        return None;
    };
    kill_hook(
        award.character_id,
        award.level_before,
        award.experience_awarded.get(),
    )
}

/// The hook of a kill that gave `amount` to a Character of `level`.
pub(super) fn kill_hook(
    character: CharacterId,
    level: u32,
    amount: i64,
) -> Option<(CharacterId, SoulKillHook)> {
    let facts = AppliedKillSoulFacts::new(level, amount).ok()?;
    Some((character, soul_kill_participant(facts).hook()))
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Applies the Character's pending hook to its live actor at the owner's clock. The
    /// fast cadence needs a known promotion and live Premium.
    pub(super) async fn apply_soul_kills(&self, actor: ExactActorRef, session: GameSessionId) {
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
impl SoulKills {
    fn take_change(
        &self,
        character: CharacterId,
        promotion: PromotionSnapshot,
    ) -> Result<Option<SoulWindowChange>, ()> {
        self.take_change_with(character, promotion, |_| false)
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn id(last: u8) -> CharacterId {
        let mut bytes = [0x11; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes[15] = last;
        CharacterId::from_bytes(bytes).expect("UUIDv7")
    }

    #[test]
    fn the_last_hook_wins_and_no_hook_keeps_the_earlier_one() {
        let kills = SoulKills::default();
        let open = SoulKillHook::OpenWindow { seconds: 240 };
        kills.mark([
            (id(1), open),
            (id(1), SoulKillHook::NoHook),
            (id(2), open),
            (id(2), SoulKillHook::CloseWindow),
        ]);
        assert_eq!(
            kills.take_change(id(1), PromotionSnapshot::Unknown),
            Err(())
        );
        let promoted = PromotionSnapshot::Known(true);
        assert_eq!(
            kills.take_change(id(1), promoted),
            Ok(Some(SoulWindowChange::Open {
                seconds: 240,
                promoted: true,
            }))
        );
        assert_eq!(
            kills.take_change(id(2), PromotionSnapshot::Unknown),
            Ok(Some(SoulWindowChange::Close))
        );
        assert_eq!(kills.take_change(id(1), promoted), Ok(None));
    }

    #[test]
    fn activity_soul_hook_moves_once_and_retry_cannot_reapply_an_older_award() -> Result<(), String>
    {
        let source = SoulKills::default();
        let destination = SoulKills::default();
        let open = SoulKillHook::OpenWindow { seconds: 240 };
        source.mark([(id(1), open), (id(2), SoulKillHook::CloseWindow)]);
        destination.mark([(id(1), SoulKillHook::CloseWindow)]);
        source
            .transfer_activity(&destination, id(1))
            .map_err(|_| "move soul hook")?;
        let unpromoted = PromotionSnapshot::Known(false);
        assert_eq!(source.take_change(id(1), unpromoted), Ok(None));
        assert_eq!(
            source.take_change(id(2), unpromoted),
            Ok(Some(SoulWindowChange::Close))
        );
        assert_eq!(
            destination.take_change(id(1), unpromoted),
            Ok(Some(SoulWindowChange::Open {
                seconds: 240,
                promoted: false,
            }))
        );
        source
            .transfer_activity(&destination, id(1))
            .map_err(|_| "retry consumed hook")?;
        assert_eq!(destination.take_change(id(1), unpromoted), Ok(None));
        destination.mark([(id(1), SoulKillHook::CloseWindow)]);
        source
            .transfer_activity(&destination, id(1))
            .map_err(|_| "retry after newer award")?;
        assert_eq!(
            destination.take_change(id(1), unpromoted),
            Ok(Some(SoulWindowChange::Close))
        );
        Ok(())
    }
}
