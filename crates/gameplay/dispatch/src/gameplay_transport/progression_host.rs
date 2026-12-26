//! Gives `oteryn-gameplay-dispatch-progression` the owners it needs.
use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
use super::connection::{AdmittedSession, UseCommand};
use super::guild_intent::GuildReply;
use super::session_ingress::UseReceipt;
use crate::domain::premium::PremiumGate;
use crate::foundation::{CommandRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_progression::gameplay_transport::host::{
    ProgressionHost, ProgressionOwner,
};
use oteryn_protocol_oteryn::charm_progression::catalogue::Page;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use tokio::sync::Mutex;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn progression(&self) -> ProgressionOwner<'_, 'a, 'f, 's, Self> {
        ProgressionOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl ProgressionHost for ComposedFreshAdmission<'_, '_, '_> {
    fn spell_states(&self) -> &Mutex<ChannelSpellStates> {
        &self.states.spell_states
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    fn bind_use_receipt(
        &self,
        command: CommandRef,
        wire: &[u8],
        receipt: UseReceipt,
    ) -> Option<()> {
        self.states
            .command_ingress
            .bind_use_receipt(command, wire, receipt)
    }

    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool {
        ComposedFreshAdmission::bind_use_receipt_owner(self, command, receipt)
    }

    fn clear_unissued_imbuement(&self, command: CommandRef, binding: [u8; 32]) {
        self.states
            .command_ingress
            .clear_unissued_imbuement(command, binding);
    }

    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        ComposedFreshAdmission::complete_consumable(self, command, disposition);
    }

    fn complete_reconciled(
        &self,
        command: CommandRef,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        self.states
            .command_ingress
            .complete_reconciled(command, rejected, payload)
    }

    async fn echo_warden_bestiary_page(&self, admitted: AdmittedSession, page: Page) -> GuildReply {
        ComposedFreshAdmission::echo_warden_bestiary_page(self, admitted, page).await
    }
}
