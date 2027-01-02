use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::daily_reward::DailyRewardResponse;
impl Outbox {
    pub(in crate::play) fn daily_reward_details_result(
        &self,
        response: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        oteryn_client_ui::daily_reward::apply_details(&mut lock(&self.0).daily_reward, response);
    }

    pub(in crate::play) fn daily_reward_initialize(&self, selected: bool, access_selected: bool) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.daily_reward;
        if panel.access_selected || access_selected {
            panel.access = None;
            panel.wall = None;
            panel.details = None;
            panel.pending = false;
            panel.details_pending = false;
            panel.details_attempted = false;
            panel.claim_receipts = Default::default();
            panel.feedback = None;
        }
        panel.selected = selected;
        panel.access_selected = access_selected;
    }
    pub(in crate::play) fn daily_reward_result(&self, response: &DailyRewardResponse) {
        oteryn_client_ui::daily_reward::apply_result(&mut lock(&self.0).daily_reward, response);
    }
}

#[path = "returner_exchange.rs"]
pub(super) mod returner_exchange;

impl crate::play::mailbox::Mailbox {
    fn apply_returner_reply(
        &mut self,
        kind: u32,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        if oteryn_client_ui::daily_reward::apply_returner(&mut self.daily_reward, kind, result)
            .is_some()
        {
            let text = tr!("Returner reward available");
            #[cfg(bevy_shell)]
            self.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                text.into(),
            );
            let received = crate::play::feature_0007_chat::view::clock::local_seconds();
            self.chat.console.push_notice(
                oteryn_client_ui::chat::NoticeClass::Event,
                text,
                received,
            );
        }
    }
}

impl Outbox {
    pub(in crate::play) fn register_initial_returner(
        &self,
    ) -> Option<crate::play::mailbox::logout::ExchangeId> {
        let mut mailbox = lock(&self.0);
        let request = returner_exchange::ReturnerExchange::prepare(&mut mailbox, false, true)?;
        mailbox.register_exchange_locked(true, request)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn daily_reward_returner_result(
        &self,
        kind: u32,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        assert!(self.settle_fixture_feature(
            |command| command.capability == 182 && command.kind == kind,
            result
        ));
    }
}

#[cfg(all(any(test, feature = "test-support", feature = "live-ui"), bevy_shell))]
impl Outbox {
    pub fn bevy_reward_wall(&self, panel: oteryn_client_ui::daily_reward::DailyRewardPanel) {
        lock(&self.0).daily_reward = panel;
    }
}
