use crate::play::{Outbox, PlayLink, mailbox::lock};
impl PlayLink {
    /// Queue only evidence previously approved in the native consent dialogs.
    pub fn queue_support_at(&self, directory: &std::path::Path) {
        crate::support_delivery::queue_support_at(&self.commands, directory);
    }
}

impl Outbox {
    pub(in crate::play) fn support_delivery_notice(
        &self,
        path: &std::path::Path,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: crate::support_delivery::DeliveryResult,
    ) {
        let text = crate::support_delivery::delivery_notice(path, command, result);
        let mut mailbox = lock(&self.0);
        let received = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        mailbox.chat.console.push_notice(
            oteryn_client_ui::chat::NoticeClass::Status,
            &text,
            received,
        );
        #[cfg(bevy_shell)]
        mailbox.window_notice(
            crate::play::feature_local_text_messages::view::NoticeKind::System,
            text,
        );
    }
}
