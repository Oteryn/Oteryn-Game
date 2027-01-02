//! T079: overview cells and public markers from the same admitted World as exploration.
use super::*;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn cyclopedia_atlas_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> GuildReply {
        self.progression()
            .cyclopedia_atlas_wire(admitted, id, payload)
            .await
    }
}
