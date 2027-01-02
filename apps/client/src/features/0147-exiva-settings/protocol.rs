use crate::play::{Outbox, mailbox::lock};
impl Outbox {
    /// Refresh after an accepted edit rather than inferring the server-owned list.
    pub(in crate::play) async fn exiva_run(
        &self,
        session: &mut impl crate::play::Stepper,
        payload: &[u8],
    ) -> Result<(), oteryn_session::SessionError> {
        let result = session.exiva(payload).await?;
        if !matches!(payload, [5] | [7]) && accepted(&result) && result.payload == [1] {
            let tag = if matches!(payload.first(), Some(3 | 4 | 8 | 9)) {
                7
            } else {
                5
            };
            let refresh = session.exiva(&[tag]).await;
            let mut mailbox = lock(&self.0);
            let panel = &mut mailbox.exiva;
            panel.pending = false;
            if !refresh
                .as_ref()
                .is_ok_and(|result| accepted(result) && panel.apply(&result.payload))
            {
                panel.list = None;
                panel.error = Some("Exiva settings saved; refresh the list");
            }
            return refresh.map(|_| ());
        }
        self.exiva_result(&result);
        Ok(())
    }

    pub(in crate::play) fn exiva_initialize(&self, selected: bool) {
        lock(&self.0).exiva.selected = selected;
    }
    pub(in crate::play) fn exiva_result(&self, result: &oteryn_session::GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        mailbox.exiva.pending = false;
        if accepted(result) {
            mailbox.exiva.apply(&result.payload);
        } else {
            mailbox.exiva.error = Some(tr!("Exiva request refused; refresh the list"));
        }
    }
}

fn accepted(result: &oteryn_session::GatedCommandResult) -> bool {
    matches!(
        result.status,
        oteryn_session::CommandStatus::Accepted | oteryn_session::CommandStatus::DuplicateReplay
    )
}
