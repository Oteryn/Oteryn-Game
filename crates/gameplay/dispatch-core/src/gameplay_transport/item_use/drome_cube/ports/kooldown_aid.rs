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

impl AdmissionOwners<'_, '_, '_> {
    pub async fn current_kooldown_aid_receipt(
        &self,
        retry: &AdmissionRetryBudget<'_>,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        command: CommandRef,
        wire: &[u8],
    ) -> Result<bool, ItemUseError> {
        retry_cube_read(retry, "kooldown_aid_current_receipt", || {
            self.root.read_current_kooldown_aid_receipt(
                self.character,
                self.holder,
                fence,
                command,
                wire.to_vec(),
            )
        })
        .await
    }
}
