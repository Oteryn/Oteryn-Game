use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::raw_feature::GatedCommandResult;
impl Outbox {
    pub(in crate::play) fn boss_encounter_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.boss_encounter = oteryn_client_ui::boss_encounter::BossEncounterPanel {
            selected,
            ..Default::default()
        };
        mailbox.boss_capture = Default::default();
        mailbox.boss_encounter_shutdown = false;
    }
    pub(in crate::play) fn boss_encounter_result(&self, response: &GatedCommandResult) {
        let pity_selected = {
            let mut mailbox = lock(&self.0);
            if mailbox.boss_capture.receive(response) {
                mailbox.boss_encounter.pending = false;
                return;
            }
            mailbox.boss_difficulty.pity_selected
        };
        if matches!(
            response.status,
            oteryn_client_runtime::CommandStatus::Accepted
                | oteryn_client_runtime::CommandStatus::DuplicateReplay
        ) && let Some((oteryn_client_runtime::boss_difficulty::Reply::Window { .. }, _)) =
            oteryn_client_ui::boss_difficulty_pity::decode(pity_selected, &response.payload)
        {
            self.boss_difficulty_result(response);
            let mut mailbox = lock(&self.0);
            mailbox.boss_encounter.pending = false;
            mailbox.boss_difficulty.open = true;
            return;
        }
        let mut mailbox = lock(&self.0);
        oteryn_client_ui::boss_encounter::apply_result(&mut mailbox.boss_encounter, response);
    }
}

impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn boss_encounter_end(&mut self) {
        self.boss_encounter = oteryn_client_ui::boss_encounter::BossEncounterPanel {
            feedback: Some(tr!("The session has ended")),
            ..Default::default()
        };
        self.boss_capture = Default::default();
        self.boss_encounter_shutdown = true;
    }
}

/// Decode this feature's committed scope receipt before the shared mailbox invalidates
/// origin controls and applies the fresh destination's native world presentation.
pub(in crate::play) fn activity_scope_receipt(
    events: &[oteryn_session::SessionEvent],
) -> Option<oteryn_session::activity_scope::ActivityScopeSnapshot> {
    use oteryn_session::SessionEvent;
    use oteryn_session::activity_scope::{STATE_DOMAIN_ACTIVITY_SCOPE, decode_activity_scope};
    events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::GatedSnapshotReplaced(delta)
                if delta.value.domain_id == STATE_DOMAIN_ACTIVITY_SCOPE =>
            {
                decode_activity_scope(&delta.value.payload).ok()
            }
            _ => None,
        })
        .next_back()
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_bosstiary_initialize(&self) {
        self.boss_encounter_initialize(true);
    }
    pub(crate) fn bevy_bosstiary_result(&self, result: &GatedCommandResult) {
        self.boss_encounter_result(result);
    }
}
