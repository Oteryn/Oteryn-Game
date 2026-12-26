//! Core part of `gameplay_transport::item_use::drome_cube::ports::kooldown_aid`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::*;

const RESET_TEXT: &str = "Your spells are no longer on cooldown.";

impl AdmissionOwners<'_, '_, '_> {
    pub fn kooldown_aid_notice(&self, session: GameSessionId) {
        self.states.tutorial_sessions.notice(
            session,
            oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(RESET_TEXT.into()),
        );
    }
}
