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
            panel.answered(true);
            panel.saved = true;
            if let [6, name @ ..] = payload {
                panel.added.push(String::from_utf8_lossy(name).into_owned());
            }
            if !refresh
                .as_ref()
                .is_ok_and(|result| accepted(result) && panel.apply(&result.payload))
            {
                if tag == 5 {
                    panel.list = None;
                }
                panel.error = Some(tr!("Exiva settings saved; refresh the list"));
            }
            // The edit is confirmed. A refresh left without an answer must not settle it again.
            return match refresh {
                Err(oteryn_session::SessionError::LogoutInterrupted { .. }) => Ok(()),
                refresh => refresh.map(|_| ()),
            };
        }
        self.exiva_result(&result);
        if payload == [5] && accepted(&result) {
            return self.exiva_guilds(session).await;
        }
        Ok(())
    }

    /// The window shows the allowed guilds beside the players. A server without that list refuses,
    /// and the window goes on without it.
    async fn exiva_guilds(
        &self,
        session: &mut impl crate::play::Stepper,
    ) -> Result<(), oteryn_session::SessionError> {
        let result = match session.exiva(&[7]).await {
            Err(oteryn_session::SessionError::LogoutInterrupted { .. }) => return Ok(()),
            result => result?,
        };
        if accepted(&result) && result.payload.first() == Some(&3) {
            lock(&self.0).exiva.apply(&result.payload);
        }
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
