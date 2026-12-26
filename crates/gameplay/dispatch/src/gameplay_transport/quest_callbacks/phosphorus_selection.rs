//! Compose a W21 Start with the literal authenticated quest lever.
use super::ComposedFreshAdmission;
use crate::gameplay_transport::connection::AdmittedSession;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_selected_phosphorus_lever(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        context: [u8; 16],
        difficulty: u16,
    ) -> Option<bool> {
        self.quests()
            .use_selected_phosphorus_lever(admitted, command_id, context, difficulty)
            .await
    }
}
