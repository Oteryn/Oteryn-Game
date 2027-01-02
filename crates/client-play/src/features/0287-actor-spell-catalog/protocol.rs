use crate::play::{Outbox, mailbox::lock};
use oteryn_session::{GatedSnapshot, SessionError, SessionEvent};
impl Outbox {
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn spell_catalog_initialize(
        &self,
        selected: bool,
        payload: Option<Vec<u8>>,
    ) -> Result<(), SessionError> {
        self.spell_catalog_initialize_for_session(selected, true, false, payload)
    }

    pub(in crate::play) fn spell_catalog_initialize_for_session(
        &self,
        selected: bool,
        direction_selected: bool,
        target_or_direction_selected: bool,
        payload: Option<Vec<u8>>,
    ) -> Result<(), SessionError> {
        let mut panel = oteryn_client_ui::spell_catalog::Panel {
            selected,
            direction_selected: selected && direction_selected,
            target_or_direction_selected: selected && target_or_direction_selected,
            ..Default::default()
        };
        if selected {
            let row = GatedSnapshot {
                domain_id: 100,
                snapshot_type: 1,
                revision: 1,
                payload: payload.ok_or(SessionError::MissingDomain(100))?,
            };
            oteryn_client_ui::spell_catalog::protocol::apply(
                &mut panel,
                oteryn_session::spell_catalog::decode_snapshot(
                    &row,
                    direction_selected,
                    target_or_direction_selected,
                )?,
            );
        }
        let mut mailbox = lock(&self.0);
        use crate::play::activity_scope::PanelRead;
        panel.open = mailbox.panel_read_pending(PanelRead::SpellCatalogue)
            && mailbox.spell_catalog.open;
        mailbox.spell_catalog = panel;
        Ok(())
    }
}
pub(in crate::play) fn reduce(
    mailbox: &mut crate::play::mailbox::Mailbox,
    events: &[SessionEvent],
) {
    for event in events {
        if let Some(Ok(catalog)) = oteryn_client_runtime::spell_catalog::replacement(
            event,
            mailbox.spell_catalog.direction_selected,
            mailbox.spell_catalog.target_or_direction_selected,
        ) {
            oteryn_client_ui::spell_catalog::protocol::apply(&mut mailbox.spell_catalog, catalog);
        }
    }
}

/// Uses the production decoder/initializer for shared frontend caller tests only.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub fn bevy_catalog_fixture(outbox: &Outbox, payload: Vec<u8>) -> Result<(), SessionError> {
    outbox.spell_catalog_initialize(true, Some(payload))
}
