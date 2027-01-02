//! Movement acknowledgements never predict a position; spatial deltas remain authoritative.
use crate::play::{Outbox, Stepper, mailbox::lock};
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
use oteryn_session::{ActorPosition, SessionError};
/// The facing a turn asks for; only the four straight ones exist.
pub(super) fn faced(direction: oteryn_session::StepDirection) -> Option<crate::input::StepDir> {
    use crate::input::StepDir;
    use oteryn_session::StepDirection;
    match direction {
        StepDirection::North => Some(StepDir::North),
        StepDirection::East => Some(StepDir::East),
        StepDirection::South => Some(StepDir::South),
        StepDirection::West => Some(StepDir::West),
        _ => None,
    }
}
impl Outbox {
    pub(in crate::play) fn target_move_initialize(&self, selected: bool) {
        lock(&self.0).target_move_selected = selected;
    }
    pub(in crate::play) fn target_move_result(
        &self,
        request: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
        response: &ServerMechanicResponse,
    ) {
        use oteryn_session::target_move::TargetMoveIntent;
        let intent = oteryn_session::target_move::decode_target_move_intent(&request.payload);
        let mut mailbox = lock(&self.0);
        if matches!(
            response.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) && response.payload == [8, 1]
            && let Ok(TargetMoveIntent::Turn(direction)) = intent
        {
            let Some(facing) = faced(direction) else {
                return;
            };
            mailbox.movement_turn = Some(facing);
        }
        mailbox.movement_feedback = Some(match (response.status, response.payload.as_slice()) {
            (CommandStatus::Accepted | CommandStatus::DuplicateReplay, [8, 1]) => {
                tr!("Movement accepted")
            }
            (CommandStatus::Accepted | CommandStatus::DuplicateReplay, [8, 2]) => tr!("No route"),
            (_, [8, 3]) | (CommandStatus::Rejected, _) => tr!("Movement refused"),
            _ => tr!("Invalid movement result"),
        });
        // The player asked to follow somebody and stands still: the reason has to be on screen.
        #[cfg(bevy_shell)]
        if matches!(intent, Ok(TargetMoveIntent::Follow(_))) {
            let refusal = match (response.status, response.payload.as_slice()) {
                (CommandStatus::Accepted | CommandStatus::DuplicateReplay, [8, 1]) => return,
                (CommandStatus::Accepted | CommandStatus::DuplicateReplay, [8, 2]) => {
                    tr!("There is no way.")
                }
                _ => tr!("Movement refused"),
            };
            mailbox.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                refusal.into(),
            );
        }
    }
}
impl crate::play::PlayLink {
    #[must_use]
    pub fn movement_feedback(&self) -> Option<&'static str> {
        lock(&self.mailbox).movement_feedback
    }
}

impl crate::play::PlayView {
    pub(in crate::play) fn apply_target_turn(
        &mut self,
        link: &crate::play::PlayLink,
    ) -> Result<(), oteryn_renderer::BatchError> {
        if let Some(facing) = lock(&link.mailbox).movement_turn.take() {
            self.steps.turn = Some(facing);
        }
        // A turn answered in the middle of a step shows when the step ends.
        if !self.own_walking(std::time::Instant::now())
            && let Some(facing) = self.steps.turn.take()
        {
            self.facing = facing;
            self.scene.set_facing(facing)?;
        }
        Ok(())
    }
}
impl Outbox {
    pub(in crate::play) fn target_walk_initialize(&self, selected: bool) {
        lock(&self.0).target_walk = oteryn_client_ui::target_move::WalkState {
            selected,
            ..Default::default()
        };
    }

    /// A use or move walks to its object on the server and replaces the click walk.
    pub(in crate::play) fn target_walk_replaced(&self) {
        oteryn_client_ui::target_move::cancel(&mut lock(&self.0).target_walk);
    }

    pub(in crate::play) async fn target_walk_run(
        &self,
        session: &mut impl Stepper,
        position: ActorPosition,
    ) -> Result<(), SessionError> {
        let position = lock(&self.0).wire_position(position);
        let response = session.target_walk(position).await?;
        let mut mailbox = lock(&self.0);
        oteryn_client_ui::target_move::apply(&mut mailbox.target_walk, response);
        // The character stays where it stands: the player reads why, in Tibia's words.
        #[cfg(bevy_shell)]
        if mailbox.target_walk.goal.is_none() {
            use oteryn_client_ui::target_move::{WalkDisposition, WalkResponse};
            let why = match response {
                WalkResponse {
                    status: CommandStatus::Accepted | CommandStatus::DuplicateReplay,
                    disposition: Some(WalkDisposition::Accepted),
                    ..
                } => None,
                WalkResponse {
                    status: CommandStatus::Accepted | CommandStatus::DuplicateReplay,
                    disposition: Some(WalkDisposition::NoPath),
                    ..
                } => Some(tr!("There is no way.")),
                _ => Some(tr!("Sorry, not possible.")),
            };
            if let Some(why) = why {
                mailbox.window_notice(
                    crate::play::feature_local_text_messages::view::NoticeKind::System,
                    why.into(),
                );
            }
        }
        Ok(())
    }
}
