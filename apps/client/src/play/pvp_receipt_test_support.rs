//! Test hooks that backdate PvP receipts on a live `PlayLink`. They live outside
//! `capture_test_support` because integration tests include that file by path.

impl crate::play::PlayLink {
    pub(crate) fn set_pvp_hit_receipt_for_test(&self, at: std::time::Instant) -> Option<()> {
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        mailbox.capture_player_hits.pending.back_mut()?.1 = at;
        Some(())
    }

    pub(crate) fn set_pvp_status_receipt_for_test(&self, at: std::time::Instant) -> Option<()> {
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        *mailbox.properties.party_skull.status_received_at.as_mut()? = at;
        Some(())
    }
}
