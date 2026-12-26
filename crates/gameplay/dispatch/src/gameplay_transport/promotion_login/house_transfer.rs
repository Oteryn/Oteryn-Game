//! The existing Premium registration owner carries its own data after a native handoff.
#[cfg(test)]
#[allow(unused_imports)]
use super::{GameSessionId, PremiumSessions};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::expect_used, reason = "native session identity fixtures")]
    use super::super::PromotionSnapshot;
    use super::*;

    fn session(n: u8) -> GameSessionId {
        GameSessionId::decode(&[1, 0, 0, 0, 0, n, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, n])
            .expect("session")
    }

    #[test]
    fn house_transfer_keeps_premium_registration_and_promotion_through_late_release() {
        let mut owner = PremiumSessions::default();
        owner.admit([1; 16], session(1));
        assert!(owner.restore_promotion_snapshot([1; 16], session(1), true, true));
        assert!(owner.transfer_session([1; 16], session(1), session(2)));
        assert_eq!(owner.account_of(session(1)), None);
        assert_eq!(owner.account_of(session(2)), Some([1; 16]));
        assert_eq!(
            owner.promotion_snapshot(session(2)),
            PromotionSnapshot::Known(true)
        );
        assert_eq!(owner.1.get(&session(2)), Some(&true));
        assert!(!owner.release([1; 16], session(1)));
        assert!(owner.transfer_session([1; 16], session(1), session(2)));
        assert!(owner.release([1; 16], session(2)));
    }

    #[test]
    fn house_transfer_cannot_move_another_accounts_registration_or_conflicting_snapshot() {
        let mut owner = PremiumSessions::default();
        owner.admit([1; 16], session(1));
        owner.admit([2; 16], session(2));
        assert_eq!(
            owner.promotion_snapshot(session(1)),
            PromotionSnapshot::Unknown
        );
        assert!(!owner.transfer_session([1; 16], session(1), session(2)));
        assert_eq!(owner.account_of(session(1)), Some([1; 16]));
        assert_eq!(owner.account_of(session(2)), Some([2; 16]));
        owner.admit([1; 16], session(3));
        assert!(owner.restore_promotion_snapshot([1; 16], session(1), true, true));
        assert!(owner.restore_promotion_snapshot([1; 16], session(3), false, false));
        assert!(!owner.transfer_session([1; 16], session(1), session(3)));
        assert_eq!(
            owner.promotion_snapshot(session(1)),
            PromotionSnapshot::Known(true)
        );
        assert_eq!(
            owner.promotion_snapshot(session(3)),
            PromotionSnapshot::Known(false)
        );
    }
}
