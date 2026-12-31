//! Whether the World's PvP sweep has a row to change, asked before its caller takes a lane.
use super::super::DurabilityRoot;
use super::super::character_authority::ReconciledCharacterAuthority;
use super::super::pvp_expiry::EXPIRED_PVP_ROWS;
use super::super::runtime_scope_assignment::NodeIncarnationProof;
use crate::foundation::RuntimeScopeRefV1;

impl DurabilityRoot {
    /// False only when a read connection saw nothing expired for the current owner of the scope.
    /// A root without read connections, a lost scope and a failed read all leave it to the sweep.
    pub async fn may_have_expired_pvp(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> bool {
        let Ok(record) = recovery.record_for(self) else {
            return true;
        };
        if !self.has_read_connections() {
            return true;
        }
        self.finds_scope_work(record, node, scope, generation, EXPIRED_PVP_ROWS)
            .await
            .unwrap_or(true)
    }
}
