use crate::play::{PlayLink, mailbox::lock};

#[derive(Debug, Clone, Copy, Default)]
pub(in crate::play) struct Feedback {
    pub(in crate::play) walk: Option<&'static str>,
    pub(in crate::play) action: Option<&'static str>,
}

impl PlayLink {
    pub(in crate::play) fn movement_status(&self) -> Feedback {
        let mailbox = lock(&self.mailbox);
        Feedback {
            walk: oteryn_client_ui::target_move::view::feedback(&mailbox.target_walk),
            action: mailbox.movement_feedback,
        }
    }

    pub fn target_walk_state(&self) -> oteryn_client_ui::target_move::WalkState {
        lock(&self.mailbox).target_walk.clone()
    }
}

impl crate::play::PlayView {
    pub fn target_walk_feedback(&self) -> Option<&'static str> {
        self.movement.walk
    }
}
