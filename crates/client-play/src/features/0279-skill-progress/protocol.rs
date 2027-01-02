//! Native admitted query flow for Skill progress.
use crate::combat_input::PlayCommand;
use crate::play::{Outbox, PlayLink, mailbox::lock};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_input_actions::NormalizedInputEvent;
impl PlayLink {
    pub fn skill_progress_request(&self) {
        self.enqueue_skill_progress(&mut lock(&self.mailbox));
    }

    fn enqueue_skill_progress(&self, mailbox: &mut crate::play::mailbox::Mailbox) {
        let Some(payload) = oteryn_client_ui::skill_progress::request(&mut mailbox.skill_progress)
        else {
            return;
        };
        mailbox.skill_progress_last_request = Some(std::time::Instant::now());
        if self
            .commands
            .send(PlayCommand::Feature(FeatureCommand {
                capability: if mailbox.skill_progress.complete_selected {
                    370
                } else {
                    279
                },
                kind: if mailbox.skill_progress.complete_selected {
                    640
                } else {
                    495
                },
                payload,
            }))
            .is_err()
        {
            mailbox.skill_progress.pending = false;
            mailbox.skill_progress.error = Some(tr!("Session ended"));
        }
    }
    pub fn skill_progress_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::skill_progress::open_key(events) {
            return false;
        }
        self.skill_progress_request();
        lock(&self.mailbox).skill_progress.open = true;
        true
    }
    #[cfg(bevy_shell)]
    pub fn take_skills_widget_open_request(&self) -> bool {
        std::mem::take(&mut lock(&self.mailbox).skill_progress.open)
    }

    pub(in crate::play) fn refresh_skill_progress_if_due(&self) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.shared_frontend {
            return;
        }
        self.poll_locked(&mut mailbox, std::time::Duration::from_secs(5));
    }
    pub fn poll_skill_progress(&self, interval: std::time::Duration) {
        self.poll_locked(&mut lock(&self.mailbox), interval);
    }
    fn poll_locked(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        interval: std::time::Duration,
    ) {
        if mailbox.skill_progress.selected
            && !mailbox.skill_progress.pending
            && mailbox
                .skill_progress_last_request
                .is_none_or(|last| last.elapsed() >= interval)
            && mailbox.take_quiet_read()
        {
            self.enqueue_skill_progress(mailbox);
        }
    }

    pub fn skill_progress_panel(&self) -> oteryn_client_ui::skill_progress::SkillProgressPanel {
        self.refresh_skill_progress_if_due();
        lock(&self.mailbox).skill_progress.clone()
    }
}
impl Outbox {
    pub(in crate::play) fn skill_progress_initialize(&self, selected: bool) {
        lock(&self.0).skill_progress.selected = selected;
    }
    pub(in crate::play) fn skill_display_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.skill_progress.complete_selected = selected;
        mailbox.skill_progress.selected |= selected;
    }
    pub(in crate::play) fn skill_progress_result(
        &self,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let accepted = matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        );
        let mut mailbox = lock(&self.0);
        mailbox.skill_progress_last_request = Some(std::time::Instant::now());
        mailbox.skill_progress.finish(accepted, &result.payload);
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    /// An accepted answer to the skills question.
    pub fn bevy_skill_display_fixture(&self, payload: &[u8]) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.skill_progress.selected = true;
        mailbox.skill_progress.complete_selected = true;
        mailbox.skill_progress.finish(true, payload);
    }
}
