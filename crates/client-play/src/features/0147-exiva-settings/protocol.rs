use crate::play::{Outbox, mailbox::lock};
impl Outbox {
    /// Refresh after an accepted edit rather than inferring the server-owned list.
    pub(in crate::play) async fn exiva_run(
        &self,
        session: &mut impl crate::play::Stepper,
        payload: &[u8],
    ) -> Result<(), oteryn_session::SessionError> {
        let result = session.exiva(payload).await?;
        if payload != [5] && accepted(&result) && result.payload == [1] {
            let refresh = session.exiva(&[5]).await;
            let mut mailbox = lock(&self.0);
            let panel = &mut mailbox.exiva;
            panel.answered(true);
            panel.saved = true;
            if let [6, name @ ..] = payload {
                panel.added.push(String::from_utf8_lossy(name).into_owned());
            }
            if !refresh
                .as_ref()
                .is_ok_and(|result| accepted(result) && panel.apply(&result.payload))
            {
                panel.list = None;
                panel.error = Some(tr!("Exiva settings saved; refresh the list"));
            }
            // The edit is confirmed. A refresh left without an answer must not settle it again.
            return match refresh {
                Err(oteryn_session::SessionError::LogoutInterrupted { .. }) => Ok(()),
                refresh => refresh.map(|_| ()),
            };
        }
        self.exiva_result(&result);
        Ok(())
    }

    pub(in crate::play) fn exiva_initialize(&self, selected: bool) {
        lock(&self.0).exiva.selected = selected;
    }
    pub(in crate::play) fn exiva_result(&self, result: &oteryn_session::GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        mailbox.exiva.answered(accepted(result));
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
