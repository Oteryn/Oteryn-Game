use crate::play::{
    Outbox,
    mailbox::{Mailbox, lock},
};
#[cfg(bevy_shell)]
use crate::play::{PlayLink, feature_local_text_messages::view::NoticeKind};
use oteryn_session::{CommandStatus, GatedCommandResult, SessionEvent};

#[derive(Debug, Clone, Copy, Default)]
pub(in crate::play) struct PendingMount {
    requested: bool,
    sent: bool,
    accepted: bool,
    motion_seen: bool,
}

impl Outbox {
    pub(in crate::play) fn actor_motion_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.motion_selected = selected;
        mailbox.mount_pending = None;
    }

    pub(in crate::play) fn feature_sent(&self, capability: u32) {
        if capability != 502 {
            return;
        }
        if let Some(pending) = &mut lock(&self.0).mount_pending {
            pending.sent = true;
        }
    }

    pub(in crate::play) fn mount_result(&self, result: &GatedCommandResult, detailed: bool) {
        use oteryn_session::refusal_detail::{RefusalDetail, split_command_refusal_detail};
        let status = if result.status == CommandStatus::Accepted && !result.payload.is_empty() {
            CommandStatus::Rejected
        } else {
            result.status
        };
        let detail = if detailed
            && matches!(
                result.status,
                CommandStatus::Rejected | CommandStatus::DuplicateReplay
            ) {
            split_command_refusal_detail(&result.payload)
                .ok()
                .and_then(|(body, detail)| detail.filter(|_| body.is_empty()))
        } else {
            None
        };
        let mut mailbox = lock(&self.0);
        if let Some(pending) = mailbox.mount_pending {
            mailbox.mount_pending = (status == CommandStatus::Accepted
                && !pending.motion_seen
                && mailbox.riding() != Some(pending.requested))
            .then_some(PendingMount {
                accepted: true,
                ..pending
            });
            if detail == Some(RefusalDetail::NoUsableMount)
                && mailbox.properties.appearance.selected
            {
                #[cfg(bevy_shell)]
                if !mailbox.properties.appearance.open {
                    use crate::play::feature_0199_cyclopedia_character::input::Window;
                    mailbox.cyclopedia_openings.begin(Window::Outfit);
                }
                mailbox.properties.appearance.open = true;
            } else {
                #[cfg(bevy_shell)]
                if status == CommandStatus::Rejected || detail.is_some() {
                    let text =
                        detail.map_or("Sorry, not possible.", RefusalDetail::reference_message);
                    mailbox.window_notice(
                        NoticeKind::System,
                        oteryn_client_ui::localization::tr(text).into(),
                    );
                }
            }
        }
    }
}

impl Mailbox {
    fn riding(&self) -> Option<bool> {
        if !self.motion_selected {
            return None;
        }
        Some(self.bar_actions.own_actor?.motion?.mount_look_type != 0)
    }

    pub(in crate::play) fn mount_actor_published(&mut self, events: &[SessionEvent]) {
        let Some(pending) = self.mount_pending.as_mut().filter(|pending| pending.sent) else {
            return;
        };
        let Some(own) = self.bar_actions.own_actor else {
            return;
        };
        // Publish also projects the cached actor on idle turns. Only fresh own-actor
        // motion carried by the visibility stream can finish the command.
        if events.iter().any(|event| match event {
            SessionEvent::WorldSpatialEntities(delta) => delta
                .value
                .enter
                .iter()
                .chain(&delta.value.update)
                .any(|actor| actor.entity == own.entity && actor.motion.is_some()),
            SessionEvent::GatedSnapshotReplaced(snapshot) => {
                snapshot.value.domain_id == 1 && own.motion.is_some()
            }
            _ => false,
        }) {
            pending.motion_seen = true;
            if pending.accepted {
                self.mount_pending = None;
            }
        }
    }
}

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn riding(&self) -> Option<bool> {
        lock(&self.mailbox).riding()
    }

    pub(crate) fn mount_request(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.properties.appearance.committed_riding = None;
        self.mount_request_to(&mut mailbox, None);
    }

    pub(crate) fn apply_committed_riding(&self) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(desired) = mailbox.properties.appearance.committed_riding
            && self.mount_request_to(&mut mailbox, Some(desired))
        {
            mailbox.properties.appearance.committed_riding = None;
        }
    }

    fn mount_request_to(&self, mailbox: &mut Mailbox, desired: Option<bool>) -> bool {
        if mailbox.mount_pending.is_some() || mailbox.world_input_blocked() {
            return false;
        }
        let Some(riding) = mailbox.riding() else {
            return false;
        };
        let next = desired.unwrap_or(!riding);
        if next == riding {
            return true;
        }
        let riding = next;
        if let Some(command) =
            oteryn_client_ui::actor_motion::mount_command(mailbox.motion_selected, riding)
        {
            mailbox.mount_pending = self
                .commands
                .send(crate::combat_input::PlayCommand::Feature(command))
                .is_ok()
                .then_some(PendingMount {
                    requested: riding,
                    ..Default::default()
                });
        }
        mailbox.mount_pending.is_some()
    }

    pub(crate) fn mount_input(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
    ) -> bool {
        if !oteryn_client_ui::actor_motion::mount_key(events) {
            return false;
        }
        self.mount_request();
        true
    }
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_mount_test_actor(&self, actor: oteryn_session::WorldSpatialEntity) {
        self.actor_motion_initialize(true);
        self.hotkey_own_actor(Some(actor));
    }
}

#[cfg(all(test, bevy_shell))]
#[path = "tests.rs"]
mod tests;
