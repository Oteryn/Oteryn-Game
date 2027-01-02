use crate::combat_input::PlayCommand;
use crate::play::{Outbox, PlayLink, mailbox::lock};
use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};
use oteryn_client_ui::tutorial_notices::GuideProgress;
use oteryn_session::cyclopedia_character::{self as wire, guide};

impl Outbox {
    pub(in crate::play) fn guide_initialize(&self, selected: bool) {
        lock(&self.0).notices.guide = GuideProgress {
            selected,
            ..Default::default()
        };
    }

    pub(in crate::play) fn guide_reply(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) {
        let Some(mark) = guide::decode_request(&command.payload) else {
            return;
        };
        let mut m = lock(&self.0);
        let progress = &mut m.notices.guide;
        if !progress.selected
            || (mark == 0 && !progress.loading)
            || (mark != 0 && progress.pending & mark != mark)
        {
            return;
        }
        if mark == 0 {
            progress.loading = false;
        } else {
            progress.pending &= !mark;
        }
        if matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) && let Some(reply) = guide::Progress::decode(&result.payload)
            && reply.read & mark == mark
        {
            progress.unlocked = reply.unlocked;
            progress.read = reply.read;
            if mark == 0 {
                progress.failed = false;
            }
        } else {
            progress.failed = true;
        }
    }
}

impl PlayLink {
    pub fn guide_request(&self, mark: u16) {
        let mut m = lock(&self.mailbox);
        if !m.notices.open || m.world_input_blocked() {
            return;
        }
        let progress = &mut m.notices.guide;
        if !progress.selected
            || progress.loading
            || (mark != 0
                && (mark & !progress.unlocked != 0
                    || mark & (progress.pending | progress.read) != 0))
        {
            return;
        }
        let Some(payload) = guide::request(mark) else {
            return;
        };
        let command = FeatureCommand {
            capability: wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            kind: wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            payload,
        };
        if self.commands.send(PlayCommand::Feature(command)).is_ok() {
            if mark == 0 {
                progress.loading = true;
                progress.failed = false;
            }
            progress.pending |= mark;
        } else {
            progress.failed = true;
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    /// The server's answer to the last reading request: what is open and what was read.
    pub fn bevy_guide_progress(&self, unlocked: u16, read: u16) {
        lock(&self.0).notices.guide = GuideProgress {
            selected: true,
            unlocked,
            read,
            ..Default::default()
        };
    }
}

#[cfg(test)]
#[path = "guide_progress_tests.rs"]
mod tests;
