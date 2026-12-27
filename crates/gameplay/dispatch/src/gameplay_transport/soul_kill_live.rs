//! VITALS-SOUL-1: install a settled kill's soul hook into the killer's live actor.
//!
//! The kill settlement records the `SoulKillHook` of each committed XP award (applied
//! experience against the level before the award). The actor's own vitals cadence then opens,
//! replaces or closes its soul window (Canary `Player::onGainExperience` adding
//! `CONDITION_SOUL`). The last hook of a Character wins, as sequential kills would leave it.

use oteryn_gameplay_characters::soul::{AppliedKillSoulFacts, SoulKillHook, soul_kill_participant};

#[cfg(test)]
#[allow(unused_imports)]
use super::promotion_login::PromotionSnapshot;
use crate::domain::CharacterId;
use crate::durability::character_progression::ExperienceCommitOutcome;
#[cfg(test)]
#[allow(unused_imports)]
use crate::spell::soul_window::SoulWindowChange;

#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::soul_kill_live::SoulKills;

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
