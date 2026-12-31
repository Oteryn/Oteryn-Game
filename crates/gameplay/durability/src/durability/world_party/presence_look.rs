//! The party of a sampled player as it is stored, asked before its caller takes a lane.
use super::*;

impl super::super::DurabilityRoot {
    /// The stored party when the stored presence already says what the sample says. `None` leaves
    /// it to [`Self::refresh_sampled_world_party_presence`]: there is something to write, or a
    /// read connection did not answer. Without the lane this may be older than the projection of
    /// a command, so it may only confirm what is projected and never replaces it.
    pub async fn observe_stored_party_presence(
        &self,
        recovery: &super::super::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &super::super::runtime_scope_assignment::NodeIncarnationProof,
        presence: &CurrentPartyPresence,
    ) -> Option<PartySnapshot> {
        if !self.has_read_connections() {
            return None;
        }
        let record = recovery.record_for(self).ok()?;
        self.look_at_party_presence(record, node, presence)
            .await
            .ok()
            .flatten()
    }
}
