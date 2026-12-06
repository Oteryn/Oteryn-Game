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

impl Outbox {
    pub(in crate::play) fn returner_initial_request(
        &self,
    ) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
        oteryn_client_ui::daily_reward::request_returner(&mut lock(&self.0).daily_reward, false)
    }
    pub(in crate::play) fn daily_reward_returner_result(
        &self,
        kind: u32,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        if oteryn_client_ui::daily_reward::apply_returner(&mut mailbox.daily_reward, kind, result)
            .is_some()
        {
            let text = tr!("Returner reward available");
            #[cfg(bevy_shell)]
            mailbox.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                text.into(),
            );
            let received = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            mailbox.chat.console.push_notice(
                oteryn_client_ui::chat::NoticeClass::Event,
                text,
                received,
            );
        }
    }
    pub(in crate::play) fn returner_unavailable(&self) {
        let mut m = lock(&self.0);
        m.daily_reward.returner.pending = false;
        m.daily_reward.returner_pending = None;
    }
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_reward_wall(&self, panel: oteryn_client_ui::daily_reward::DailyRewardPanel) {
        lock(&self.0).daily_reward = panel;
    }
}
