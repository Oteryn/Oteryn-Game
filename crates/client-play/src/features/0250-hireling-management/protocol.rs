use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::raw_feature::GatedCommandResult;
use oteryn_client_ui::hireling_management::{self, Intent, wire};

impl Outbox {
    pub(in crate::play) fn hireling_management_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.hireling_management.selected = selected;
        mailbox.hireling_management_refresh_queued = false;
        mailbox.hireling_management_refresh_pending = false;
    }

    pub(in crate::play) fn hireling_management_result(&self, result: &GatedCommandResult) {
        let mut m = lock(&self.0);
        let pending = m.hireling_management.pending;
        let automatic = std::mem::take(&mut m.hireling_management_refresh_pending);
        let panel = &mut m.hireling_management;
        if !hireling_management::apply_result(panel, result) {
            return;
        }
        if pending == Some(wire::Request::List) {
            m.hireling_management_refresh_queued = false;
            if !automatic {
                m.store.purchase = None;
            }
        } else if pending == Some(wire::Request::Projection)
            && !panel.entries.iter().any(|entry| {
                Some(entry.hireling) == panel.identity && entry.position.is_some()
            })
        {
            m.hireling_management_refresh_queued = true;
        }
    }
}

impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn queue_hireling_management_refresh(&mut self) {
        self.hireling_management_refresh_queued |= self.hireling_management.selected
            && self.hireling_management.pending != Some(wire::Request::List);
    }

    pub(in crate::play) fn take_hireling_management_refresh(
        &mut self,
    ) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
        if !self.hireling_management_refresh_queued || self.hireling_management.pending.is_some() {
            return None;
        }
        self.hireling_management_refresh_queued = false;
        let command = hireling_management::request(&mut self.hireling_management, Intent::List)?;
        self.hireling_management_refresh_pending = true;
        Some(command)
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    /// Admits hireling 165 and its management 250, as a server offering both selects them.
    pub fn bevy_hireling_management_selected(&self) {
        self.hireling_initialize(true);
        self.hireling_management_initialize(true);
    }
    pub fn bevy_hireling_result(
        &self,
        response: &oteryn_client_runtime::hireling::HirelingResponse,
    ) {
        self.hireling_result(response);
    }
    /// Applies a hireling management (250) reply through the production reducer.
    pub fn bevy_hireling_management_result(&self, result: &GatedCommandResult) {
        self.hireling_management_result(result);
    }
}
